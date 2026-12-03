//! Derived risk view. The single writer advances this index at each journal revision.
use perp_risk_core::{Command, Engine, Error, Health, CASH};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Key {
    Market(u64),
    Asset(u64),
    Expiry(u64),
}

#[derive(Default)]
pub struct Monitor {
    by_key: BTreeMap<Key, BTreeSet<u64>>,
    by_account: BTreeMap<u64, BTreeSet<Key>>,
    pub health: BTreeMap<u64, Result<Health, Error>>,
    pub evaluations: u64,
}

impl Monitor {
    pub fn refresh(&mut self, core: &Engine, account: u64, now: u64) {
        if let Some(previous) = self.by_account.remove(&account) {
            for key in previous {
                if let Some(accounts) = self.by_key.get_mut(&key) {
                    accounts.remove(&account);
                    if accounts.is_empty() {
                        self.by_key.remove(&key);
                    }
                }
            }
        }
        let mut keys = BTreeSet::new();
        let mut deadline = None;
        let mut observe_expiry = |observed: u64, max_age: u64| {
            // An addition past MAX means the quote stays fresh for the rest of
            // the supported clock. MAX itself is a reachable expiration.
            if let Some(expiry) = observed
                .checked_add(max_age)
                .and_then(|last| last.checked_add(1))
            {
                if expiry > now {
                    deadline = Some(deadline.map_or(expiry, |current: u64| current.min(expiry)));
                }
            }
        };
        if let Ok(a) = core.account(account) {
            for market in a
                .positions
                .iter()
                .filter(|(_, p)| p.qty != 0)
                .map(|(&id, _)| id)
                .chain(a.orders.values().map(|o| o.market))
            {
                if keys.insert(Key::Market(market)) {
                    if let Ok(m) = core.market(market) {
                        if let Some(p) = m.price {
                            observe_expiry(p.observed, m.policy.max_age);
                        }
                    }
                }
            }
            for (&id, &balance) in &a.balances {
                if id != CASH && balance != 0 {
                    keys.insert(Key::Asset(id));
                    if let Ok(asset) = core.asset(id) {
                        observe_expiry(asset.observed, asset.max_age);
                    }
                }
            }
        }
        if let Some(deadline) = deadline {
            keys.insert(Key::Expiry(deadline));
        }
        for key in &keys {
            self.by_key.entry(*key).or_default().insert(account);
        }
        self.by_account.insert(account, keys);
        self.health.insert(account, core.health(account, now));
        self.evaluations += 1;
    }

    pub fn advance(&mut self, core: &Engine, first_event: usize, now: u64) {
        let mut dirty = BTreeSet::new();
        for (_, ids) in self.by_key.range(Key::Expiry(0)..=Key::Expiry(now)) {
            dirty.extend(ids);
        }
        for e in &core.events()[first_event..] {
            use Command::*;
            let key = match &e.command {
                Configure { market, .. }
                | Lifecycle { market, .. }
                | Price { market, .. }
                | Invalidate { market }
                | Funding { market, .. } => Some(Key::Market(*market)),
                Collateral { asset, .. } | CollateralPrice { asset, .. } => {
                    Some(Key::Asset(*asset))
                }
                Transfer { from, to, .. } => {
                    dirty.extend([*from, *to]);
                    None
                }
                Fill { buyer, seller, .. } => {
                    dirty.extend([*buyer, *seller]);
                    None
                }
                Open { account, .. }
                | Deposit { account, .. }
                | Withdraw { account, .. }
                | Reserve { account, .. }
                | Cancel { account, .. }
                | SettleFunding { account, .. }
                | StartLiquidation { account }
                | FinishLiquidation { account }
                | Resolve { account } => {
                    dirty.insert(*account);
                    None
                }
                FundInsurance { .. } => None,
            };
            if let Some(ids) = key.and_then(|k| self.by_key.get(&k)) {
                dirty.extend(ids);
            }
        }
        for id in dirty {
            self.refresh(core, id, now);
        }
    }

    pub fn rebuild(core: &Engine, now: u64) -> Self {
        let mut monitor = Self::default();
        for &id in core.accounts().keys() {
            monitor.refresh(core, id, now);
        }
        monitor
    }
}
