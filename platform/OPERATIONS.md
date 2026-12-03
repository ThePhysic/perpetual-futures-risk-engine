# Simulator authority, pricing and recovery

The operator runs a trusted local scenario. One C++ book per market owns FIFO queues, cancellations, self-trade prevention and execution prices. The Rust engine owns all derivative balances, reservations, positions and risk decisions. The original spot executable has its own account rules. Local Solana accounts are a separate authority exercised with shared arithmetic and reference scenarios.

```mermaid
sequenceDiagram
    participant W as Scenario writer
    participant J as SQLite journal
    participant B as C++ book
    participant R as Rust risk engine
    W->>J: Acquire write transaction and catch up
    W->>B: Sequence a limit order
    B->>B: Plan FIFO fills and allocate book nodes
    B->>R: Submit reservation and proposed paired fills
    R->>R: Validate projected portfolios and stage postings
    R-->>B: Reject or publish entire financial batch
    B-->>W: Commit staged book changes on acceptance
    W->>J: Commit request, receipt and postings together
    J-->>W: Acknowledge durable outcome
```

An invalid maker, taker or downstream fill rejects the entire order and preserves resting orders. Native sequence and command identity can advance on business rejection. A liquidation request takes liquidity from at most one FIFO maker at its actual price and expires its unfilled remainder. The operator can then re-evaluate eligibility before attempting the next quantity. This bounds each decision and retains outstanding exposure when the book empties. A distressed account must cancel resting orders before starting liquidation. Each liquidation attempt and the eventual insurance transfer have their own ledger history.

## Commands

Build with `cargo build --release --locked --manifest-path platform/Cargo.toml`. The examples below use `perp-platform` for the resulting executable. Simulation time is a caller-supplied nondecreasing integer. All quantities are signed lots or integer atoms under the market specification.

| Invocation | Result |
|---|---|
| `perp-platform run venue.sqlite [requests.ndjson]` | Create or resume a journal. With no input file, consume NDJSON from standard input. Emit one receipt per admitted request. |
| `perp-platform preview venue.sqlite candidate.json` | Evaluate one new request against a recovered read projection. Return the book result, before/after health, market context and reference sequence. A limit request includes the projected reservation and initial headroom even when the order is rejected. |
| `perp-platform inspect venue.sqlite` | Show current collateral, positions, orders, status, headroom, withdrawal capacity, exposures, market parameters, marks, funding and fund balances. A price failure appears as a typed error. |
| `perp-platform ledger venue.sqlite` | Emit sequenced financial events and both sides of cash postings. Configuration and price events establish the inputs effective at each revision. |
| `perp-platform snapshot venue.sqlite checkpoint.sqlite` | Capture a consistent journal prefix. Reopen the copy with `run` to apply a different tail. |
| `perp-platform verify venue.sqlite` | Replay committed decisions, fills and postings and compare indexed account health with full recomputation. |

Each input contains a stable external `id`, logical time `at`, and an `action`. Each receipt identifies its initial and final financial revisions. Repeating the same request returns its original receipt. A different payload under the same ID is a conflict. The order ID identifies a resting order throughout its lifetime. In a limit order, positive quantity buys and negative quantity sells.

The Rust `Venue::execute` interface retains request identities and receipts for the lifetime of the in-memory venue. `Store::submit` provides the same retry guarantee across process restarts using SQLite. Simulation sessions inherit the original book's finite identity limits of one million commands and one million distinct order IDs per market. Close out a finite experiment before exhausting command capacity.

```json
{"id":41,"at":12,"action":{"Limit":{"market":1,"account":3,"order":202,"qty":-1,"limit":805,"reduce_only":true}}}
```

The [flagship scenario](examples/stress.py) generates account setup and complete trading histories in this format. The [research listing export](../research/results/configure.ndjson) registers three markets in pending state. Activation requires a separate lifecycle decision. Each policy sets its contract multiplier, tick, lot, exposure limits, oracle tolerances, funding interval, fees and progressive margin tiers.

## Market observations

`Observe` takes two designated reference feeds and a perpetual midpoint. Each quote names its market, source time, price and confidence in basis points. Both references must satisfy the configured freshness and disagreement thresholds. Each quote must have positive price and confidence width of at most 50 bp. The index is their integer mean. The mark is the midpoint subject to the market's mark/index deviation limit. The oldest contributing timestamp governs expiry. Feed sequence increases within a market. Missing or unacceptable inputs invalidate the valuation. Fresh validated observations resume it. Configuration, ingestion and administrative actions use the local operator's authority.

`AccrueFunding` calculates a signed interval rate by truncating the mark/index premium to basis points and applying the market funding cap. The financial core uses the index as the funding reference. The trusted replay interface also accepts explicit historical marks and funding rates. A mark change updates valuation and has zero cash postings. See the [financial specification](../risk-core/SPECIFICATION.md) for settlement, rounding and margin boundaries.

## Recovery and diagnostics

SQLite serializes concurrent writers using an immediate write transaction. A writer replays any earlier committed requests before validating the next. Its transaction persists the canonical request, accepted or rejected outcome and all associated financial events. A crash before commit discards process-local changes. A lost acknowledgment after commit is recovered by request ID. A restart rebuilds the C++ book and Rust accounts in journal order and checks stored receipts and ledger postings for divergence. A snapshot is a portable SQLite copy of that history. Storage grows with history and restart work grows with the retained prefix.

Schema version 2 records the financial rules in force for each request. Reading a version 1 journal replays its original rules. The first writer verifies the old history, labels its rows as version 1, and admits subsequent requests under version 2. The migration and the original request, receipt, and posting bytes can be verified independently. For a portable checkpoint, `snapshot` stages and syncs the database in the destination directory, then publishes it only if the requested path is still free.

The risk monitor indexes accounts by open positions, live reservations, nonzero collateral and the next oracle expiry. A mark, policy or funding change schedules the exposed accounts. A clock advance can invalidate a cached price even if no new observation arrives. The writer processes requests serially with backpressure from the input stream. The local chain indexer independently uses finalized RPC account snapshots, polling and durable checkpoints.

The journal and scenario file are trusted operator data. Operation authorization in the simulator is supplied by the local process and filesystem boundary. The local Solana program enforces signer and account relationships inside the transaction. Both environments use simulated assets. Native timings exclude durable I/O unless the experiment explicitly measures the journal.
