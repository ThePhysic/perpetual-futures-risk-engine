use borsh::{BorshDeserialize, BorshSerialize};
use perp_risk_core::{charge, notional, Position};
#[cfg(feature = "processor")]
use pinocchio::program_error::ProgramError;

#[cfg(feature = "processor")]
mod processor;

pub const MARKET_TAG: u8 = 1;
pub const TRADER_TAG: u8 = 2;
pub const MARKET_SIZE: usize = 1 + 3 * 32 + 11 * 8;
pub const TRADER_SIZE: usize = 1 + 2 * 32 + 5 * 8;
pub const MULTIPLIER: i64 = 1;
pub const DECIMALS: u8 = 6;

#[repr(u32)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fault {
    Identity = 1,
    Revision,
    Arithmetic,
    Margin,
    Stale,
    Limit,
    Replay,
    Ineligible,
    Unauthorized,
    InvalidState,
}

#[cfg(feature = "processor")]
impl From<Fault> for ProgramError {
    fn from(error: Fault) -> Self {
        Self::Custom(error as u32)
    }
}

#[derive(Debug, Clone, BorshDeserialize, BorshSerialize)]
pub struct Market {
    pub tag: u8,
    pub authority: [u8; 32],
    pub mint: [u8; 32],
    pub vault: [u8; 32],
    pub revision: u64,
    pub mark: i64,
    pub observed_slot: u64,
    pub max_age: u64,
    pub funding_slot: u64,
    pub funding_index: i64,
    pub initial_bps: i64,
    pub maintenance_bps: i64,
    pub fee_bps: i64,
    pub fees: i64,
    pub last_fill: u64,
}

#[derive(Debug, Clone, BorshDeserialize, BorshSerialize)]
pub struct Trader {
    pub tag: u8,
    pub market: [u8; 32],
    pub owner: [u8; 32],
    pub revision: u64,
    pub cash: i64,
    pub qty: i64,
    pub basis: i64,
    pub funding_index: i64,
}

#[derive(BorshDeserialize, BorshSerialize)]
pub enum Operation {
    InitMarket {
        mark: i64,
        initial: i64,
        maintenance: i64,
        fee: i64,
        max_age: u64,
    },
    InitTrader,
    Deposit {
        amount: i64,
        trader_rev: u64,
    },
    Withdraw {
        amount: i64,
        trader_rev: u64,
        market_rev: u64,
    },
    Mark {
        price: i64,
        observed_slot: u64,
        market_rev: u64,
    },
    Configure {
        initial: i64,
        maintenance: i64,
        fee: i64,
        market_rev: u64,
    },
    Funding {
        rate_bps: i64,
        market_rev: u64,
    },
    SettleFunding {
        trader_rev: u64,
        market_rev: u64,
    },
    Fill {
        seq: u64,
        market_rev: u64,
        a_rev: u64,
        b_rev: u64,
        delta: i64,
        price: i64,
        liquidation: bool,
    },
}

#[derive(Debug, PartialEq, Eq)]
pub struct Health {
    pub equity: i64,
    pub initial: i64,
    pub maintenance: i64,
    pub unrealized: i64,
    pub pending_funding: i64,
}

impl Health {
    pub fn liquidation_eligible(&self) -> bool {
        // A valid positive maintenance rate gives every open position a
        // positive requirement. A flat debtor has no exposure left to close.
        self.maintenance > 0 && self.equity < self.maintenance
    }
}

impl Market {
    pub fn fresh(&self, slot: u64) -> Result<(), Fault> {
        if slot
            .checked_sub(self.observed_slot)
            .is_some_and(|age| age <= self.max_age)
        {
            Ok(())
        } else {
            Err(Fault::Stale)
        }
    }
}

impl Trader {
    fn position(&self) -> Position {
        Position {
            qty: self.qty,
            basis: self.basis,
            funding_index: self.funding_index,
        }
    }

    pub fn health(&self, market: &Market) -> Result<Health, Fault> {
        let position = self.position();
        let unrealized = position
            .unrealized(market.mark, MULTIPLIER)
            .map_err(|_| Fault::Arithmetic)?;
        let pending_funding = position
            .funding(market.funding_index)
            .map_err(|_| Fault::Arithmetic)?;
        let equity = i64::try_from(
            i128::from(self.cash) + i128::from(unrealized) + i128::from(pending_funding),
        )
        .map_err(|_| Fault::Arithmetic)?;
        let exposure =
            notional(self.qty, market.mark, MULTIPLIER).map_err(|_| Fault::Arithmetic)?;
        Ok(Health {
            equity,
            initial: charge(exposure, market.initial_bps).map_err(|_| Fault::Arithmetic)?,
            maintenance: charge(exposure, market.maintenance_bps).map_err(|_| Fault::Arithmetic)?,
            unrealized,
            pending_funding,
        })
    }

    pub fn fill(&mut self, delta: i64, price: i64, market: &Market) -> Result<i64, Fault> {
        let (p, realized, funding) = self
            .position()
            .fill(delta, price, MULTIPLIER, market.funding_index)
            .map_err(|_| Fault::Arithmetic)?;
        let n = notional(delta, price, MULTIPLIER).map_err(|_| Fault::Arithmetic)?;
        let fee = charge(n, market.fee_bps).map_err(|_| Fault::Arithmetic)?;
        self.cash = i64::try_from(
            i128::from(self.cash) + i128::from(realized) + i128::from(funding) - i128::from(fee),
        )
        .map_err(|_| Fault::Arithmetic)?;
        self.qty = p.qty;
        self.basis = p.basis;
        self.funding_index = p.funding_index;
        Ok(fee)
    }
}
