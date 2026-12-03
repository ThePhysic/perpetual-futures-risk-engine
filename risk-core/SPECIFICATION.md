# Linear perpetual accounting and risk policy

The Rust library owns the simulation ledger. One serialized command stream controls markets, risk subaccounts and postings. The local Solana program compiles the same position and fixed-point operations with default features disabled. The simulator and the local program each own their accounts. The Rust API accepts trusted simulator commands. Operator permissions at the deployment boundary belong to the caller.

## Contract units and position valuation

One signed quantity is a number of contract lots. A contract multiplier is a positive integer number of underlying units per lot. Prices are positive quote atoms per underlying unit. A deployment chooses the quote and underlying atom precision before registering a market. Every squared product, conversion and signed operation must fit the implemented checked ranges. Impossible arithmetic rejects the entire command.

Let signed lots be q, multiplier c and mark M. Gross exposure is |q|cM. Signed open P&L is sign(q)(|q|cM − B), where B is the unsigned aggregate entry basis in quote atoms. The display entry price is the rational B/(|q|c). Same-direction fills add their entry value to B. Closing k lots allocates floor(kB/|q|) basis to those lots. The retained position carries the residual rounding dust. A full close consumes the residual exactly. A reversal closes the old lots and opens the excess at the fill price. With indivisible atoms, the rational average entry on a partial remainder can differ by the allocated dust. Fill fragmentation can also affect fee rounding. Replay preserves the actual fill boundaries.

For example, three long lots with basis 302, multiplier one and mark 106 carry 16 atoms of unrealized P&L. Selling one at 106 allocates 100 basis atoms, realizes six and leaves 202 basis atoms. The two remaining lots carry ten atoms of unrealized P&L.

## Cash, funding and journal

Asset zero is the settlement currency. Deposits and withdrawals have an external counterparty. Transfers link subaccounts with corresponding debit and credit entries. Settled P&L moves between the trader and a clearing account, so counterparties can realize gains and losses at different times. Funding uses its own clearing account. Both clearing accounts can carry signed balances. Fees have a dedicated recipient. Marks change valuation without a cash posting. The journal includes command payload, logical time, state revision and postings. Replaying from genesis recovers historical prices and configuration versions.

Positive funding means longs pay shorts. Each accepted interval advances the market index by trunc(index_price × multiplier × signed_rate_bps / 10000) atoms per lot. Truncation toward zero occurs at the market, ensuring equal and opposite cash flow on matched lots. A position owes −q × (current_index − last_index). Equity recognizes outstanding funding. Fills settle it before position changes. An explicit settlement moves the same amount to cash and advances the position index. The simulator accepts at most one rate per market time bucket, only in its current bucket while trading or reducing with a fresh price. Missing buckets have zero assessment. Supported clocks are nondecreasing logical times, with bucket = floor(now / interval). The price ingestion layer supplies this bounded rate from the documented market pricing model.

## Margin and collateral

A cross subaccount shares all of its eligible collateral across markets. An isolated subaccount accepts exposure in one configured market. Each has its own balances, reservations, revision and liquidation state. Allocating collateral between them is a ledger transfer subject to the sending account's withdrawal check. The margin mode is fixed at account creation. To change allocation or mode, a trader can close or transfer free collateral into a new subaccount.

Noncash collateral value is floor(balance_atoms × price / units_per_whole_asset). The haircut applies a second floor after multiplying by weight_bps / 10000. Settlement liabilities enter equity at face value. A portfolio adds current P&L and unpaid signed funding to collateral. Initial and maintenance margin are progressive on marked notional. Each band charges ceil(band_notional × rate_bps / 10000). Rates must be monotone across bands and initial rates strictly above maintenance rates. The most conservative band extends to the representation limit. Higher marginal rates impose size and liquidity add-ons.

Per market, the initial reservation uses the largest absolute quantity after buying all bids or selling all offers, including the current position. Each outstanding order also reserves adverse fill-to-mark slippage to its limit and rounded fees for minimum-lot partial fills. Collateral is available at exactly zero projected initial headroom. Liquidation requires strictly negative maintenance headroom. Positive unrealized P&L supports initial margin, but withdrawals remove all positive position P&L from spendable headroom and cap the debit at its settled asset balance. Valuation of noncash debits is checked on the post-withdrawal portfolio. Reduce-only fills must strictly shrink the existing side and cannot reverse. Outstanding reduce-only quantities cannot initially exceed reducible lots.

