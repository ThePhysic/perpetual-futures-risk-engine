use crate::risk::{directional_lots, evaluate, worst_lots};
use crate::*;
use std::collections::BTreeMap;

#[cfg_attr(feature = "serde", derive(serde::Deserialize, serde::Serialize))]
#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct State {
    accounts: BTreeMap<Id, Account>,
    markets: BTreeMap<Id, Market>,
    assets: BTreeMap<Id, Asset>,
    insurance: i64,
    fees: i64,
    clearing: i64,
    funding: i64,
    uncovered: i64,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Engine {
    state: State,
    journal: Vec<Event>,
    by_id: BTreeMap<Id, usize>,
}
#[cfg_attr(feature = "serde", derive(serde::Deserialize, serde::Serialize))]
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Snapshot {
    state: State,
    journal: Vec<Event>,
}
impl Engine {
    pub fn account(&self, id: Id) -> Result<&Account> {
        self.state.accounts.get(&id).ok_or(Error::Missing)
    }
    pub fn market(&self, id: Id) -> Result<&Market> {
        self.state.markets.get(&id).ok_or(Error::Missing)
    }
    pub fn asset(&self, id: Id) -> Result<&Asset> {
        self.state.assets.get(&id).ok_or(Error::Missing)
    }
    pub fn accounts(&self) -> &BTreeMap<Id, Account> {
        &self.state.accounts
    }
    pub fn markets(&self) -> &BTreeMap<Id, Market> {
        &self.state.markets
    }
    pub fn events(&self) -> &[Event] {
        &self.journal
    }
    pub fn revision(&self) -> u64 {
        self.journal.last().map_or(0, |e| e.revision)
    }
    pub fn now(&self) -> u64 {
        self.journal.last().map_or(0, |e| e.now)
    }
    pub fn insurance(&self) -> i64 {
        self.state.insurance
    }
    pub fn fees(&self) -> i64 {
        self.state.fees
    }
    pub fn uncovered(&self) -> i64 {
        self.state.uncovered
    }
    pub fn snapshot(&self) -> Snapshot {
        Snapshot {
            state: self.state.clone(),
            journal: self.journal.clone(),
        }
    }
    pub fn restore(s: Snapshot) -> Result<Self> {
        let mut checked = Self::default();
        checked.replay(&s.journal)?;
        if checked.state != s.state || checked.journal != s.journal {
            return Err(Error::Conflict);
        }
        Ok(checked)
    }
    pub fn replay(&mut self, events: &[Event]) -> Result<()> {
        let mut staged = self.clone();
        for event in events {
            staged
                .apply_with_rules(&[(event.id, event.now, event.command.clone())], event.rules)?;
            let i = *staged.by_id.get(&event.id).ok_or(Error::Missing)?;
            if &staged.journal[i] != event {
                return Err(Error::Conflict);
            }
        }
        *self = staged;
        Ok(())
    }
    pub fn health(&self, account: Id, now: u64) -> Result<Health> {
        if now < self.now() {
            return Err(Error::OutOfOrder);
        }
        self.state.health(account, now)
    }
    /// Value the proposed reservation using the same margin formula as admission.
    /// Matching, market lifecycle and exposure-limit decisions remain with the writer.
    pub fn projected_order(
        &self,
        account: Id,
        order_id: Id,
        order: Order,
        now: u64,
    ) -> Result<Health> {
        if now < self.now() {
            return Err(Error::OutOfOrder);
        }
        let policy = &self.market(order.market)?.policy;
        if order_id == 0
            || order.qty == 0
            || order.limit <= 0
            || order.qty % policy.lot != 0
            || order.limit % policy.tick != 0
        {
            return Err(Error::Invalid);
        }
        let mut proposed = self.account(account)?.clone();
        if proposed.orders.insert(order_id, order).is_some() {
            return Err(Error::Duplicate);
        }
        evaluate(&proposed, &self.state.markets, &self.state.assets, now)
    }
    pub fn apply(&mut self, id: Id, now: u64, cmd: Command) -> Result<()> {
        self.apply_batch(&[(id, now, cmd)])
    }
    fn append(&mut self, event: Event) {
        self.by_id.insert(event.id, self.journal.len());
        self.journal.push(event);
    }
    /// Single-writer command boundary. All financial effects and journal records publish together.
    pub fn apply_batch(&mut self, operations: &[(Id, u64, Command)]) -> Result<()> {
        self.apply_with_rules(operations, AdmissionRules::V2)
    }
    /// Reconstruct an already committed V1 journal prefix. New admissions use apply_batch.
    pub fn apply_batch_v1(&mut self, operations: &[(Id, u64, Command)]) -> Result<()> {
        self.apply_with_rules(operations, AdmissionRules::V1)
    }
    fn apply_with_rules(
        &mut self,
        operations: &[(Id, u64, Command)],
        rules: AdmissionRules,
    ) -> Result<()> {
        // A single observation validates every fallible condition before updating its one market.
        // It cannot post money or affect any other account. Avoid copying the portfolio population.
        if let [(id, now, command @ Command::Price { .. })] = operations {
            if *id == 0 {
                return Err(Error::Invalid);
            }
            if let Some(index) = self.by_id.get(id) {
                return if self.journal[*index].command == *command {
                    Ok(())
                } else {
                    Err(Error::Conflict)
                };
            }
            if *now < self.now() {
                return Err(Error::OutOfOrder);
            }
            let revision = self.revision().checked_add(1).ok_or(Error::Overflow)?;
            let mut postings = Vec::new();
            self.state
                .execute(command, *now, revision, &mut postings, rules)?;
            self.append(Event {
                id: *id,
                now: *now,
                command: command.clone(),
                revision,
                postings,
                rules,
            });
            return Ok(());
        }
        let mut state = self.state.clone();
        let mut pending = Vec::<Event>::new();
        let mut seen = BTreeMap::<Id, usize>::new();
        let mut time = self.now();
        let mut revision = self.revision();
        for (id, now, command) in operations {
            if *id == 0 {
                return Err(Error::Invalid);
            }
            let prior = self
                .by_id
                .get(id)
                .map(|i| &self.journal[*i])
                .or_else(|| seen.get(id).map(|i| &pending[*i]));
            if let Some(e) = prior {
                if &e.command != command {
                    return Err(Error::Conflict);
                }
                continue;
            }
            if *now < time {
                return Err(Error::OutOfOrder);
            }
            time = *now;
            revision = revision.checked_add(1).ok_or(Error::Overflow)?;
            let mut postings = Vec::new();
            state.execute(command, *now, revision, &mut postings, rules)?;
            seen.insert(*id, pending.len());
            pending.push(Event {
                id: *id,
                now: *now,
                revision,
                command: command.clone(),
                postings,
                rules,
            });
        }
        for event in pending {
            self.append(event);
        }
        self.state = state;
        Ok(())
    }
}
impl State {
    fn account(&self, id: Id) -> Result<&Account> {
        self.accounts.get(&id).ok_or(Error::Missing)
    }
    fn account_mut(&mut self, id: Id) -> Result<&mut Account> {
        self.accounts.get_mut(&id).ok_or(Error::Missing)
    }
    fn market(&self, id: Id) -> Result<&Market> {
        self.markets.get(&id).ok_or(Error::Missing)
    }
    fn market_mut(&mut self, id: Id) -> Result<&mut Market> {
        self.markets.get_mut(&id).ok_or(Error::Missing)
    }
    fn health(&self, id: Id, now: u64) -> Result<Health> {
        evaluate(self.account(id)?, &self.markets, &self.assets, now)
    }
    fn change(&mut self, owner: Owner, asset: Id, change: i64) -> Result<()> {
        let balance = match owner {
            Owner::External => return Ok(()),
            Owner::Trader(id) => self.account_mut(id)?.balances.entry(asset).or_default(),
            Owner::Fees => &mut self.fees,
            Owner::Clearing => &mut self.clearing,
            Owner::Funding => &mut self.funding,
            Owner::Insurance => &mut self.insurance,
        };
        *balance = add(*balance, change)?;
        Ok(())
    }
    fn post(
        &mut self,
        postings: &mut Vec<Posting>,
        debit: Owner,
        credit: Owner,
        asset: Id,
        amount: i64,
    ) -> Result<()> {
        if amount == 0 {
            return Ok(());
        }
        if amount < 0 {
            return self.post(postings, credit, debit, asset, abs(amount)?);
        }
        self.change(debit, asset, -amount)?;
        self.change(credit, asset, amount)?;
        postings.push(Posting {
            debit,
            credit,
            asset,
            amount,
        });
        Ok(())
    }
    fn ensure_withdrawal(&self, account: Id, asset: Id, amount: i64, now: u64) -> Result<()> {
        let a = self.account(account)?;
        if a.status != Status::Healthy || a.balances.get(&asset).copied().unwrap_or(0) < amount {
            return Err(Error::Insufficient);
        }
        if asset == CASH && self.health(account, now)?.withdrawable_cash < amount {
            return Err(Error::Margin);
        }
        Ok(())
    }
    fn ensure_postwithdrawal(&self, account: Id, now: u64) -> Result<()> {
        let h = self.health(account, now)?;
        let sum = h
            .contributions
            .iter()
            .try_fold(0, |total, c| add(total, c.upnl.max(0)))?;
        if h.initial_headroom < sum {
            return Err(Error::Margin);
        }
        Ok(())
    }
    fn asset_exists(&self, id: Id) -> Result<()> {
        if id == CASH || self.assets.contains_key(&id) {
            Ok(())
        } else {
            Err(Error::Missing)
        }
    }
    fn execute(
        &mut self,
        cmd: &Command,
        now: u64,
        revision: u64,
        out: &mut Vec<Posting>,
        rules: AdmissionRules,
    ) -> Result<()> {
        use Command::*;
        match *cmd {
            Open { account, mode } => {
                if account == 0 || self.accounts.contains_key(&account) {
                    return Err(Error::Duplicate);
                }
                if let Mode::Isolated { market } = mode {
                    self.market(market)?;
                }
                self.accounts.insert(
                    account,
                    Account {
                        mode,
                        balances: BTreeMap::new(),
                        orders: BTreeMap::new(),
                        positions: BTreeMap::new(),
                        status: Status::Healthy,
                        revision,
                    },
                );
            }
            Configure { market, ref policy } => {
                if market == 0 {
                    return Err(Error::Invalid);
                }
                policy.validate_for(rules)?;
                if let Some(m) = self.markets.get_mut(&market) {
                    if m.policy.version.checked_add(1) != Some(policy.version)
                        || (
                            m.policy.multiplier,
                            m.policy.tick,
                            m.policy.lot,
                            m.policy.funding_interval,
                        ) != (
                            policy.multiplier,
                            policy.tick,
                            policy.lot,
                            policy.funding_interval,
                        )
                    {
                        return Err(Error::Conflict);
                    }
                    m.policy = policy.clone();
                    m.valid = m.valid && m.price.is_some_and(|obs| m.valid_basis(obs));
                } else {
                    if policy.version != 1 {
                        return Err(Error::Conflict);
                    }
                    self.markets.insert(
                        market,
                        Market {
                            policy: policy.clone(),
                            state: crate::Lifecycle::Pending,
                            price: None,
                            valid: false,
                            funding_index: 0,
                            last_interval: now / policy.funding_interval,
                            open_interest: 0,
                        },
                    );
                }
            }
            Lifecycle { market, state } => {
                use crate::Lifecycle as L;
                let m = self.market(market)?;
                if m.state == L::Delisted || state == L::Pending {
                    return Err(Error::Lifecycle);
                }
                if state == L::Delisted
                    && (m.state != L::SettlementOnly
                        || m.open_interest != 0
                        || self
                            .accounts
                            .values()
                            .any(|a| a.orders.values().any(|o| o.market == market)))
                {
                    return Err(Error::Lifecycle);
                }
                self.market_mut(market)?.state = state;
            }
            Price {
                market,
                observation: obs,
            } => {
                let m = self.market_mut(market)?;
                if obs.sequence == 0
                    || obs.observed > now
                    || m.price
                        .is_some_and(|p| obs.sequence <= p.sequence || obs.observed < p.observed)
                {
                    return Err(Error::OutOfOrder);
                }
                m.valid = m.valid_basis(obs);
                m.price = Some(obs);
            }
            Invalidate { market } => self.market_mut(market)?.valid = false,
            Collateral {
                asset,
                version,
                scale,
                weight_bps,
                max_age,
            } => {
                if asset == CASH || scale <= 0 || max_age == 0 {
                    return Err(Error::Invalid);
                }
                charge(0, weight_bps)?;
                if let Some(a) = self.assets.get_mut(&asset) {
                    if a.version.checked_add(1) != Some(version) || scale != a.scale {
                        return Err(Error::Conflict);
                    }
                    a.version = version;
                    a.weight_bps = weight_bps;
                    a.max_age = max_age;
                } else {
                    if version != 1 {
                        return Err(Error::Conflict);
                    }
                    self.assets.insert(
                        asset,
                        Asset {
                            version,
                            scale,
                            weight_bps,
                            max_age,
                            price: 0,
                            observed: 0,
                            sequence: 0,
                        },
                    );
                }
            }
            CollateralPrice {
                asset,
                price,
                observed,
                sequence,
            } => {
                let a = self.assets.get_mut(&asset).ok_or(Error::Missing)?;
                if observed > now || observed < a.observed || sequence <= a.sequence {
                    return Err(Error::OutOfOrder);
                }
                a.price = price;
                a.observed = observed;
                a.sequence = sequence;
            }
            Deposit {
                account,
                asset,
                amount,
            } => {
                positive(amount)?;
                self.asset_exists(asset)?;
                if matches!(
                    self.account(account)?.status,
                    Status::Resolved | Status::Insolvent
                ) {
                    return Err(Error::Ineligible);
                }
                self.post(out, Owner::External, Owner::Trader(account), asset, amount)?;
                self.account_mut(account)?.revision = revision;
            }
            Withdraw {
                account,
                asset,
                amount,
            } => {
                positive(amount)?;
                self.asset_exists(asset)?;
                self.ensure_withdrawal(account, asset, amount, now)?;
                // Demand a fresh valuation even when the last unit of an asset is withdrawn.
                self.health(account, now)?;
                self.post(out, Owner::Trader(account), Owner::External, asset, amount)?;
                self.ensure_postwithdrawal(account, now)?;
                self.account_mut(account)?.revision = revision;
            }
            Transfer {
                from,
                to,
                asset,
                amount,
            } => {
                positive(amount)?;
                self.asset_exists(asset)?;
                if from == to || self.account(to)?.status != Status::Healthy {
                    return Err(Error::Ineligible);
                }
                self.ensure_withdrawal(from, asset, amount, now)?;
                self.health(from, now)?;
                self.post(out, Owner::Trader(from), Owner::Trader(to), asset, amount)?;
                self.ensure_postwithdrawal(from, now)?;
                self.account_mut(from)?.revision = revision;
                self.account_mut(to)?.revision = revision;
            }
            Reserve {
                account,
                market,
                order,
                qty,
                limit,
                reduce_only,
            } => {
                self.reserve(
                    account,
                    market,
                    order,
                    Order {
                        market,
                        qty,
                        limit,
                        reduce_only,
                    },
                    now,
                    rules,
                )?;
                self.account_mut(account)?.revision = revision;
            }
            Cancel { account, order } => {
                let a = self.account_mut(account)?;
                a.orders.remove(&order).ok_or(Error::Missing)?;
                a.revision = revision;
            }
            Funding {
                market,
                interval,
                rate_bps,
            } => {
                let m = self.market_mut(market)?;
                let obs = m.observation(now)?;
                if !matches!(
                    m.state,
                    crate::Lifecycle::Active | crate::Lifecycle::ReduceOnly
                ) {
                    return Err(Error::Lifecycle);
                }
                if interval != now / m.policy.funding_interval
                    || interval <= m.last_interval
                    || abs(rate_bps)? > m.policy.max_funding_bps
                {
                    return Err(Error::Invalid);
                }
                m.funding_index = add(
                    m.funding_index,
                    funding_step(obs.index, m.policy.multiplier, rate_bps)?,
                )?;
                m.last_interval = interval;
            }
            SettleFunding { account, market } => {
                let index = self.market(market)?.funding_index;
                let a = self.account_mut(account)?;
                let p = a.positions.get_mut(&market).ok_or(Error::Missing)?;
                let amount = p.funding(index)?;
                p.funding_index = index;
                a.revision = revision;
                self.post(out, Owner::Funding, Owner::Trader(account), CASH, amount)?;
            }
            Fill {
                market,
                buyer,
                seller,
                buy_order,
                sell_order,
                qty,
                price,
            } => {
                self.fill(
                    market,
                    [(buyer, buy_order), (seller, sell_order)],
                    qty,
                    price,
                    now,
                    revision,
                    out,
                    rules,
                )?;
            }
            StartLiquidation { account } => {
                let a = self.account(account)?;
                if a.status != Status::Healthy
                    || !a.orders.is_empty()
                    || self.health(account, now)?.maintenance_headroom >= 0
                {
                    return Err(Error::Ineligible);
                }
                let a = self.account_mut(account)?;
                a.status = Status::Liquidating;
                a.revision = revision;
            }
            FinishLiquidation { account } => {
                self.finish(account, now, revision, out)?;
            }
            FundInsurance { amount } => {
                positive(amount)?;
                self.post(out, Owner::External, Owner::Insurance, CASH, amount)?;
            }
            Resolve { account } => {
                let a = self.account(account)?;
                if a.status != Status::Insolvent
                    || a.balances
                        .iter()
                        .any(|(&asset, &v)| asset != CASH && v != 0)
                {
                    return Err(Error::Ineligible);
                }
                let deficit = abs(*a.balances.get(&CASH).ok_or(Error::Missing)?)?;
                let cover = deficit.min(self.insurance);
                self.post(out, Owner::Insurance, Owner::Trader(account), CASH, cover)?;
                self.uncovered = add(self.uncovered, sub(deficit, cover)?)?;
                let a = self.account_mut(account)?;
                a.status = Status::Resolved;
                a.revision = revision;
            }
        }
        Ok(())
    }
    fn reserve(
        &mut self,
        account: Id,
        id: Id,
        order: Id,
        o: Order,
        now: u64,
        rules: AdmissionRules,
    ) -> Result<()> {
        let m = self.market(id)?;
        m.observation(now)?;
        let p = &m.policy;
        if order == 0
            || o.qty == 0
            || o.limit <= 0
            || o.limit % p.tick != 0
            || o.qty % p.lot != 0
            || abs(o.qty)? > p.max_order
        {
            return Err(Error::Invalid);
        }
        let a = self.account(account)?;
        if a.status != Status::Healthy {
            return Err(Error::Ineligible);
        }
        if matches!(a.mode,Mode::Isolated{market} if market!=id) {
            return Err(Error::Isolation);
        }
        if a.orders.contains_key(&order) {
            return Err(Error::Duplicate);
        }
        Self::permits(m, o.reduce_only)?;
        let pos = a.positions.get(&id).map_or(0, |p| p.qty);
        if o.reduce_only {
            let promised = a
                .orders
                .values()
                .filter(|o| o.market == id && o.reduce_only)
                .try_fold(0, |sum, o| add(sum, abs(o.qty)?))?;
            if pos == 0 || pos.signum() == o.qty.signum() || add(promised, abs(o.qty)?)? > abs(pos)?
            {
                return Err(Error::ReduceOnly);
            }
        }
        let max_position = p.max_position;
        let oi_limit = p.max_open_interest;
        let oi = m.open_interest;
        let previous = if rules == AdmissionRules::V1 {
            worst_lots(a, id)?
        } else {
            0
        };
        let buy = o.qty > 0;
        let reduce_only = o.reduce_only;
        self.account_mut(account)?.orders.insert(order, o);
        let a = self.account(account)?;
        match rules {
            AdmissionRules::V1 => {
                let peak = worst_lots(a, id)?;
                if !reduce_only
                    && (peak > max_position
                        || add(oi, peak.saturating_sub(abs(pos)?).max(0))? > oi_limit)
                    && peak > previous
                {
                    return Err(Error::Limit);
                }
            }
            AdmissionRules::V2 if !reduce_only => {
                let (long, short) = directional_lots(a, id)?;
                let (endpoint, existing) = if buy {
                    (long, pos.max(0))
                } else {
                    (short, (-pos).max(0))
                };
                // Counterparties can open throughout this path. The portion that
                // crosses flat creates new OI even when gross account size falls.
                let opening = endpoint - existing;
                if opening > 0
                    && (endpoint > max_position
                        || i128::from(oi) + i128::from(opening) > i128::from(oi_limit))
                {
                    return Err(Error::Limit);
                }
            }
            AdmissionRules::V2 => {}
        }
        let h = self.health(account, now)?;
        if !reduce_only && h.initial_headroom < 0 {
            return Err(Error::Margin);
        }
        Ok(())
    }
    fn permits(m: &Market, reduce: bool) -> Result<()> {
        match m.state {
            crate::Lifecycle::Active => Ok(()),
            crate::Lifecycle::ReduceOnly | crate::Lifecycle::SettlementOnly if reduce => Ok(()),
            _ => Err(Error::Lifecycle),
        }
    }
    fn consume_order(
        &mut self,
        account: Id,
        id: Id,
        order: Id,
        delta: i64,
        price: i64,
        now: u64,
    ) -> Result<bool> {
        let a = self.account(account)?;
        let old = a.positions.get(&id).map_or(0, |p| p.qty);
        let reduces = old != 0 && old.signum() != delta.signum() && abs(delta)? <= abs(old)?;
        if order == 0 {
            if a.status != Status::Liquidating
                || !a.orders.is_empty()
                || !reduces
                || self.health(account, now)?.maintenance_headroom >= 0
            {
                return Err(Error::Ineligible);
            }
            Self::permits(self.market(id)?, true)?;
            return Ok(true);
        }
        if a.status != Status::Healthy {
            return Err(Error::Ineligible);
        }
        let o = a.orders.get(&order).ok_or(Error::Missing)?;
        if o.market != id
            || o.qty.signum() != delta.signum()
            || abs(delta)? > abs(o.qty)?
            || (delta > 0 && price > o.limit)
            || (delta < 0 && price < o.limit)
        {
            return Err(Error::Invalid);
        }
        if o.reduce_only && !reduces {
            return Err(Error::ReduceOnly);
        }
        // A policy change can restrict an already resting order. Only a reducing fill may proceed.
        Self::permits(self.market(id)?, reduces)?;
        let remaining = sub(o.qty, delta)?;
        let orders = &mut self.account_mut(account)?.orders;
        if remaining == 0 {
            orders.remove(&order);
        } else {
            orders.get_mut(&order).ok_or(Error::Missing)?.qty = remaining;
        }
        Ok(reduces)
    }
    #[allow(clippy::too_many_arguments)]
    fn fill(
        &mut self,
        id: Id,
        sides: [(Id, Id); 2],
        qty: i64,
        price: i64,
        now: u64,
        revision: u64,
        out: &mut Vec<Posting>,
        rules: AdmissionRules,
    ) -> Result<()> {
        let m = self.market(id)?;
        let mark = m.observation(now)?.mark;
        positive(qty)?;
        positive(price)?;
        if sides[0].0 == sides[1].0
            || qty % m.policy.lot != 0
            || price % m.policy.tick != 0
            || sides.iter().all(|(_, o)| *o == 0)
        {
            return Err(Error::Invalid);
        }
        let policy = m.policy.clone();
        let index = m.funding_index;
        let mut oi = i128::from(m.open_interest);
        let mut both_reducing = true;
        for (j, (account, order)) in sides.into_iter().enumerate() {
            let delta = if j == 0 { qty } else { -qty };
            let reduces = self.consume_order(account, id, order, delta, price, now)?;
            both_reducing &= reduces;
            let a = self.account_mut(account)?;
            let old = a.positions.get(&id).copied().unwrap_or_default();
            let (position, realized, funding) = old.fill(delta, price, policy.multiplier, index)?;
            // A transfer can move a long between accounts while OI is already
            // at the representation limit. Bound the result after both legs.
            oi += i128::from(position.qty.max(0)) - i128::from(old.qty.max(0));
            if rules == AdmissionRules::V1 {
                narrow(oi)?;
            }
            if !reduces && abs(position.qty)? > policy.max_position {
                return Err(Error::Limit);
            }
            if position.qty == 0 {
                a.positions.remove(&id);
            } else {
                a.positions.insert(id, position);
            }
            a.revision = revision;
            self.post(out, Owner::Clearing, Owner::Trader(account), CASH, realized)?;
            self.post(out, Owner::Funding, Owner::Trader(account), CASH, funding)?;
            let value = notional(qty, price, policy.multiplier)?;
            self.post(
                out,
                Owner::Trader(account),
                Owner::Fees,
                CASH,
                charge(value, policy.fee_bps)?,
            )?;
            if order == 0 {
                self.post(
                    out,
                    Owner::Trader(account),
                    Owner::Insurance,
                    CASH,
                    charge(value, policy.liquidation_fee_bps)?,
                )?;
            }
            // Check the current full portfolio even for cached orders and record irrecoverable prices as failures.
            let h = self.health(account, now)?;
            if h.initial_headroom < 0 && order != 0 {
                if !reduces {
                    return Err(Error::Margin);
                }
                // Below initial margin, an ordinary close must at least preserve maintenance
                // headroom. Voluntarily crossing an extreme spread can increase a deficit.
                let old_value = notional(old.qty, mark, policy.multiplier)?;
                let new_value = notional(position.qty, mark, policy.multiplier)?;
                let released = sub(
                    policy.requirements(old_value)?.1,
                    policy.requirements(new_value)?.1,
                )?;
                let marked_fill = notional(qty, mark, policy.multiplier)?;
                let equity_change = i128::from(delta.signum())
                    * (i128::from(marked_fill) - i128::from(value))
                    - i128::from(charge(value, policy.fee_bps)?);
                if equity_change + i128::from(released) < 0 {
                    return Err(Error::Margin);
                }
            }
        }
        let m = self.market_mut(id)?;
        if oi < 0
            || (oi > i128::from(policy.max_open_interest)
                && oi > i128::from(m.open_interest)
                && !both_reducing)
        {
            return Err(Error::Limit);
        }
        m.open_interest = narrow(oi)?;
        Ok(())
    }
    fn finish(
        &mut self,
        account: Id,
        now: u64,
        revision: u64,
        out: &mut Vec<Posting>,
    ) -> Result<()> {
        let a = self.account(account)?;
        if a.status != Status::Liquidating {
            return Err(Error::Ineligible);
        }
        let h = self.health(account, now)?;
        let status = if h.maintenance_headroom >= 0 {
            Status::Healthy
        } else if a.positions.is_empty() && a.orders.is_empty() {
            // A flat insolvent portfolio sells its remaining noncash balances to a simulated
            // external collateral buyer at their configured haircut recovery values.
            let balances = a.balances.clone();
            for (asset, amount) in balances {
                if asset == CASH || amount == 0 {
                    continue;
                }
                let (_, proceeds) = self
                    .assets
                    .get(&asset)
                    .ok_or(Error::Missing)?
                    .value(amount, now)?;
                self.post(out, Owner::Trader(account), Owner::External, asset, amount)?;
                self.post(out, Owner::External, Owner::Trader(account), CASH, proceeds)?;
            }
            Status::Insolvent
        } else {
            return Err(Error::Ineligible);
        };
        let a = self.account_mut(account)?;
        a.status = status;
        a.revision = revision;
        Ok(())
    }
}
