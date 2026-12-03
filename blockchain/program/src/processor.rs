use super::*;
use perp_risk_core::funding_step;
use solana_program::{
    account_info::AccountInfo,
    clock::Clock,
    entrypoint,
    entrypoint::ProgramResult,
    program::{invoke, invoke_signed},
    program_option::COption,
    program_pack::Pack,
    pubkey::Pubkey,
    sysvar::Sysvar,
};
use spl_token::state::{Account as TokenAccount, AccountState, Mint};

entrypoint!(process);

fn require(ok: bool, err: Fault) -> ProgramResult {
    if ok {
        Ok(())
    } else {
        Err(err.into())
    }
}
fn signer(a: &AccountInfo) -> ProgramResult {
    require(a.is_signer, Fault::Unauthorized)
}
fn check_rev(actual: u64, expected: u64) -> ProgramResult {
    require(actual == expected, Fault::Revision)
}
fn next(rev: u64) -> Result<u64, Fault> {
    rev.checked_add(1).ok_or(Fault::Arithmetic)
}
fn account(a: &AccountInfo, program: &Pubkey, size: usize, tag: u8) -> ProgramResult {
    require(
        a.owner == program && a.data_len() == size && a.try_borrow_data()?[0] == tag,
        Fault::Identity,
    )
}
fn market(a: &AccountInfo, pid: &Pubkey) -> Result<Market, ProgramError> {
    account(a, pid, MARKET_SIZE, MARKET_TAG)?;
    Market::try_from_slice(&a.try_borrow_data()?).map_err(|_| Fault::InvalidState.into())
}
fn trader(a: &AccountInfo, pid: &Pubkey, market_key: &Pubkey) -> Result<Trader, ProgramError> {
    account(a, pid, TRADER_SIZE, TRADER_TAG)?;
    let t = Trader::try_from_slice(&a.try_borrow_data()?).map_err(|_| Fault::InvalidState)?;
    require(t.market == market_key.to_bytes(), Fault::Identity)?;
    Ok(t)
}
fn save<T: BorshSerialize>(a: &AccountInfo, value: &T) -> ProgramResult {
    require(a.is_writable, Fault::Identity)?;
    value
        .serialize(&mut &mut a.try_borrow_mut_data()?[..])
        .map_err(|_| Fault::InvalidState.into())
}
fn policy(initial: i64, maintenance: i64, fee: i64) -> ProgramResult {
    require(
        maintenance > 0 && maintenance < initial && initial <= 10_000 && (0..=100).contains(&fee),
        Fault::Limit,
    )
}
fn token(
    acct: &AccountInfo,
    mint: &Pubkey,
    authority: &Pubkey,
) -> Result<TokenAccount, ProgramError> {
    require(acct.owner == &spl_token::ID, Fault::Identity)?;
    let t = TokenAccount::unpack(&acct.try_borrow_data()?)?;
    require(
        t.mint == *mint && t.owner == *authority && t.state == AccountState::Initialized,
        Fault::Identity,
    )?;
    Ok(t)
}
fn admin(a: &AccountInfo, m: &Market) -> ProgramResult {
    signer(a)?;
    require(a.key.to_bytes() == m.authority, Fault::Unauthorized)
}
fn reducing(before: i64, after: i64) -> bool {
    before != 0
        && (after == 0
            || (before.signum() == after.signum() && after.unsigned_abs() < before.unsigned_abs()))
}
fn risk_after(old: &Trader, updated: &Trader, m: &Market) -> ProgramResult {
    let after = updated.health(m)?;
    if after.equity >= after.initial {
        return Ok(());
    }
    let before = old.health(m)?;
    require(
        reducing(old.qty, updated.qty)
            && i128::from(after.equity) - i128::from(after.initial)
                >= i128::from(before.equity) - i128::from(before.initial),
        Fault::Margin,
    )
}
fn process(pid: &Pubkey, accounts: &[AccountInfo], bytes: &[u8]) -> ProgramResult {
    let op = Operation::try_from_slice(bytes).map_err(|_| ProgramError::InvalidInstructionData)?;
    let slot = Clock::get()?.slot;
    match op {
        Operation::InitMarket {
            mark,
            initial,
            maintenance,
            fee,
            max_age,
        } => {
            let [ma, authority, mint, vault] = accounts else {
                return Err(ProgramError::NotEnoughAccountKeys);
            };
            signer(ma)?;
            signer(authority)?;
            account(ma, pid, MARKET_SIZE, 0)?;
            policy(initial, maintenance, fee)?;
            require(mark > 0 && (1..=4096).contains(&max_age), Fault::Limit)?;
            require(mint.owner == &spl_token::ID, Fault::Identity)?;
            let mint_data = Mint::unpack(&mint.try_borrow_data()?)?;
            require(
                mint_data.decimals == DECIMALS
                    && mint_data.mint_authority == COption::Some(*authority.key)
                    && mint_data.freeze_authority == COption::None,
                Fault::Identity,
            )?;
            let (custody, _) = Pubkey::find_program_address(&[b"custody", ma.key.as_ref()], pid);
            let v = token(vault, mint.key, &custody)?;
            require(
                v.delegate == COption::None && v.close_authority == COption::None && v.amount == 0,
                Fault::Identity,
            )?;
            save(
                ma,
                &Market {
                    tag: MARKET_TAG,
                    authority: authority.key.to_bytes(),
                    mint: mint.key.to_bytes(),
                    vault: vault.key.to_bytes(),
                    revision: 1,
                    mark,
                    observed_slot: slot,
                    max_age,
                    funding_slot: slot,
                    funding_index: 0,
                    initial_bps: initial,
                    maintenance_bps: maintenance,
                    fee_bps: fee,
                    fees: 0,
                    last_fill: 0,
                },
            )
        }
        Operation::InitTrader => {
            let [ma, ta, owner] = accounts else {
                return Err(ProgramError::NotEnoughAccountKeys);
            };
            signer(ta)?;
            signer(owner)?;
            let m = market(ma, pid)?;
            account(ta, pid, TRADER_SIZE, 0)?;
            save(
                ta,
                &Trader {
                    tag: TRADER_TAG,
                    market: ma.key.to_bytes(),
                    owner: owner.key.to_bytes(),
                    revision: 1,
                    cash: 0,
                    qty: 0,
                    basis: 0,
                    funding_index: m.funding_index,
                },
            )
        }
        Operation::Deposit { amount, trader_rev }
        | Operation::Withdraw {
            amount, trader_rev, ..
        } => {
            let [ma, ta, owner, wallet, mint, vault, custody, token_program] = accounts else {
                return Err(ProgramError::NotEnoughAccountKeys);
            };
            let m = market(ma, pid)?;
            let mut t = trader(ta, pid, ma.key)?;
            signer(owner)?;
            check_rev(t.revision, trader_rev)?;
            require(t.owner == owner.key.to_bytes(), Fault::Unauthorized)?;
            require(amount > 0 && wallet.key != vault.key, Fault::Limit)?;
            require(
                token_program.key == &spl_token::ID
                    && token_program.executable
                    && m.mint == mint.key.to_bytes()
                    && m.vault == vault.key.to_bytes(),
                Fault::Identity,
            )?;
            let (pda, bump) = Pubkey::find_program_address(&[b"custody", ma.key.as_ref()], pid);
            require(pda == *custody.key, Fault::Identity)?;
            token(wallet, mint.key, owner.key)?;
            token(vault, mint.key, custody.key)?;
            let bump_seed = [bump];
            let seeds: &[&[u8]] = &[b"custody", ma.key.as_ref(), &bump_seed];
            let withdraw = matches!(op, Operation::Withdraw { .. });
            let (src, dst, auth) = if let Operation::Withdraw { market_rev, .. } = op {
                check_rev(m.revision, market_rev)?;
                m.fresh(slot)?;
                t.cash = t.cash.checked_sub(amount).ok_or(Fault::Arithmetic)?;
                let h = t.health(&m)?;
                require(
                    t.cash >= 0
                        && i128::from(h.equity) - i128::from(h.unrealized.max(0))
                            >= i128::from(h.initial),
                    Fault::Margin,
                )?;
                (vault, wallet, custody)
            } else {
                t.cash = t.cash.checked_add(amount).ok_or(Fault::Arithmetic)?;
                (wallet, vault, owner)
            };
            let transfer = spl_token::instruction::transfer_checked(
                &spl_token::ID,
                src.key,
                mint.key,
                dst.key,
                auth.key,
                &[],
                amount as u64,
                DECIMALS,
            )?;
            let infos = [
                src.clone(),
                mint.clone(),
                dst.clone(),
                auth.clone(),
                token_program.clone(),
            ];
            if withdraw {
                invoke_signed(&transfer, &infos, &[seeds])?;
            } else {
                invoke(&transfer, &infos)?;
            }
            t.revision = next(t.revision)?;
            save(ta, &t)
        }
        Operation::Mark { market_rev, .. }
        | Operation::Configure { market_rev, .. }
        | Operation::Funding { market_rev, .. } => {
            let [ma, authority] = accounts else {
                return Err(ProgramError::NotEnoughAccountKeys);
            };
            let mut m = market(ma, pid)?;
            admin(authority, &m)?;
            check_rev(m.revision, market_rev)?;
            match op {
                Operation::Mark {
                    price,
                    observed_slot,
                    ..
                } => {
                    require(price > 0, Fault::Limit)?;
                    require(observed_slot >= m.observed_slot, Fault::Stale)?;
                    m.observed_slot = observed_slot;
                    m.fresh(slot)?;
                    m.mark = price;
                }
                Operation::Configure {
                    initial,
                    maintenance,
                    fee,
                    ..
                } => {
                    policy(initial, maintenance, fee)?;
                    m.initial_bps = initial;
                    m.maintenance_bps = maintenance;
                    m.fee_bps = fee;
                }
                Operation::Funding { rate_bps, .. } => {
                    m.fresh(slot)?;
                    require(
                        slot > m.funding_slot && (-100..=100).contains(&rate_bps),
                        Fault::Limit,
                    )?;
                    let step = funding_step(m.mark, MULTIPLIER, rate_bps)
                        .map_err(|_| Fault::Arithmetic)?;
                    m.funding_index = m.funding_index.checked_add(step).ok_or(Fault::Arithmetic)?;
                    m.funding_slot = slot;
                }
                _ => unreachable!(),
            }
            m.revision = next(m.revision)?;
            save(ma, &m)
        }
        Operation::SettleFunding {
            trader_rev,
            market_rev,
        } => {
            let [ma, ta] = accounts else {
                return Err(ProgramError::NotEnoughAccountKeys);
            };
            let m = market(ma, pid)?;
            let mut t = trader(ta, pid, ma.key)?;
            check_rev(t.revision, trader_rev)?;
            check_rev(m.revision, market_rev)?;
            require(t.funding_index != m.funding_index, Fault::Replay)?;
            let payment = t
                .position()
                .funding(m.funding_index)
                .map_err(|_| Fault::Arithmetic)?;
            t.cash = t.cash.checked_add(payment).ok_or(Fault::Arithmetic)?;
            t.funding_index = m.funding_index;
            t.revision = next(t.revision)?;
            save(ta, &t)
        }
        Operation::Fill {
            seq,
            market_rev,
            a_rev,
            b_rev,
            delta,
            price,
            liquidation,
        } => {
            let [ma, aa, ba, authority] = accounts else {
                return Err(ProgramError::NotEnoughAccountKeys);
            };
            let mut m = market(ma, pid)?;
            admin(authority, &m)?;
            require(seq == next(m.last_fill)?, Fault::Replay)?;
            check_rev(m.revision, market_rev)?;
            require(aa.key != ba.key, Fault::Identity)?;
            let old_a = trader(aa, pid, ma.key)?;
            let old_b = trader(ba, pid, ma.key)?;
            require(old_a.owner != old_b.owner, Fault::Identity)?;
            check_rev(old_a.revision, a_rev)?;
            check_rev(old_b.revision, b_rev)?;
            m.fresh(slot)?;
            require(
                price > 0
                    && delta != 0
                    && (i128::from(price) - i128::from(m.mark)).abs() * 10 <= i128::from(m.mark),
                Fault::Limit,
            )?;
            let mut a = old_a.clone();
            let mut b = old_b.clone();
            let fee_a = a.fill(delta, price, &m)?;
            let fee_b = b.fill(delta.checked_neg().ok_or(Fault::Arithmetic)?, price, &m)?;
            if liquidation {
                let h = old_a.health(&m)?;
                require(
                    h.equity < h.maintenance && reducing(old_a.qty, a.qty),
                    Fault::Ineligible,
                )?;
            } else {
                risk_after(&old_a, &a, &m)?;
            }
            risk_after(&old_b, &b, &m)?;
            m.fees = m
                .fees
                .checked_add(fee_a)
                .and_then(|sum| sum.checked_add(fee_b))
                .ok_or(Fault::Arithmetic)?;
            m.last_fill = seq;
            m.revision = next(m.revision)?;
            a.revision = next(a.revision)?;
            b.revision = next(b.revision)?;
            save(aa, &a)?;
            save(ba, &b)?;
            save(ma, &m)
        }
    }
}
