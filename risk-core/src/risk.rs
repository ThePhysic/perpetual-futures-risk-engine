use crate::*;
use std::collections::{BTreeMap, BTreeSet};

impl Policy {
    pub fn validate(&self) -> Result<()> {
        self.validate_for(AdmissionRules::V2)
    }
    pub(crate) fn validate_for(&self, rules: AdmissionRules) -> Result<()> {
        for value in [
            self.multiplier,
            self.tick,
            self.lot,
            self.max_order,
            self.max_position,
            self.max_open_interest,
        ] {
            positive(value)?;
        }
        if self.version == 0
            || self.max_age == 0
            || self.funding_interval == 0
            || self.max_order > self.max_position
            || (rules == AdmissionRules::V2
                && (self.max_order < self.lot || self.max_open_interest < self.lot))
            || self.tiers.last().map(|t| t.upper) != Some(i64::MAX)
        {
            return Err(Error::Invalid);
        }
        for rate in [
            self.max_basis_bps,
            self.max_funding_bps,
            self.fee_bps,
            self.liquidation_fee_bps,
        ] {
            charge(0, rate)?;
        }
        let mut last = Tier {
            upper: 0,
            initial_bps: 0,
            maintenance_bps: 0,
        };
        for &tier in &self.tiers {
            if tier.upper <= last.upper
                || tier.initial_bps < last.initial_bps
                || tier.maintenance_bps < last.maintenance_bps
                || tier.maintenance_bps <= 0
                || tier.initial_bps <= tier.maintenance_bps
                || tier.initial_bps > 10_000
            {
                return Err(Error::Invalid);
            }
            last = tier;
        }
        Ok(())
    }
    /// The engine validates the schedule on registration. The last band is unbounded.
    pub fn requirements(&self, value: i64) -> Result<(i64, i64)> {
        if value < 0 {
            return Err(Error::Invalid);
        }
        let (mut initial, mut maint, mut bottom) = (0, 0, 0);
        for tier in &self.tiers {
            let end = value.min(tier.upper);
            let width = sub(end, bottom)?;
            initial = add(initial, charge(width, tier.initial_bps)?)?;
            maint = add(maint, charge(width, tier.maintenance_bps)?)?;
            bottom = end;
            if bottom == value {
                return Ok((initial, maint));
            }
        }
        Err(Error::Invalid)
    }
}
impl Market {
    pub fn observation(&self, now: u64) -> Result<Observation> {
        let obs = self.price.ok_or(Error::StalePrice)?;
        if !self.valid
            || now
                .checked_sub(obs.observed)
                .filter(|age| *age <= self.policy.max_age)
                .is_none()
        {
            return Err(Error::StalePrice);
        }
        Ok(obs)
    }
    pub(crate) fn valid_basis(&self, obs: Observation) -> bool {
        obs.mark > 0
            && obs.index > 0
            && (i128::from(obs.mark) - i128::from(obs.index)).abs() * 10_000
                <= i128::from(obs.index) * i128::from(self.policy.max_basis_bps)
    }
}
impl Asset {
    pub(crate) fn value(&self, balance: i64, now: u64) -> Result<(i64, i64)> {
        if balance < 0 {
            return Err(Error::Invalid);
        }
        if self.price <= 0
            || now
                .checked_sub(self.observed)
                .filter(|n| *n <= self.max_age)
                .is_none()
        {
            return Err(Error::StalePrice);
        }
        let marked = narrow(i128::from(balance) * i128::from(self.price) / i128::from(self.scale))?;
        let adjusted = narrow(i128::from(marked) * i128::from(self.weight_bps) / 10_000)?;
        Ok((marked, adjusted))
    }
}
pub(crate) fn directional_lots(account: &Account, market: Id) -> Result<(i64, i64)> {
    let qty = account.positions.get(&market).map_or(0, |p| p.qty);
    let mut upside = qty;
    let mut downside = qty;
    for order in account.orders.values().filter(|o| o.market == market) {
        if order.qty > 0 {
            upside = add(upside, order.qty)?;
        } else {
            downside = add(downside, order.qty)?;
        }
    }
    Ok((upside.max(0), abs(downside.min(0))?))
}
pub(crate) fn worst_lots(account: &Account, market: Id) -> Result<i64> {
    let (long, short) = directional_lots(account, market)?;
    Ok(long.max(short))
}
pub(crate) fn contribution(
    account: &Account,
    id: Id,
    market: &Market,
    now: u64,
) -> Result<Contribution> {
    let policy = &market.policy;
    let mark = market.observation(now)?.mark;
    let p = account.positions.get(&id).copied().unwrap_or_default();
    let value = notional(p.qty, mark, policy.multiplier)?;
    let (initial, maintenance) = policy.requirements(value)?;
    let peak = worst_lots(account, id)?;
    let (worst_initial, _) = policy.requirements(notional(peak, mark, policy.multiplier)?)?;
    let mut reserved = sub(worst_initial, initial)?;
    for o in account.orders.values().filter(|o| o.market == id) {
        // Fees and adverse limit slippage may be incurred in both directions.
        let adverse = if o.qty > 0 {
            sub(o.limit, mark)?
        } else {
            sub(mark, o.limit)?
        };
        if adverse > 0 {
            reserved = add(reserved, notional(o.qty, adverse, policy.multiplier)?)?;
        }
        // One rounded charge per minimum fill bounds fragmentation across partial fills.
        let fee_per_lot = charge(
            notional(policy.lot, o.limit.max(mark), policy.multiplier)?,
            policy.fee_bps,
        )?;
        let fee = narrow(i128::from(fee_per_lot) * i128::from(abs(o.qty)? / policy.lot))?;
        reserved = add(reserved, fee)?;
    }
    Ok(Contribution {
        market: id,
        version: policy.version,
        mark,
        notional: value,
        upnl: p.unrealized(mark, policy.multiplier)?,
        funding: p.funding(market.funding_index)?,
        initial,
        maintenance,
        reserved,
    })
}

