use perp_platform::{Action, Request, Venue};
use perp_risk_core::{Command, Mode};

#[test]
fn in_memory_financial_requests_are_idempotent_and_detect_conflicts() {
    let mut venue = Venue::default();
    let open = Request {
        id: 1,
        at: 1,
        action: Action::State(Command::Open {
            account: 1,
            mode: Mode::Cross,
        }),
    };
    assert!(venue.execute(&open).accepted);
    let deposit = Request {
        id: 2,
        at: 2,
        action: Action::State(Command::Deposit {
            account: 1,
            asset: 0,
            amount: 1000,
        }),
    };
    let original = venue.execute(&deposit);
    assert!(original.accepted);
    assert_eq!(venue.execute(&deposit), original);
    let withdrawal = Request {
        id: 3,
        at: 3,
        action: Action::State(Command::Withdraw {
            account: 1,
            asset: 0,
            amount: 1,
        }),
    };
    assert!(venue.execute(&withdrawal).accepted);
    assert_eq!(venue.execute(&deposit), original);
    assert!(
        !venue
            .execute(&Request {
                id: 2,
                ..withdrawal
            })
            .accepted
    );
    assert_eq!(venue.core().account(1).unwrap().balances[&0], 999);
    assert_eq!(venue.core().revision(), 3);
}
