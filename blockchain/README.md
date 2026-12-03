# Local Solana margin program

A compiled SBF program holds a small linear perpetual market and validates both sides of each fill. An independent Rust process reads finalized account bytes from local RPC and evaluates them with the same checked integer model. The simulator journal and this local chain each own their respective accounts. An execution in one environment has no power to settle an account in the other.

## Reproduce the experiment

Use Linux or WSL2, a native Rust toolchain, Python with uv or venv, and Agave 2.3.13 with its SBF platform-tools v1.48. The program and indexer have committed Cargo lockfiles. The signing client uses solders 0.26.0. The following setup uses the official Linux x86-64 release. [Agave 2.3.13 release](https://github.com/anza-xyz/agave/releases/tag/v2.3.13)

```bash
mkdir -p "$HOME/.local/opt/perp-agave-2.3.13"
(
  cd "$HOME/.local/opt/perp-agave-2.3.13"
  curl -fsSLO https://github.com/anza-xyz/agave/releases/download/v2.3.13/solana-release-x86_64-unknown-linux-gnu.tar.bz2
  echo 'c43539ebdf6942472e8b87635d6ea55f428a51e3d0219f7b6f720fc6b19fade0  solana-release-x86_64-unknown-linux-gnu.tar.bz2' | sha256sum -c
  tar xjf solana-release-x86_64-unknown-linux-gnu.tar.bz2
)
export PATH="$HOME/.local/opt/perp-agave-2.3.13/solana-release/bin:$PATH"
bash blockchain/run-local.sh
cargo test --locked --manifest-path blockchain/program/Cargo.toml
```

The script compiles the ELF, installs it into a fresh validator genesis with upgrades disabled, provisions an SPL Token mint and token accounts, signs transactions, inspects their execution metadata, runs the indexer, and closes the temporary validator. The default report is `blockchain/.local/local-validator.json`. Give the script a path as its first argument to retain a report elsewhere. Local RPC uses port 18899. Ephemeral keypairs and the validator ledger are discarded. Public addresses, signatures, slots and compute charges can vary per run.

### Dependency checks

The SBF program uses Pinocchio 0.9.3 for the entrypoint, account borrows, clock and PDA syscalls, and pinocchio-token 0.4.0 for legacy SPL account decoding and checked transfers. The native indexer depends on the program's state layout and valuation with its transaction processor feature disabled. This leaves validator bindings out of the native indexing process. The SBF and indexer lockfiles contain 24 and 47 packages respectively at this revision. Audit both complete lockfiles, including build-time and target-specific dependencies, with warnings denied.

```bash
cargo audit --deny warnings --file blockchain/program/Cargo.lock
cargo audit --deny warnings --file blockchain/indexer/Cargo.lock
cargo +solana tree --locked --manifest-path blockchain/program/Cargo.toml --target sbf-solana-solana -e features,normal
cargo tree --locked --manifest-path blockchain/indexer/Cargo.toml -e features,normal
```

The checks passed with cargo-audit 0.22.0 against RustSec database revision `95ffa3a6ea9f8b8b614bc6c85eff2937f9cc758b` and zero exceptions. They cover the two application dependency graphs. The separately distributed validator binary and Python signing fixture have their own dependency provenance.

## Financial and account model

| Account | Layout | Checks and purpose |
| --- | --- | --- |
| Market | 185 bytes, bounded Borsh | Contains the mint, vault, authority, mark and observed slot, risk rates, funding index, accrued fees, revision, and last fill sequence. Initialization requires the new market key and the test mint authority to sign. |
| Trader | 105 bytes, bounded Borsh | A signed initialization binds a new account to a market and owner. Holds signed cash, signed lot count, unsigned total entry basis, funding checkpoint, and revision. |
| SPL vault | 165-byte legacy token account | Its owner is derived from the market key and the seed `custody`. Initialization verifies mint, owner, empty balance, and absence of delegate and close authority. |
| User wallet | Legacy token account for the specified mint | The program verifies its owner against the trader, validates the canonical vault, and uses SPL `TransferChecked` for withdrawals and deposits. |

The bounded market uses a one-unit contract multiplier and settlement atoms worth one millionth of a test token. The shared Rust core computes signed P&L and funding, proportional basis consumption, and upward-rounded margin and fees. The account stores total entry basis so partial closures can carry the remainder exactly. Equity includes settled cash, signed unrealized P&L and pending funding. The simple on-chain policy is a single-market margin schedule. Cross-market reservations, multi-collateral risk, the insurance waterfall and calibration reside in the simulator.

An authorized, test-only source controls the mark, bounded funding rates, configuration, and matched fills. This authority must report observations truthfully, select genuine counterparties, and sequence trades fairly. Oracle updates include the source observation slot. The program checks freshness against the transaction clock, enforces monotonic observations, and rejects future observations. The rate can change by a signed funding increment of up to 100 basis points once per slot. This accelerated interval exercises the cumulative index in a local test. Market initialization specifies the oracle lifetime. Configuration requires `0 < maintenance < initial <= 10000` in basis points, and fees of 0–100 bps.

Trades specify both trader revisions, the market revision and the next contiguous fill number. Funding and fees are applied to both sides before the projected positions are checked. A risk-increasing fill requires equity at least equal to initial margin. A distressed trader may reduce without crossing zero when maintenance headroom improves or stays equal. Trading fees and execution losses enter this comparison. A liquidation fill requires the target strictly below maintenance and a reduction in its absolute exposure. The counterparty is subject to ordinary risk checks. Fill prices are constrained to a band of ±10% around a fresh mark. Withdrawals require settled cash, freshness, and sufficient projected initial-margin collateral after excluding positive unrealized trading P&L. Deposits remain possible with expired marks. A replay, invalid authorization, bad valuation or arithmetic error causes the transaction to roll back. The harness checks byte-for-byte protocol and token state on rejected operations. Network fees are separately visible in the receipt.

## Indexing and recovery

```text
Signed instruction -> Local validator -> Committed program and SPL account state
                                              |
                                    Finalized multi-account RPC
                                              |
                              Rust indexer -> local durable checkpoint
```

`perp-local-index once|watch URL CHECKPOINT PROGRAM MARKET TRADER...` accepts a loopback HTTP RPC endpoint. Each poll reads a single explicitly registered group of up to 100 accounts at one finalized context slot, verifies owners, discriminators and market relationships, then recomputes equity and margin. The checkpoint binds the projection to its genesis hash, program, and account set. A lock serializes writers. A minimum context slot prevents regression. Reordering registered traders preserves the binding. The reader checks the validator genesis again after fetching the snapshot. A successful poll creates a unique temporary file in the destination directory, flushes it, atomically replaces the checkpoint, and synchronizes its parent directory. A watch process emits structured diagnostics and retries transient errors. Read health together with the observed slot and freshness flag.

The demo checkpoints the opened positions, stops indexing, changes funding and the mark, and restarts from the previous checkpoint. Its output records old and authoritative values for each changed account. A repeated observation with unchanged financial state produces an empty difference set. The checkpoint gives current state and the most recent reconciliation. Full event history requires the retained validator ledger or a separate archival source. Finalized single-validator recovery exercises missed observations and does not reproduce multi-validator forks. The signed client resolves a deliberately lost submission response by looking up the previously signed transaction at finalized commitment. Temporary lookup failures retry that same signature until the observation deadline. An unresolved outcome leaves that identifier available for investigation.

## Scope and evidence

The program uses a controlled local oracle, authorized matching, isolated market accounts and a simulated mint authority. A program account has a fixed number of positions, so a paired fill reads and writes one market and two trader accounts. Transactions competing for that market serialize on its writable account. This design bounds per-instruction computation and limits parallelism within a market. A vault transfer adds a token CPI and PDA verification, which can cost more than the two-sided arithmetic on a fill. These measurements describe local instruction workloads in one market and one validator.

The demonstration includes independent shared cases for long and short partial closure and full closure, arithmetic and authorization failures, funding, oracle degradation and liquidation. Source code, exact inputs, on-chain receipts, account snapshots, and recovered state allow a reviewer to reconstruct each assertion. This simulation has no financial security audit or production deployment.

### Recorded run

Agave 2.3.13 processed 39 signed transactions, including 14 expected rejections. Each example below includes the entire transaction and its compute-budget instruction. Account counts include the fee payer and program IDs. Deposits and withdrawals require the owner and the fee payer to sign, and charge two signature fees.

| Transaction | Compute units | Message accounts | Fee in lamports |
| --- | ---: | ---: | ---: |
| Deposit test collateral | 12,313 | 11 | 10,000 |
| Open paired positions | 6,792 | 6 | 5,000 |
| Settle funding for one trader | 1,373 | 5 | 5,000 |
| Publish adverse mark | 1,185 | 4 | 5,000 |
| Liquidate residual exposure | 7,790 | 6 | 5,000 |
| Withdraw released collateral | 13,511 | 11 | 10,000 |

The long opened ten lots at 10 tokens per lot against a 25-token deposit. Trading fees and positive funding took its cash to 23.9. At a mark of 8 its equity was 3.9 against required maintenance of 8. Two liquidations of five lots each at 7.9 left the long with 2.821 tokens and the short with 71.821. The accrued fees of 0.358 reconcile the original 75-token vault. The indexer restored the missed changes between finalized slots 23 and 58. The signed submission response for the opening trade was deliberately discarded, and its unique committed transaction was found by signature.

[Measured local validator results](evidence/local-validator.json) · [Program ABI](program/src/lib.rs) · [Account validation and transitions](program/src/processor.rs) · [RPC indexer](indexer/src/main.rs)
