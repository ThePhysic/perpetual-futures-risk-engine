#![cfg(feature = "engine")]
use perp_risk_core::*;
use Command::*;

fn policy() -> Policy {
    Policy {
        version: 1,
        multiplier: 1,
        tick: 1,
        lot: 1,
        max_order: 100,
        max_position: 200,
        max_open_interest: 500,
        max_age: 60,
        max_basis_bps: 200,
        max_funding_bps: 200,
        funding_interval: 10,
        fee_bps: 0,
        liquidation_fee_bps: 0,
        tiers: vec![Tier {
            upper: i64::MAX,
            initial_bps: 1000,
            maintenance_bps: 500,
        }],
    }
}
fn run(e: &mut Engine, c: Command) {
    e.apply(e.revision() + 1, e.now(), c).unwrap();
}
fn price(mark: i64, now: u64, seq: u64) -> Command {
    Price {
        market: 1,
        observation: Observation {
            mark,
            index: mark,
            observed: now,
            sequence: seq,
        },
    }
}
fn book(market: Id, account: Id, order: Id, qty: i64, limit: i64, reduce_only: bool) -> Command {
    Reserve {
        account,
        market,
        order,
        qty,
        limit,
        reduce_only,
    }
}
fn setup(long: i64) -> Engine {
    let mut e = Engine::default();
    run(
        &mut e,
        Configure {
            market: 1,
            policy: policy(),
        },
    );
    run(
        &mut e,
        Command::Lifecycle {
            market: 1,
            state: perp_risk_core::Lifecycle::Active,
        },
    );
    run(&mut e, price(100, 0, 1));
    for (account, amount) in [(1, long), (2, 5000), (3, 5000)] {
        run(
            &mut e,
            Open {
                account,
                mode: Mode::Cross,
            },
        );
        run(
            &mut e,
            Deposit {
                account,
                asset: CASH,
                amount,
            },
        );
    }
    e
}
fn trade(e: &mut Engine) {
    run(e, book(1, 1, 1, 10, 100, false));
    run(e, book(1, 2, 2, -10, 100, false));
    run(
        e,
        Fill {
            market: 1,
            buyer: 1,
            seller: 2,
            buy_order: 1,
            sell_order: 2,
            qty: 10,
            price: 100,
        },
    );
}
fn check_rejected(e: &mut Engine, c: Command, err: Error) {
    let old = e.clone();
    assert_eq!(e.apply(e.revision() + 1, e.now(), c), Err(err));
    assert_eq!(*e, old);
}
#[test]
fn exact_margin_reservation_and_rollback() {
    let mut e = setup(100);
    run(&mut e, book(1, 1, 1, 10, 100, false));
    assert_eq!(e.health(1, 0).unwrap().withdrawable_cash, 0);
    check_rejected(
        &mut e,
        Withdraw {
            account: 1,
            asset: CASH,
            amount: 1,
        },
        Error::Margin,
    );
    check_rejected(&mut e, book(1, 1, 3, 1, 100, false), Error::Margin);
    // Either side can execute first; opposite orders cannot net away the peak.
    run(&mut e, book(1, 1, 2, -10, 100, false));
    assert_eq!(e.health(1, 0).unwrap().reserved, 100);
    let before = e.clone();
    let n = e.revision();
    let result = e.apply_batch(&[
        (
            n + 1,
            0,
            Cancel {
                account: 1,
                order: 2,
            },
        ),
        (
            n + 2,
            0,
            Withdraw {
                account: 1,
                asset: CASH,
                amount: 1,
            },
        ),
    ]);
    assert_eq!(result, Err(Error::Margin));
    assert_eq!(before, e);
    run(
        &mut e,
        Cancel {
            account: 1,
            order: 2,
        },
    );
    run(
        &mut e,
        Cancel {
            account: 1,
            order: 1,
        },
    );
    assert_eq!(e.health(1, 0).unwrap().withdrawable_cash, 100);
}

