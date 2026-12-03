use crate::Position;
use std::collections::BTreeMap;

pub type Id = u64;
pub const CASH: Id = 0;

#[cfg_attr(feature = "serde", derive(serde::Deserialize, serde::Serialize))]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    Cross,
    Isolated { market: Id },
}

#[cfg_attr(feature = "serde", derive(serde::Deserialize, serde::Serialize))]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Lifecycle {
    Pending,
    Active,
    ReduceOnly,
    Paused,
    SettlementOnly,
    Delisted,
}

#[cfg_attr(feature = "serde", derive(serde::Deserialize, serde::Serialize))]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Tier {
    pub upper: i64,
    pub initial_bps: i64,
    pub maintenance_bps: i64,
}

#[cfg_attr(feature = "serde", derive(serde::Deserialize, serde::Serialize))]
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Policy {
    pub version: u64,
    pub multiplier: i64,
    pub tick: i64,
    pub lot: i64,
    pub max_order: i64,
    pub max_position: i64,
    pub max_open_interest: i64,
    pub max_age: u64,
    pub max_basis_bps: i64,
    pub max_funding_bps: i64,
    pub funding_interval: u64,
    pub fee_bps: i64,
    pub liquidation_fee_bps: i64,
    pub tiers: Vec<Tier>,
}

#[cfg_attr(feature = "serde", derive(serde::Deserialize, serde::Serialize))]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Observation {
    pub mark: i64,
    pub index: i64,
    pub observed: u64,
    pub sequence: u64,
}

#[cfg_attr(feature = "serde", derive(serde::Deserialize, serde::Serialize))]
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Command {
    Open {
        account: Id,
        mode: Mode,
    },
    Configure {
        market: Id,
        policy: Policy,
    },
    Lifecycle {
        market: Id,
        state: Lifecycle,
    },
    Price {
        market: Id,
        observation: Observation,
    },
    Invalidate {
        market: Id,
    },
    Collateral {
        asset: Id,
        version: u64,
        scale: i64,
        weight_bps: i64,
        max_age: u64,
    },
    CollateralPrice {
        asset: Id,
        price: i64,
        observed: u64,
        sequence: u64,
    },
    Deposit {
        account: Id,
        asset: Id,
        amount: i64,
    },
    Withdraw {
        account: Id,
        asset: Id,
        amount: i64,
    },
    Transfer {
        from: Id,
        to: Id,
        asset: Id,
        amount: i64,
    },
    Reserve {
        account: Id,
        market: Id,
        order: Id,
        qty: i64,
        limit: i64,
        reduce_only: bool,
    },
    Cancel {
        account: Id,
        order: Id,
    },
    Fill {
        market: Id,
        buyer: Id,
        seller: Id,
        buy_order: Id,
        sell_order: Id,
        qty: i64,
        price: i64,
    },
    Funding {
        market: Id,
        interval: u64,
        rate_bps: i64,
    },
    SettleFunding {
        account: Id,
        market: Id,
    },
    StartLiquidation {
        account: Id,
    },
    FinishLiquidation {
        account: Id,
    },
    FundInsurance {
        amount: i64,
    },
    Resolve {
        account: Id,
    },
}

#[cfg_attr(feature = "serde", derive(serde::Deserialize, serde::Serialize))]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Status {
    Healthy,
    Liquidating,
    Insolvent,
    Resolved,
}

#[cfg_attr(feature = "serde", derive(serde::Deserialize, serde::Serialize))]
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Order {
    pub market: Id,
    pub qty: i64,
    pub limit: i64,
    pub reduce_only: bool,
}

#[cfg_attr(feature = "serde", derive(serde::Deserialize, serde::Serialize))]
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Account {
    pub mode: Mode,
    pub balances: BTreeMap<Id, i64>,
    pub positions: BTreeMap<Id, Position>,
    pub orders: BTreeMap<Id, Order>,
    pub status: Status,
    pub revision: u64,
}

#[cfg_attr(feature = "serde", derive(serde::Deserialize, serde::Serialize))]
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Market {
    pub policy: Policy,
    pub state: Lifecycle,
    pub price: Option<Observation>,
    pub valid: bool,
    pub funding_index: i64,
    pub last_interval: u64,
    pub open_interest: i64,
}

#[cfg_attr(feature = "serde", derive(serde::Deserialize, serde::Serialize))]
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Asset {
    pub version: u64,
    pub scale: i64,
    pub weight_bps: i64,
    pub max_age: u64,
    pub price: i64,
    pub observed: u64,
    pub sequence: u64,
}

#[cfg_attr(feature = "serde", derive(serde::Deserialize, serde::Serialize))]
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Contribution {
    pub market: Id,
    pub version: u64,
    pub mark: i64,
    pub notional: i64,
    pub upnl: i64,
    pub funding: i64,
    pub initial: i64,
    pub maintenance: i64,
    pub reserved: i64,
}

#[cfg_attr(feature = "serde", derive(serde::Deserialize, serde::Serialize))]
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Health {
    pub marked_equity: i64,
    pub risk_equity: i64,
    pub collateral: i64,
    pub adjusted_collateral: i64,
    pub gross: i64,
    pub net: i64,
    pub initial: i64,
    pub maintenance: i64,
    pub reserved: i64,
    pub initial_headroom: i64,
    pub maintenance_headroom: i64,
    pub withdrawable_cash: i64,
    pub contributions: Vec<Contribution>,
}

#[cfg_attr(feature = "serde", derive(serde::Deserialize, serde::Serialize))]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Owner {
    Trader(Id),
    External,
    Fees,
    Insurance,
    Clearing,
    Funding,
}
#[cfg_attr(feature = "serde", derive(serde::Deserialize, serde::Serialize))]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Posting {
    pub debit: Owner,
    pub credit: Owner,
    pub asset: Id,
    pub amount: i64,
}
/// A historical decision must be reproduced under its original admission rules.
/// Before rule versions were recorded, all financial events used V1.
#[cfg_attr(feature = "serde", derive(serde::Deserialize, serde::Serialize))]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum AdmissionRules {
    #[default]
    V1,
    V2,
}

#[cfg(feature = "serde")]
fn legacy_event(rules: &AdmissionRules) -> bool {
    *rules == AdmissionRules::V1
}

#[cfg_attr(feature = "serde", derive(serde::Deserialize, serde::Serialize))]
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Event {
    pub id: Id,
    pub revision: u64,
    pub now: u64,
    pub command: Command,
    pub postings: Vec<Posting>,
    #[cfg_attr(
        feature = "serde",
        serde(default, skip_serializing_if = "legacy_event")
    )]
    pub rules: AdmissionRules,
}
