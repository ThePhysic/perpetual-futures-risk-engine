use perp_risk_core::*;
use std::fs;
use std::path::Path;

fn vectors(file: &str, inputs: usize, outputs: usize, run: impl Fn(&[i64]) -> Result<Vec<i64>>) {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../research/vectors")
        .join(file);
    let data = fs::read_to_string(path).unwrap();
    for line in data.lines().skip(1) {
        let fields: Vec<_> = line.split(',').collect();
        assert_eq!(fields.len(), 1 + inputs + outputs);
        let params: Vec<i64> = fields[1..=inputs]
            .iter()
            .map(|s| s.parse().unwrap())
            .collect();
        let want = &fields[1 + inputs..];
        match run(&params) {
            Ok(values) => assert_eq!(
                values.iter().map(i64::to_string).collect::<Vec<_>>(),
                want,
                "{}",
                fields[0]
            ),
            Err(_) => assert!(want.iter().all(|v| *v == "ERR"), "{}", fields[0]),
        }
    }
}
#[test]
fn decimal_reference() {
    vectors("fills.csv", 5, 3, |v| {
        let position = Position {
            qty: v[0],
            basis: v[1],
            funding_index: 0,
        };
        let (new, realized, _) = position.fill(v[2], v[3], v[4], 0)?;
        Ok(vec![new.qty, new.basis, realized])
    });
    vectors("funding.csv", 5, 2, |v| {
        let pos = Position {
            qty: v[0],
            basis: v[0].checked_abs().ok_or(Error::Overflow)?,
            funding_index: v[4],
        };
        let index = v[4]
            .checked_add(funding_step(v[1], v[2], v[3])?)
            .ok_or(Error::Overflow)?;
        Ok(vec![index, pos.funding(index)?])
    });
    vectors("charges.csv", 2, 1, |v| Ok(vec![charge(v[0], v[1])?]));
}
#[cfg(feature = "engine")]
#[test]
fn progressive_tier_reference() {
    vectors("tiers.csv", 6, 2, |v| {
        let p = Policy {
            version: 1,
            multiplier: 1,
            tick: 1,
            lot: 1,
            max_order: 1,
            max_position: 1,
            max_open_interest: 1,
            max_age: 1,
            max_basis_bps: 0,
            max_funding_bps: 0,
            funding_interval: 1,
            fee_bps: 0,
            liquidation_fee_bps: 0,
            tiers: vec![
                Tier {
                    upper: v[1],
                    initial_bps: v[2],
                    maintenance_bps: v[3],
                },
                Tier {
                    upper: i64::MAX,
                    initial_bps: v[4],
                    maintenance_bps: v[5],
                },
            ],
        };
        p.validate()?;
        let (im, mm) = p.requirements(v[0])?;
        Ok(vec![im, mm])
    });
}
#[test]
fn every_small_fill_preserves_marked_value_and_sign_symmetry() {
    for qty in 1..=9 {
        for dust in 0..qty {
            let basis = qty * 17 + dust;
            for delta in -12..=12 {
                if delta == 0 {
                    continue;
                }
                for px in [2, 17, 89] {
                    let long = Position {
                        qty,
                        basis,
                        funding_index: -2,
                    };
                    let short = Position { qty: -qty, ..long };
                    let (a, r, f) = long.fill(delta, px, 1, 3).unwrap();
                    let (b, s, g) = short.fill(-delta, px, 1, 3).unwrap();
                    assert_eq!((a.qty, a.basis, r, f), (-b.qty, b.basis, -s, -g));
                    assert_eq!(
                        long.unrealized(px, 1).unwrap(),
                        r + a.unrealized(px, 1).unwrap()
                    );
                    assert_eq!(a.basis == 0, a.qty == 0);
                }
            }
        }
    }
}
