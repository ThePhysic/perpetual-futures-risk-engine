use borsh::to_vec;
use perp_local_margin::{Fault, Market, Trader, MARKET_SIZE, MARKET_TAG, TRADER_SIZE, TRADER_TAG};

fn market() -> Market {
    Market {
        tag: MARKET_TAG,
        authority: [1; 32],
        mint: [2; 32],
        vault: [3; 32],
        revision: 1,
        mark: 100,
        observed_slot: 7,
        max_age: 3,
        funding_slot: 7,
        funding_index: 0,
        initial_bps: 2000,
        maintenance_bps: 1000,
        fee_bps: 0,
        fees: 0,
        last_fill: 0,
    }
}
fn trader() -> Trader {
    Trader {
        tag: TRADER_TAG,
        market: [0; 32],
        owner: [4; 32],
        revision: 1,
        cash: 125,
        qty: 0,
        basis: 0,
        funding_index: 0,
    }
}
#[test]
fn layout_and_time_boundaries() {
    let m = market();
    assert_eq!(to_vec(&m).unwrap().len(), MARKET_SIZE);
    assert_eq!(to_vec(&trader()).unwrap().len(), TRADER_SIZE);
    assert_eq!(m.fresh(6), Err(Fault::Stale));
    assert_eq!(m.fresh(10), Ok(()));
    assert_eq!(m.fresh(11), Err(Fault::Stale));
}
#[test]
fn flat_debt_and_maintenance_equality_are_ineligible_for_liquidation() {
    let m = market();
    let mut t = trader();
    t.cash = -1;
    assert!(!t.health(&m).unwrap().liquidation_eligible());
    t.fill(1, 100, &m).unwrap();
    assert!(t.health(&m).unwrap().liquidation_eligible());
    t.cash = 10;
    assert!(!t.health(&m).unwrap().liquidation_eligible());
}
#[test]
fn mark_and_funding_conserve_opposite_positions_at_all_sampled_prices() {
    for qty in 1..=12 {
        for rate_step in [-10, 0, 10] {
            let mut m = market();
            let (mut a, mut b) = (trader(), trader());
            a.fill(qty, 100, &m).unwrap();
            b.fill(-qty, 100, &m).unwrap();
            m.funding_index = rate_step;
            for price in 1..=200 {
                m.mark = price;
                let (x, y) = (a.health(&m).unwrap(), b.health(&m).unwrap());
                assert_eq!(x.equity + y.equity, 250);
                assert_eq!(x.unrealized, -y.unrealized);
                assert_eq!(x.pending_funding, -y.pending_funding);
                assert!(x.initial >= x.maintenance);
            }
        }
    }
}
