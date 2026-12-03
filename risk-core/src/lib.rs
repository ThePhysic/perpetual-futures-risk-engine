#![cfg_attr(not(feature = "engine"), no_std)]
#![forbid(unsafe_code)]
//! Linear cash-settled perpetuals. Prices and cash share quote-atom units.
#[cfg_attr(feature = "serde", derive(serde::Deserialize, serde::Serialize))]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Error {
    Invalid,
    Overflow,
    Missing,
    Duplicate,
    Conflict,
    OutOfOrder,
    StalePrice,
    Margin,
    Limit,
    Lifecycle,
    Isolation,
    ReduceOnly,
    Insufficient,
    Ineligible,
}
impl core::fmt::Display for Error {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        write!(f, "{:?}", self)
    }
}
#[cfg(feature = "engine")]
impl std::error::Error for Error {}

pub type Result<T> = core::result::Result<T, Error>;
fn narrow(x: i128) -> Result<i64> {
    i64::try_from(x).map_err(|_| Error::Overflow)
}
fn add(x: i64, y: i64) -> Result<i64> {
    x.checked_add(y).ok_or(Error::Overflow)
}
fn sub(x: i64, y: i64) -> Result<i64> {
    x.checked_sub(y).ok_or(Error::Overflow)
}
fn abs(x: i64) -> Result<i64> {
    x.checked_abs().ok_or(Error::Overflow)
}
fn positive(x: i64) -> Result<()> {
    if x > 0 {
        Ok(())
    } else {
        Err(Error::Invalid)
    }
}
/// Signed whole contract lots. Wire encodings use i64 for compatibility with SBF and C++.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Lots(i64);
impl Lots {
    pub fn new(raw: i64) -> Result<Self> {
        abs(raw)?;
        Ok(Self(raw))
    }
    pub fn value(self) -> i64 {
        self.0
    }
    pub fn notional(self, price: UnitPrice, multiplier: Multiplier) -> Result<Quote> {
        let raw = abs(self.0)?
            .checked_mul(price.0)
            .and_then(|v| v.checked_mul(multiplier.0))
            .ok_or(Error::Overflow)?;
        Ok(Quote(raw))
    }
}
/// Positive quote atoms per underlying unit.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct UnitPrice(i64);
impl UnitPrice {
    pub fn new(raw: i64) -> Result<Self> {
        positive(raw)?;
        Ok(Self(raw))
    }
}
/// Positive underlying units per contract lot.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Multiplier(i64);
impl Multiplier {
    pub fn new(raw: i64) -> Result<Self> {
        positive(raw)?;
        Ok(Self(raw))
    }
}
/// Signed settlement-currency atoms. Only nonnegative quote amounts can incur a percentage charge.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Quote(pub i64);
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BasisPoints(i64);
impl BasisPoints {
    pub fn new(raw: i64) -> Result<Self> {
        if (0..=10_000).contains(&raw) {
            Ok(Self(raw))
        } else {
            Err(Error::Invalid)
        }
    }
    pub fn charge(self, amount: Quote) -> Result<Quote> {
        if amount.0 < 0 {
            return Err(Error::Invalid);
        }
        Ok(Quote(narrow(
            (i128::from(amount.0) * i128::from(self.0) + 9_999) / 10_000,
        )?))
    }
}
pub fn notional(qty: i64, price: i64, multiplier: i64) -> Result<i64> {
    Ok(Lots::new(qty)?
        .notional(UnitPrice::new(price)?, Multiplier::new(multiplier)?)?
        .0)
}
pub fn charge(amount: i64, rate_bps: i64) -> Result<i64> {
    Ok(BasisPoints::new(rate_bps)?.charge(Quote(amount))?.0)
}
pub fn funding_step(price: i64, multiplier: i64, rate_bps: i64) -> Result<i64> {
    if !(-10_000..=10_000).contains(&rate_bps) {
        return Err(Error::Invalid);
    }
    narrow(i128::from(notional(1, price, multiplier)?) * i128::from(rate_bps) / 10_000)
}
#[cfg_attr(feature = "serde", derive(serde::Deserialize, serde::Serialize))]
#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
pub struct Position {
    pub qty: i64,
    /// Unsigned aggregate entry cost in quote atoms; display entry as basis/(|qty|*multiplier).
    pub basis: i64,
    pub funding_index: i64,
}
impl Position {
    fn validate(self) -> Result<()> {
        if self.basis < 0 || (self.qty == 0) != (self.basis == 0) {
            return Err(Error::Invalid);
        }
        abs(self.qty)?;
        Ok(())
    }
    pub fn unrealized(self, price: i64, multiplier: i64) -> Result<i64> {
        self.validate()?;
        Ok(self.qty.signum() * sub(notional(self.qty, price, multiplier)?, self.basis)?)
    }
    pub fn funding(self, index: i64) -> Result<i64> {
        self.validate()?;
        narrow(-i128::from(self.qty) * (i128::from(index) - i128::from(self.funding_index)))
    }
    pub fn fill(
        self,
        delta: i64,
        price: i64,
        multiplier: i64,
        funding_index: i64,
    ) -> Result<(Self, i64, i64)> {
        if delta == 0 {
            return Err(Error::Invalid);
        }
        let funding = self.funding(funding_index)?;
        let fill_notional = notional(delta, price, multiplier)?;
        let qty = add(self.qty, delta)?;
        abs(qty)?;
        let (basis, realized) = if self.qty.signum() == delta.signum() || self.qty == 0 {
            (add(self.basis, fill_notional)?, 0)
        } else {
            let closed = abs(delta)?.min(abs(self.qty)?);
            let consumed =
                narrow(i128::from(self.basis) * i128::from(closed) / i128::from(abs(self.qty)?))?;
            let proceeds = notional(closed, price, multiplier)?;
            let remainder = if qty.signum() == delta.signum() {
                sub(fill_notional, proceeds)?
            } else {
                sub(self.basis, consumed)?
            };
            (remainder, self.qty.signum() * sub(proceeds, consumed)?)
        };
        Ok((
            Self {
                qty,
                basis,
                funding_index,
            },
            realized,
            funding,
        ))
    }
}
#[cfg(feature = "engine")]
mod model;
#[cfg(feature = "engine")]
pub use model::*;
#[cfg(feature = "engine")]
mod engine;
#[cfg(feature = "engine")]
mod risk;
#[cfg(feature = "engine")]
pub use engine::{Engine, Snapshot};
