//! Single-writer simulator, durable ingestion and an exposure-indexed read model.
mod book;
pub mod monitor;
pub mod pricing;
pub mod store;
pub use book::{Book, Fill, Order};
use perp_risk_core::{AdmissionRules, Command, Engine, Status};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

fn settle(
    rules: AdmissionRules,
    core: &mut Engine,
    operations: &[(u64, u64, Command)],
) -> Result<(), perp_risk_core::Error> {
    match rules {
        AdmissionRules::V1 => core.apply_batch_v1(operations),
        AdmissionRules::V2 => core.apply_batch(operations),
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Request {
    pub id: u64,
    pub at: u64,
    pub action: Action,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Action {
    State(Command),
    Observe(pricing::Prices),
    AccrueFunding {
        market: u64,
        interval: u64,
    },
    Limit(Order),
    Cancel {
        market: u64,
        account: u64,
        order: u64,
    },
    Liquidate(Order),
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct Receipt {
    pub id: u64,
    pub accepted: bool,
    pub reason: String,
    pub before: u64,
    pub after: u64,
    pub fills: Vec<Fill>,
}

#[derive(Default)]
pub struct Venue {
    financial: Engine,
    books: BTreeMap<u64, Book>,
    now: u64,
    // Direct library callers have no SQLite request ledger. Retain their
    // outcomes for the lifetime of this in-memory venue.
    receipts: BTreeMap<u64, (Request, Receipt)>,
}

impl Venue {
    pub fn core(&self) -> &Engine {
        &self.financial
    }
    pub fn now(&self) -> u64 {
        self.now
    }
    /// Submit to an in-memory venue. A retry of the same ID and payload returns
    /// the original receipt, even if the clock or account state has advanced.
    pub fn execute(&mut self, request: &Request) -> Receipt {
        if let Some((original, receipt)) = self.receipts.get(&request.id) {
            if original == request {
                return receipt.clone();
            }
            let revision = self.financial.revision();
            return Receipt {
                id: request.id,
                accepted: false,
                reason: format!("conflicting payload for request {}", request.id),
                before: revision,
                after: revision,
                fills: Vec::new(),
            };
        }
        let receipt = self.execute_once(request, AdmissionRules::V2);
        self.receipts
            .insert(request.id, (request.clone(), receipt.clone()));
        receipt
    }

    // SQLite supplies durable deduplication before reaching this boundary.
    fn execute_once(&mut self, request: &Request, rules: AdmissionRules) -> Receipt {
        let before = self.financial.revision();
        let result = if request.id == 0 || request.at < self.now {
            Err("invalid id or nonmonotonic time".into())
        } else {
            self.now = request.at;
            self.apply(request, rules)
        };
        match result {
            Ok(fills) => Receipt {
                id: request.id,
                accepted: true,
                reason: "OK".into(),
                before,
                after: self.financial.revision(),
                fills,
            },
            Err(reason) => Receipt {
                id: request.id,
                accepted: false,
                reason,
                before,
                after: self.financial.revision(),
                fills: vec![],
            },
        }
    }

    fn apply(&mut self, r: &Request, rules: AdmissionRules) -> Result<Vec<Fill>, String> {
        let derived;
        let action = match &r.action {
            Action::Observe(prices) => {
                derived = Action::State(prices.normalize(&self.financial, r.at)?);
                &derived
            }
            Action::AccrueFunding { market, interval } => {
                derived =
                    Action::State(pricing::funding(&self.financial, *market, *interval, r.at)?);
                &derived
            }
            other => other,
        };
        let (order, cancel, liquidation) = match action {
            Action::Observe(_) | Action::AccrueFunding { .. } => unreachable!("normalized feeds"),
            Action::Limit(o) => (*o, false, false),
            Action::Liquidate(o) => (*o, false, true),
            Action::Cancel {
                market,
                account,
                order,
            } => (
                Order {
                    market: *market,
                    account: *account,
                    order: *order,
                    qty: 0,
                    limit: 0,
                    reduce_only: false,
                },
                true,
                false,
            ),
            Action::State(cmd) => {
                if matches!(
                    cmd,
                    Command::Reserve { .. } | Command::Cancel { .. } | Command::Fill { .. }
                ) {
                    return Err("order transitions require the matching engine".into());
                }
                let id = self
                    .financial
                    .revision()
                    .checked_add(1)
                    .ok_or("revision exhausted")?;
                settle(rules, &mut self.financial, &[(id, r.at, cmd.clone())])
                    .map_err(|e| e.to_string())?;
                return Ok(vec![]);
            }
        };
        let market = self
            .financial
            .market(order.market)
            .map_err(|e| e.to_string())?;
        let account = self
            .financial
            .account(order.account)
            .map_err(|e| e.to_string())?;
        if liquidation {
            let q = account.positions.get(&order.market).map_or(0, |p| p.qty);
            let health = self
                .financial
                .health(order.account, r.at)
                .map_err(|e| e.to_string())?;
            if account.status != Status::Liquidating
                || health.maintenance_headroom >= 0
                || q == 0
                || order.qty == 0
                || order.qty % market.policy.lot != 0
                || order.limit <= 0
                || order.limit % market.policy.tick != 0
                || order.qty.unsigned_abs() > market.policy.max_order as u64
                || q.signum() == order.qty.signum()
                || order.qty.unsigned_abs() > q.unsigned_abs()
            {
                return Err("ineligible liquidation quantity or account".into());
            }
        }
        if let std::collections::btree_map::Entry::Vacant(slot) = self.books.entry(order.market) {
            slot.insert(Book::new()?);
        }
        let book = self.books.get_mut(&order.market).expect("initialized book");
        let core = &mut self.financial;
        let mut error = None;
        let mut settled = Vec::new();
        let outcome = book.execute(r.id, order, cancel, liquidation, |plan| {
            let mut commands = Vec::with_capacity(plan.len() + 1);
            if cancel {
                commands.push(Command::Cancel {
                    account: order.account,
                    order: order.order,
                });
            } else if !liquidation {
                commands.push(Command::Reserve {
                    account: order.account,
                    market: order.market,
                    order: order.order,
                    qty: order.qty,
                    limit: order.limit,
                    reduce_only: order.reduce_only,
                });
            } else if plan.is_empty() {
                error = Some("no executable liquidation liquidity".into());
                return false;
            }
            let taker_order = if liquidation { 0 } else { order.order };
            for fill in plan {
                let (buyer, buy_order, seller, sell_order) = if order.qty > 0 {
                    (order.account, taker_order, fill.maker, fill.order)
                } else {
                    (fill.maker, fill.order, order.account, taker_order)
                };
                commands.push(Command::Fill {
                    market: order.market,
                    buyer,
                    seller,
                    buy_order,
                    sell_order,
                    qty: fill.quantity,
                    price: fill.price,
                });
            }
            let mut id = core.revision();
            let mut batch = Vec::with_capacity(commands.len());
            for cmd in commands {
                let Some(next) = id.checked_add(1) else {
                    error = Some("revision exhausted".into());
                    return false;
                };
                id = next;
                batch.push((id, r.at, cmd));
            }
            // Prepare the receipt before committing the financial batch.
            settled = plan.to_vec();
            match settle(rules, core, &batch) {
                Ok(()) => true,
                Err(e) => {
                    error = Some(e.to_string());
                    false
                }
            }
        });
        outcome.map(|()| settled).map_err(|e| error.unwrap_or(e))
    }
}