#[test]
fn reserve_counts_opening_lots_on_a_reversal_in_either_direction() {
    let mut e = setup(1000);
    trade(&mut e);
    let mut p = policy();
    p.version = 2;
    p.max_open_interest = 11;
    run(
        &mut e,
        Configure {
            market: 1,
            policy: p,
        },
    );
    for (account, side) in [(1, -1), (2, 1)] {
        // Closing ten and opening one just fits the remaining OI. The next
        // order consumes another lot even though both endpoints remain <=10.
        run(&mut e, book(1, account, 4, 11 * side, 100, false));
        check_rejected(&mut e, book(1, account, 5, side, 100, false), Error::Limit);
        run(&mut e, Cancel { account, order: 4 });
        check_rejected(
            &mut e,
            book(1, account, 6, 12 * side, 100, false),
            Error::Limit,
        );
    }
    // Old receipts and snapshots retain the historical, less strict check.
    let legacy_order = book(1, 1, 7, -12, 100, false);
    let id = e.revision() + 1;
    e.apply_batch_v1(&[(id, 0, legacy_order)]).unwrap();
    assert_eq!(e.events().last().unwrap().rules, AdmissionRules::V1);
    assert_eq!(Engine::restore(e.snapshot()).unwrap(), e);

    let mut tightened = policy();
    tightened.version = 3;
    tightened.max_order = 5;
    tightened.max_position = 5;
    run(
        &mut e,
        Configure {
            market: 1,
            policy: tightened,
        },
    );
    // A grandfathered long can close. Its resting offers can only open
    // five short lots under the newly tightened account position limit.
    run(&mut e, book(1, 1, 8, -3, 100, false));
    check_rejected(&mut e, book(1, 1, 9, -1, 100, false), Error::Limit);
}

#[test]
fn reject_market_policy_that_cannot_admit_one_lot() {
    let mut p = policy();
    p.lot = 2;
    p.max_order = 1;
    assert_eq!(p.validate(), Err(Error::Invalid));
    let mut e = Engine::default();
    let config = Configure {
        market: 1,
        policy: p.clone(),
    };
    check_rejected(&mut e, config.clone(), Error::Invalid);
    e.apply_batch_v1(&[(1, 0, config)]).unwrap();
    assert_eq!(Engine::restore(e.snapshot()).unwrap(), e);
    p.max_order = 2;
    p.max_open_interest = 1;
    assert_eq!(p.validate(), Err(Error::Invalid));
    p.max_open_interest = 2;
    assert!(p.validate().is_ok());

    // A fractional minimum fill cannot be priced by the reservation formula,
    // whose execution fee is rounded once per whole minimum lot.
    let mut e = setup(1000);
    p.tick = 2;
    run(
        &mut e,
        Configure {
            market: 2,
            policy: p,
        },
    );
    run(
        &mut e,
        Price {
            market: 2,
            observation: Observation {
                mark: 100,
                index: 100,
                observed: 0,
                sequence: 1,
            },
        },
    );
    let mut order = Order {
        market: 2,
        qty: 1,
        limit: 100,
        reduce_only: false,
    };
    assert_eq!(
        e.projected_order(1, 1, order.clone(), 0),
        Err(Error::Invalid)
    );
    order.qty = 2;
    order.limit = 101;
    assert_eq!(
        e.projected_order(1, 1, order.clone(), 0),
        Err(Error::Invalid)
    );
    order.limit = 100;
    assert!(e.projected_order(1, 1, order, 0).is_ok());
}