pub(crate) fn evaluate(
    account: &Account,
    markets: &BTreeMap<Id, Market>,
    assets: &BTreeMap<Id, Asset>,
    now: u64,
) -> Result<Health> {
    let mut h = Health::default();
    for (&asset, &balance) in &account.balances {
        if balance == 0 {
            continue;
        }
        let (v, w) = if asset == CASH {
            (balance, balance)
        } else {
            assets
                .get(&asset)
                .ok_or(Error::Missing)?
                .value(balance, now)?
        };
        h.collateral = add(h.collateral, v)?;
        h.adjusted_collateral = add(h.adjusted_collateral, w)?;
    }
    let mut ids: BTreeSet<_> = account
        .positions
        .iter()
        .filter(|(_, p)| p.qty != 0)
        .map(|(&id, _)| id)
        .collect();
    ids.extend(account.orders.values().map(|o| o.market));
    h.marked_equity = h.collateral;
    h.risk_equity = h.adjusted_collateral;
    let mut gains = 0;
    for id in ids {
        let market = markets.get(&id).ok_or(Error::Missing)?;
        let c = contribution(account, id, market, now)?;
        h.gross = add(h.gross, c.notional)?;
        let sign = account.positions.get(&id).map_or(0, |p| p.qty.signum());
        h.net = add(h.net, c.notional * sign)?;
        let change = add(c.upnl, c.funding)?;
        h.risk_equity = add(h.risk_equity, change)?;
        h.marked_equity = add(h.marked_equity, change)?;
        gains = add(gains, c.upnl.max(0))?;
        h.initial = add(h.initial, add(c.initial, c.reserved)?)?;
        h.maintenance = add(h.maintenance, c.maintenance)?;
        h.reserved = add(h.reserved, c.reserved)?;
        h.contributions.push(c);
    }
    h.initial_headroom = sub(h.risk_equity, h.initial)?;
    h.maintenance_headroom = sub(h.risk_equity, h.maintenance)?;
    h.withdrawable_cash = if account.status == Status::Healthy {
        sub(h.initial_headroom, gains)?
            .max(0)
            .min(account.balances.get(&CASH).copied().unwrap_or(0).max(0))
    } else {
        0
    };
    Ok(h)
}
