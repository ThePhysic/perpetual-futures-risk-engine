use perp_risk_core::{Command, Engine, Observation};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Quote {
    pub asset_market: u64,
    pub price: i64,
    pub observed: u64,
    pub confidence_bps: u16,
}

/// The feed adapter maps two configured independent reference streams and a perp midpoint
/// to these fixed slots. The trusted scenario operator supplies those observations.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Prices {
    pub market: u64,
    pub sequence: u64,
    pub reference_a: Option<Quote>,
    pub reference_b: Option<Quote>,
    pub midpoint: Option<Quote>,
}

impl Prices {
    pub fn normalize(&self, core: &Engine, now: u64) -> Result<Command, String> {
        let m = core.market(self.market).map_err(|e| e.to_string())?;
        if self.sequence == 0 || m.price.is_some_and(|p| self.sequence <= p.sequence) {
            return Err("out-of-order feed batch".into());
        }
        // Invalid new data advances the sequence and halts valuation. Late packets
        // cannot revive the prior quote. Zero is the explicit invalid-price sentinel.
        let mut obs = Observation {
            mark: 0,
            index: 0,
            sequence: self.sequence,
            // A feed outage has a receipt time but no new source time. Keep
            // the source watermark so delayed, fresh recovery quotes can pass.
            observed: m.price.map_or(0, |previous| previous.observed),
        };
        if let (Some(a), Some(b), Some(mid)) =
            (&self.reference_a, &self.reference_b, &self.midpoint)
        {
            let quotes = [a, b, mid];
            if quotes.iter().all(|q| {
                q.asset_market == self.market
                    && q.price > 0
                    && q.confidence_bps <= 50
                    && now
                        .checked_sub(q.observed)
                        .is_some_and(|age| age <= m.policy.max_age)
            }) {
                let mean = (i128::from(a.price) + i128::from(b.price)) / 2;
                if (i128::from(a.price) - i128::from(b.price)).abs() * 10000
                    <= mean * i128::from(m.policy.max_basis_bps)
                {
                    obs.index = mean as i64;
                    obs.mark = mid.price;
                    obs.observed = quotes.iter().map(|q| q.observed).min().unwrap();
                }
            }
        }
        Ok(Command::Price {
            market: self.market,
            observation: obs,
        })
    }
}

pub fn funding(core: &Engine, market: u64, interval: u64, now: u64) -> Result<Command, String> {
    let m = core.market(market).map_err(|e| e.to_string())?;
    let obs = m.observation(now).map_err(|e| e.to_string())?;
    let cap = i128::from(m.policy.max_funding_bps);
    let premium = (i128::from(obs.mark) - i128::from(obs.index)) * 10000 / i128::from(obs.index);
    Ok(Command::Funding {
        market,
        interval,
        rate_bps: premium.clamp(-cap, cap) as i64,
    })
}
