use perp_platform::{monitor::Monitor, Action, Book, Order, Request, Venue};
use perp_risk_core::{Command, Engine, Health, Lifecycle, Mode, Observation, Policy, Tier, CASH};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::hint::black_box;
use std::time::Instant;

const MARKETS: u64 = 8;
const ACCOUNTS: u64 = 256;
const REPRICES: u64 = 128;
const NATIVE_PAIRS: u64 = 1024;
const WARMUP: u64 = 32;

#[derive(Default)]
struct Samples(Vec<u64>);
impl Samples {
    fn time<T>(&mut self, f: impl FnOnce() -> T) -> T {
        let start = Instant::now();
        let result = black_box(f());
        self.0.push(start.elapsed().as_nanos() as u64);
        result
    }
    fn report(&self) -> Value {
        let mut values = self.0.clone();
        values.sort_unstable();
        let n = values.len();
        let total: u64 = values.iter().sum();
        let percentile = |q: usize| values[(n * q).div_ceil(100) - 1];
        json!({"samples":n,"total_ns":total,"p50_ns":percentile(50),"p95_ns":percentile(95),"p99_ns":percentile(99),
            "operations_per_second":1e9*n as f64/total as f64})
    }
}
fn policy() -> Policy {
    Policy {
        version: 1,
        multiplier: 1,
        tick: 1,
        lot: 1,
        max_order: 100,
        max_position: 1000,
        max_open_interest: 20000,
        max_age: 100000,
        max_basis_bps: 1000,
        max_funding_bps: 50,
        funding_interval: 1000,
        fee_bps: 2,
        liquidation_fee_bps: 10,
        tiers: vec![
            Tier {
                upper: 5000,
                initial_bps: 1000,
                maintenance_bps: 500,
            },
            Tier {
                upper: i64::MAX,
                initial_bps: 2000,
                maintenance_bps: 1000,
            },
        ],
    }
}
fn new_market(id: u64) -> [Command; 3] {
    [
        Command::Configure {
            market: id,
            policy: policy(),
        },
        Command::Lifecycle {
            market: id,
            state: Lifecycle::Active,
        },
        Command::Price {
            market: id,
            observation: Observation {
                mark: 100,
                index: 100,
                observed: 0,
                sequence: 1,
            },
        },
    ]
}
fn trade(cmds: &mut Vec<Command>, market: u64, buyer: u64, seller: u64, qty: i64) {
    let buy = cmds.len() as u64 + 1;
    let sell = buy + 1;
    for (account, order, signed) in [(buyer, buy, qty), (seller, sell, -qty)] {
        cmds.push(Command::Reserve {
            account,
            market,
            order,
            qty: signed,
            limit: 100,
            reduce_only: false,
        });
    }
    cmds.push(Command::Fill {
        market,
        buyer,
        seller,
        buy_order: buy,
        sell_order: sell,
        qty,
        price: 100,
    });
}
fn population(n: u64) -> Engine {
    assert!(n > 0 && n.is_multiple_of(2));
    let mut cmds = Vec::new();
    for m in 1..=MARKETS {
        cmds.extend(new_market(m));
    }
    cmds.push(Command::Collateral {
        asset: 91,
        version: 1,
        scale: 100,
        weight_bps: 8000,
        max_age: 100000,
    });
    cmds.push(Command::CollateralPrice {
        asset: 91,
        price: 245,
        observed: 0,
        sequence: 1,
    });
    for i in 0..n / 2 {
        let primary = i % MARKETS + 1;
        let a = 2 * i + 1;
        let b = a + 1;
        for id in [a, b] {
            let mode = if i % 4 == 0 {
                Mode::Isolated { market: primary }
            } else {
                Mode::Cross
            };
            cmds.push(Command::Open { account: id, mode });
            cmds.push(Command::Deposit {
                account: id,
                asset: CASH,
                amount: 50000,
            });
            if id % 3 == 0 {
                cmds.push(Command::Deposit {
                    account: id,
                    asset: 91,
                    amount: 500,
                });
            }
        }
        trade(&mut cmds, primary, a, b, 3 + (i % 17) as i64);
        if i % 4 != 0 {
            trade(&mut cmds, primary % MARKETS + 1, b, a, 2);
        }
        cmds.push(Command::Reserve {
            account: a,
            market: primary,
            order: cmds.len() as u64 + 1,
            qty: 1,
            limit: 95,
            reduce_only: false,
        });
    }
    let mut core = Engine::default();
    let batch: Vec<_> = cmds
        .into_iter()
        .enumerate()
        .map(|(i, c)| (i as u64 + 1, 0, c))
        .collect();
    core.apply_batch(&batch).unwrap();
    core
}
fn account_metrics(pop: &Engine) -> (usize, usize) {
    let mut pos = 0;
    let mut orders = 0;
    for a in pop.accounts().values() {
        pos += a.positions.len();
        orders += a.orders.len();
    }
    (pos, orders)
}
fn updates(n: u64) -> Value {
    let mut core = population(n);
    let (positions, orders) = account_metrics(&core);
    let ids: Vec<_> = core.accounts().keys().copied().collect();
    let mut index = Monitor::rebuild(&core, 0);
    let mut all: BTreeMap<u64, _> = index.health.clone();
    let mut pricing = Samples::default();
    let mut full = Samples::default();
    let mut partial = Samples::default();
    let mut health = Samples::default();
    let mut visited = 0;
    for i in 0..(WARMUP + REPRICES) {
        let t = i + 1;
        let market = i % MARKETS + 1;
        let px = 96 + ((i * 7) % 13) as i64;
        let start = core.events().len();
        let seq = core.market(market).unwrap().price.unwrap().sequence + 1;
        let command = Command::Price {
            market,
            observation: Observation {
                mark: px,
                index: px,
                observed: t,
                sequence: seq,
            },
        };
        let id = core.revision() + 1;
        pricing.time(|| core.apply(id, t, command).unwrap());
        let original = index.evaluations;
        let recompute = |cache: &mut BTreeMap<u64, Result<Health, perp_risk_core::Error>>| {
            for &a in &ids {
                cache.insert(a, core.health(a, t));
            }
        };
        if i % 2 == 0 {
            full.time(|| recompute(&mut all));
            partial.time(|| index.advance(&core, start, t));
        } else {
            partial.time(|| index.advance(&core, start, t));
            full.time(|| recompute(&mut all));
        }
        assert_eq!(index.health, all);
        if i >= WARMUP {
            visited += index.evaluations - original;
        }
        health.time(|| black_box(core.health(ids[(i as usize * 11) % ids.len()], t).unwrap()));
        if i + 1 == WARMUP {
            pricing.0.clear();
            full.0.clear();
            partial.0.clear();
            health.0.clear();
        }
    }
    json!({"accounts":n,"markets":MARKETS,"positions":positions,"resting_orders":orders,"updates":REPRICES,
        "full_evaluations":n*REPRICES,"indexed_evaluations":visited,"exact_comparisons":(REPRICES+WARMUP)*n,
        "financial_price_commit":pricing.report(),"full_portfolio_epoch":full.report(),"indexed_portfolio_epoch":partial.report(),"single_account_margin":health.report()})
}
fn order(id: u64, account: u64, qty: i64) -> Order {
    Order {
        account,
        market: 1,
        order: id,
        qty,
        limit: 100,
        reduce_only: false,
    }
}
fn executions() -> Value {
    let mut native = Book::new().unwrap();
    let mut venue = Venue::default();
    let mut id = 1;
    for c in new_market(1)
        .into_iter()
        .chain([1, 2].into_iter().flat_map(|account| {
            [
                Command::Open {
                    account,
                    mode: Mode::Cross,
                },
                Command::Deposit {
                    account,
                    asset: 0,
                    amount: 1_000_000,
                },
            ]
        }))
    {
        assert!(
            venue
                .execute(&Request {
                    id,
                    at: 0,
                    action: Action::State(c)
                })
                .accepted
        );
        id += 1;
    }
    let mut resting = Samples::default();
    let mut crossing = Samples::default();
    let mut ffi_rest = Samples::default();
    let mut ffi_cross = Samples::default();
    for i in 0..(NATIVE_PAIRS + WARMUP) {
        let qty = if i % 2 == 0 { 1 } else { -1 };
        for (account, q, expected) in [(1, qty, 0), (2, -qty, 1)] {
            let ord = order(id, account, q);
            let req = Request {
                id,
                at: 0,
                action: Action::Limit(ord),
            };
            let fs = if expected == 0 {
                &mut ffi_rest
            } else {
                &mut ffi_cross
            };
            let vs = if expected == 0 {
                &mut resting
            } else {
                &mut crossing
            };
            let bare = |b: &mut Book| {
                b.execute(id, ord, false, false, |fills| {
                    assert_eq!(fills.len(), expected);
                    true
                })
                .unwrap()
            };
            let combined = |v: &mut Venue| {
                let receipt = v.execute(&req);
                assert!(receipt.accepted, "{}", receipt.reason);
                assert_eq!(receipt.fills.len(), expected)
            };
            if i % 2 == 0 {
                fs.time(|| bare(&mut native));
                vs.time(|| combined(&mut venue));
            } else {
                vs.time(|| combined(&mut venue));
                fs.time(|| bare(&mut native));
            }
            id += 1;
        }
        if i + 1 == WARMUP {
            resting.0.clear();
            crossing.0.clear();
            ffi_rest.0.clear();
            ffi_cross.0.clear();
        }
    }
    json!({"resting_cpp_ffi":ffi_rest.report(),"crossing_cpp_ffi":ffi_cross.report(),"resting_with_pretrade":resting.report(),
        "crossing_with_settlement":crossing.report(),"order_pairs":NATIVE_PAIRS,"fills":NATIVE_PAIRS,"accounts":2,"markets":1})
}
fn main() {
    let data = json!({"schema":1,"clock":"std::time::Instant","warmup_iterations":WARMUP,
        "portfolio_workloads":[updates(16),updates(ACCOUNTS)],"matching_workload":executions()});
    println!("{}", serde_json::to_string_pretty(&data).unwrap());
}