#[test]
fn matched_transfer_at_maximum_open_interest() {
    let mut e = setup(i64::MAX / 8);
    let mut p = policy();
    p.version = 2;
    p.max_position = i64::MAX;
    p.max_open_interest = i64::MAX;
    p.max_order = i64::MAX;
    run(
        &mut e,
        Configure {
            market: 1,
            policy: p,
        },
    );
    run(&mut e, price(1, 0, 2));
    run(
        &mut e,
        Deposit {
            account: 2,
            asset: CASH,
            amount: i64::MAX / 8,
        },
    );
    run(&mut e, book(1, 3, 30, 1, 1, false)); // rests before OI reaches the cap
    run(&mut e, book(1, 1, 31, i64::MAX, 1, false));
    run(&mut e, book(1, 2, 32, -i64::MAX, 1, false));
    run(
        &mut e,
        Fill {
            market: 1,
            buyer: 1,
            seller: 2,
            buy_order: 31,
            sell_order: 32,
            qty: i64::MAX,
            price: 1,
        },
    );
    run(&mut e, book(1, 1, 33, -1, 1, true));
    let transfer = Fill {
        market: 1,
        buyer: 3,
        seller: 1,
        buy_order: 30,
        sell_order: 33,
        qty: 1,
        price: 1,
    };
    let before = e.clone();
    assert_eq!(
        e.apply_batch_v1(&[(e.revision() + 1, 0, transfer.clone())]),
        Err(Error::Overflow)
    );
    assert_eq!(e, before);
    run(&mut e, transfer);
    assert_eq!(e.market(1).unwrap().open_interest, i64::MAX);
    assert_eq!(e.account(1).unwrap().positions[&1].qty, i64::MAX - 1);
    assert_eq!(e.account(3).unwrap().positions[&1].qty, 1);
}
#[test]
fn marks_and_exactly_once_funding() {
    let mut e = setup(1000);
    trade(&mut e);
    let deposit = e.account(1).unwrap().balances[&CASH];
    run(&mut e, price(105, 0, 2));
    assert_eq!(e.account(1).unwrap().balances[&CASH], deposit);
    assert_eq!(e.health(1, 0).unwrap().marked_equity, deposit + 50);
    let id = e.revision() + 1;
    e.apply(
        id,
        10,
        Funding {
            market: 1,
            interval: 1,
            rate_bps: 100,
        },
    )
    .unwrap();
    assert_eq!(e.health(1, 10).unwrap().marked_equity, deposit + 40);
    for a in [1, 2] {
        run(
            &mut e,
            SettleFunding {
                account: a,
                market: 1,
            },
        );
    }
    let settled = e.clone();
    let event = e.events().last().unwrap().clone();
    e.apply(event.id, 11, event.command).unwrap();
    assert_eq!(e, settled);
    assert_eq!(e.account(1).unwrap().balances[&CASH], 990);
    assert_eq!(e.account(2).unwrap().balances[&CASH], 5010);
    assert_eq!(e.health(1, 10).unwrap().marked_equity, 1040);
    check_rejected(
        &mut e,
        Funding {
            market: 1,
            interval: 1,
            rate_bps: 100,
        },
        Error::Invalid,
    );
    e.apply(
        e.revision() + 1,
        20,
        Funding {
            market: 1,
            interval: 2,
            rate_bps: -100,
        },
    )
    .unwrap();
    run(&mut e, book(1, 1, 3, -3, 105, true));
    run(&mut e, book(1, 2, 4, 3, 105, true));
    run(
        &mut e,
        Fill {
            market: 1,
            buyer: 2,
            seller: 1,
            buy_order: 4,
            sell_order: 3,
            qty: 3,
            price: 105,
        },
    );
    assert_eq!(e.account(1).unwrap().balances[&CASH], 1015);
    assert_eq!(e.account(1).unwrap().positions[&1].basis, 700);
    assert_eq!(e.market(1).unwrap().open_interest, 7);
}
#[test]
fn isolation_and_asset_revaluation() {
    let mut e = setup(1000);
    run(
        &mut e,
        Open {
            account: 4,
            mode: Mode::Isolated { market: 1 },
        },
    );
    run(
        &mut e,
        Transfer {
            from: 1,
            to: 4,
            asset: CASH,
            amount: 200,
        },
    );
    assert_eq!(e.health(1, 0).unwrap().risk_equity, 800);
    run(
        &mut e,
        Configure {
            market: 2,
            policy: policy(),
        },
    );
    run(
        &mut e,
        Command::Lifecycle {
            market: 2,
            state: perp_risk_core::Lifecycle::Active,
        },
    );
    run(
        &mut e,
        Price {
            market: 2,
            observation: Observation {
                mark: 30,
                index: 30,
                observed: 0,
                sequence: 1,
            },
        },
    );
    check_rejected(&mut e, book(2, 4, 1, 2, 30, false), Error::Isolation);
    run(
        &mut e,
        Collateral {
            asset: 7,
            version: 1,
            scale: 100,
            weight_bps: 7500,
            max_age: 5,
        },
    );
    run(
        &mut e,
        CollateralPrice {
            asset: 7,
            price: 39,
            observed: 0,
            sequence: 1,
        },
    );
    run(
        &mut e,
        Deposit {
            account: 4,
            asset: 7,
            amount: 155,
        },
    );
    let h = e.health(4, 0).unwrap();
    assert_eq!((h.marked_equity, h.risk_equity), (260, 245));
    assert_eq!(e.health(4, 6), Err(Error::StalePrice));
    let n = e.revision();
    assert_eq!(
        e.apply(
            n + 1,
            6,
            Withdraw {
                account: 4,
                asset: 7,
                amount: 155
            }
        ),
        Err(Error::StalePrice)
    );
    run(
        &mut e,
        CollateralPrice {
            asset: 7,
            price: 0,
            observed: 0,
            sequence: 2,
        },
    );
    assert_eq!(e.health(4, 0), Err(Error::StalePrice));
}
#[test]
fn liquidation_requires_actual_fills_and_preserves_insurance_exhaustion() {
    let mut e = setup(100);
    trade(&mut e);
    check_rejected(&mut e, StartLiquidation { account: 1 }, Error::Ineligible);
    run(&mut e, FundInsurance { amount: 25 });
    run(&mut e, price(90, 0, 2));
    assert_eq!(e.health(1, 0).unwrap().maintenance_headroom, -45);
    run(&mut e, StartLiquidation { account: 1 });
    run(&mut e, book(1, 3, 3, 10, 85, false));
    let part = Fill {
        market: 1,
        buyer: 3,
        seller: 1,
        buy_order: 3,
        sell_order: 0,
        qty: 4,
        price: 85,
    };
    let id = e.revision() + 1;
    run(&mut e, part.clone());
    e.apply(id, 0, part).unwrap();
    assert_eq!(e.account(1).unwrap().positions[&1].qty, 6);
    check_rejected(&mut e, FinishLiquidation { account: 1 }, Error::Ineligible);
    run(
        &mut e,
        Fill {
            market: 1,
            buyer: 3,
            seller: 1,
            buy_order: 3,
            sell_order: 0,
            qty: 6,
            price: 85,
        },
    );
    run(&mut e, FinishLiquidation { account: 1 });
    assert_eq!(e.account(1).unwrap().status, Status::Insolvent);
    assert_eq!(e.account(1).unwrap().balances[&CASH], -50);
    run(&mut e, Resolve { account: 1 });
    assert_eq!(e.uncovered(), 25);
    assert_eq!(e.insurance(), 0);
    assert_eq!(e.account(1).unwrap().balances[&CASH], -25);
    check_rejected(&mut e, Resolve { account: 1 }, Error::Ineligible);
    let mut replay = Engine::default();
    replay.replay(e.events()).unwrap();
    assert_eq!(replay, e);
}
#[test]
fn stale_prices_policy_versions_and_reduce_only() {
    let mut e = setup(1000);
    trade(&mut e);
    run(&mut e, book(1, 1, 3, -6, 100, true));
    check_rejected(&mut e, book(1, 1, 4, -5, 100, true), Error::ReduceOnly);
    run(&mut e, Invalidate { market: 1 });
    check_rejected(
        &mut e,
        Withdraw {
            account: 1,
            asset: CASH,
            amount: 1,
        },
        Error::StalePrice,
    );
    run(
        &mut e,
        Cancel {
            account: 1,
            order: 3,
        },
    );
    run(
        &mut e,
        Price {
            market: 1,
            observation: Observation {
                mark: 70,
                index: 100,
                observed: 0,
                sequence: 2,
            },
        },
    );
    assert_eq!(e.health(1, 0), Err(Error::StalePrice));
    run(&mut e, price(100, 0, 3));
    let before = e.snapshot();
    let captured = e.revision() as usize;
    let mut p = policy();
    p.version = 2;
    p.tiers[0].initial_bps = 2000;
    run(
        &mut e,
        Configure {
            market: 1,
            policy: p,
        },
    );
    let h = e.health(1, 0).unwrap();
    assert_eq!(h.initial, 200);
    assert_eq!(h.contributions[0].version, 2);
    let mut old = Engine::restore(before).unwrap();
    assert_eq!(old.health(1, 0).unwrap().initial, 100);
    old.replay(&e.events()[captured..]).unwrap();
    assert_eq!(old, e);
    let mut bad = e.events()[captured].clone();
    bad.revision += 1;
    assert_eq!(old.replay(&[bad]), Err(Error::Conflict));
    run(
        &mut e,
        Command::Lifecycle {
            market: 1,
            state: perp_risk_core::Lifecycle::ReduceOnly,
        },
    );
    check_rejected(&mut e, book(1, 1, 10, 1, 100, false), Error::Lifecycle);
    run(&mut e, book(1, 1, 10, -1, 100, true));
}
#[test]
fn single_observation_fast_path_matches_staged_batch() {
    let mut fast = setup(1000);
    let mut staged = fast.clone();
    // Re-submit one existing record to exercise exactly the same one fresh update through the staged path.
    let prior = staged.events()[0].clone();
    for (n, c, t) in [
        (1, price(99, 2, 2), 2),
        (2, price(100, 1, 3), 3),
        (3, price(0, 4, 4), 4),
        (4, price(101, 5, 5), 5),
        (5, price(99, 6, 6), 4),
    ] {
        let id = 1000 + n;
        let a = fast.apply(id, t, c.clone());
        let b = staged.apply_batch(&[
            (prior.id, prior.now, prior.command.clone()),
            (id, t, c.clone()),
        ]);
        assert_eq!(a, b);
        assert_eq!(fast, staged);
        assert_eq!(
            fast.apply(id, t, c.clone()),
            staged.apply_batch(&[(prior.id, prior.now, prior.command.clone()), (id, t, c)])
        );
        assert_eq!(fast, staged);
    }
}
#[test]
fn ordinary_reductions_cannot_increase_a_margin_deficit() {
    let mut e = setup(100);
    trade(&mut e);
    run(&mut e, price(90, 0, 2));
    run(&mut e, book(1, 1, 4, -1, 10, true));
    run(&mut e, book(1, 3, 5, 1, 90, false));
    check_rejected(
        &mut e,
        Fill {
            market: 1,
            buyer: 3,
            seller: 1,
            buy_order: 5,
            sell_order: 4,
            qty: 1,
            price: 10,
        },
        Error::Margin,
    );
    run(
        &mut e,
        Fill {
            market: 1,
            buyer: 3,
            seller: 1,
            buy_order: 5,
            sell_order: 4,
            qty: 1,
            price: 90,
        },
    );
    assert_eq!(e.account(1).unwrap().positions[&1].qty, 9);
}
#[test]
fn collateral_recovery_posts_assets_and_cash_before_insurance() {
    let mut e = setup(10);
    run(
        &mut e,
        Collateral {
            asset: 7,
            version: 1,
            scale: 1,
            weight_bps: 5000,
            max_age: 5,
        },
    );
    run(
        &mut e,
        CollateralPrice {
            asset: 7,
            price: 100,
            observed: 0,
            sequence: 1,
        },
    );
    run(
        &mut e,
        Deposit {
            account: 1,
            asset: 7,
            amount: 2,
        },
    );
    trade(&mut e);
    run(&mut e, price(85, 0, 2));
    run(&mut e, StartLiquidation { account: 1 });
    run(&mut e, book(1, 3, 27, 10, 85, false));
    run(
        &mut e,
        Fill {
            market: 1,
            buyer: 3,
            seller: 1,
            buy_order: 27,
            sell_order: 0,
            qty: 10,
            price: 85,
        },
    );
    run(&mut e, FinishLiquidation { account: 1 });
    let e1 = e.events().last().unwrap();
    assert_eq!(e1.postings.len(), 2);
    assert_eq!((e1.postings[0].asset, e1.postings[0].amount), (7, 2));
    assert_eq!(e1.postings[1].amount, 100);
    run(&mut e, Resolve { account: 1 });
    assert_eq!(e.uncovered(), 40);
    assert_eq!(e.account(1).unwrap().balances[&7], 0);
}