An ordinary reducing fill that leaves the account below initial margin must preserve or improve maintenance headroom after execution costs. Eligible liquidation fills may realize worse prices and resulting deficits.

For a new bid, the entry check computes the long position reachable by filling that account's bids. For a new offer it computes the short position reachable by filling its offers. The directional endpoint must respect the position limit whenever the order can open lots. The increase in that side of the position, added to current market open interest, must fit the market cap. For example, selling twelve against a ten-lot long can open two short lots. The order consumes two lots of potential open interest even though the final absolute position is smaller. Other accounts' queued orders can change actual open interest before execution. The paired fill rechecks the cap using the aggregate change from both counterparties.

## Valuation, configuration and lifecycle


Replay ingests positive index and candidate mark prices, source sequence and observed time. The upper service derives candidate prices from feed observations. The core invalidates a market if the mark is nonpositive or its deviation from the index exceeds a configured bound. A source outage can explicitly invalidate the mark. A new accepted sequence with a valid observation can restore it. Age must be within the inclusive max_age threshold. Exposure or collateral with stale data prevents price-sensitive operation, including liquidation. Deposits and cancellations remain available. An observed timestamp cannot move backward. Mark, reference index and execution price have distinct roles.

Each market begins Pending. Active permits normal trading. ReduceOnly and SettlementOnly permit reductions and cancellations. Paused suspends new orders, fills, funding and price-sensitive liquidation fills. SettlementOnly can transition to terminal Delisted once open interest and outstanding orders reach zero. Existing reservations are reevaluated against the new rates at execution. Unit scaling, tick, lot and funding interval stay fixed for each market. Changes to other risk parameters require consecutive versions. Market and position limits use lots, margin tiers use quote notional.

## Liquidation and insolvency

The coordinator cancels the distressed account's orders and starts liquidation after a fresh maintenance check. Every liquidation fill references real opposing simulated liquidity, independently rechecks eligibility, reduces the distressed side, charges the normal trading fee and posts any additional liquidation fee to insurance. The triggering mark is reproducible from the journal prefix. The fill records the execution price. Incomplete execution leaves the remaining position on the ledger. FinishLiquidation tests for recovery or a flat deficit. An insolvent flat portfolio sells residual noncash balances at the documented haircut value to a simulated external recovery buyer with corresponding asset and cash postings. Resolve uses available insurance cash, records any uncovered loss, and leaves the uncovered debit visible on the resolved account. The haircut recovery buyer is an explicit synthetic collateral execution assumption.

## Replay and failure boundaries

A repeated operation ID with an identical command has no extra financial effect. Reuse with a different payload fails. A batch commits ordered changes to all affected counterparties, reservations and financial postings together. Time plus state revision orders equal-time events. Snapshot restoration independently replays and checks the journal against the saved materialization. Reconciliation detects corrupt or inconsistent derived snapshots. This authenticated-input assumption requires the caller to control the authoritative source and persist financial requests. The platform gateway supplies durable storage, request sequencing and synchronization with C++ execution.

An event's admission-rule version is independent of the market's risk-parameter version. Financial journals written before versioning use V1. Fresh admissions use V2, which accounts for the opening leg of a reversal, requires each market's limits to accommodate one minimum lot, and checks the representable open interest after both sides of a fill. Historical replay retains the original policy decisions and error boundaries.

## Reproduction

Run the following from the repository root.

```sh
cargo test --manifest-path risk-core/Cargo.toml --locked --all-features
cargo test --manifest-path risk-core/Cargo.toml --locked --no-default-features
cargo clippy --manifest-path risk-core/Cargo.toml --locked --all-targets --all-features -- -D warnings
```

Shared vector files cover rounded fees, progressive tiers, long and short positions, reversal, funding and overflow. The test suite separately enumerates signed position symmetry and marked-value conservation through partial fills. The account scenarios exercise stateful atomic rollback, oracle invalidation, isolated collateral, duplicate funding, liquidation and replay.
