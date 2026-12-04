"use strict";

const repository = "https://github.com/ThePhysic/perpetual-futures-risk-engine";
const byId = (id) => document.getElementById(id);
const bySource = (id, path) => { byId(id).href = repository + "/blob/main/" + path; };

function el(tag, content, className) {
  const node = document.createElement(tag);
  if (content != null) node.textContent = content;
  if (className) node.className = className;
  return node;
}

function exact(value) {
  if (value == null) return "—";
  const [whole, fraction] = String(value).split(".");
  const grouped = whole.replace(/\B(?=(\d{3})+(?!\d))/g, ",");
  return fraction === undefined ? grouped : grouped + "." + fraction;
}

function decimal(value, places) {
  return value == null ? "—" : new Intl.NumberFormat("en-US", {
    minimumFractionDigits: places, maximumFractionDigits: places,
  }).format(value);
}

function label(value) {
  return String(value).replace(/_/g, " ").replace(/([a-z])([A-Z])/g, "$1 $2");
}

function title(value) {
  const words = label(value);
  return words.charAt(0).toUpperCase() + words.slice(1);
}

function stats(id, items) {
  const content = items.map(([name, value]) => {
    const block = el("div", null, "stat");
    const tone = String(value).startsWith("-") ? "stat-value negative" : "stat-value";
    block.append(el("span", name, "stat-label"), el("strong", value, tone));
    return block;
  });
  byId(id).replaceChildren(...content);
}

function options(select, items, initial) {
  select.replaceChildren(...items.map(([value, name]) => {
    const option = el("option", name);
    option.value = value;
    return option;
  }));
  if (initial != null) select.value = initial;
}

function table(name, columns, values, empty = "No records at this point.") {
  if (!values.length) return el("p", empty, "empty");
  const wrap = el("div", null, "table-wrap");
  const contents = el("table");
  const head = contents.createTHead().insertRow();
  columns.forEach((column) => {
    const header = el("th", column.label ?? column, column.number ? "numeric" : "");
    header.scope = "col";
    head.append(header);
  });
  const body = contents.createTBody();
  for (const row of values) {
    const tr = body.insertRow();
    row.forEach((value, index) => {
      const td = tr.insertCell();
      if (columns[index].number) td.classList.add("numeric");
      if (value instanceof Node) td.append(value);
      else td.textContent = value ?? "—";
    });
  }
  contents.createCaption().textContent = name;
  wrap.append(contents);
  if ("ResizeObserver" in window) {
    const resize = new ResizeObserver(() => {
      if (!wrap.isConnected) return;
      const scrollable = wrap.scrollWidth > wrap.clientWidth;
      if (scrollable) {
        wrap.tabIndex = 0;
        wrap.setAttribute("role", "region");
        wrap.setAttribute("aria-label", name + ", scroll horizontally");
      } else {
        wrap.removeAttribute("tabindex");
        wrap.removeAttribute("role");
        wrap.removeAttribute("aria-label");
      }
    });
    resize.observe(wrap);
    // Drop observers when a filter replaces a table.
    tableObservers.set(wrap, resize);
  } else {
    wrap.tabIndex = 0;
  }
  return wrap;
}

const tableObservers = new WeakMap();

function replaceTable(container, ...children) {
  for (const wrap of container.querySelectorAll(".table-wrap")) tableObservers.get(wrap)?.disconnect();
  container.replaceChildren(...children);
}

const numeric = (label) => ({label, number: true});

function plot(canvas, points, selected, stepped) {
  const bounds = canvas.getBoundingClientRect();
  if (!bounds.width || !bounds.height) return;
  const width = bounds.width;
  const height = bounds.height;
  const density = window.devicePixelRatio || 1;
  canvas.width = Math.round(width * density);
  canvas.height = Math.round(height * density);
  const ctx = canvas.getContext("2d");
  if (!ctx) return;
  ctx.scale(density, density);

  const values = points.flatMap((point) => point.values).filter((value) => value != null).map(Number);
  const minimum = Math.min(0, ...values);
  const maximum = Math.max(0, ...values);
  const interval = (maximum - minimum) / 4 || 1;
  const magnitude = 10 ** Math.floor(Math.log10(interval));
  const relative = interval / magnitude;
  const tick = (relative > 5 ? 10 : relative > 2 ? 5 : relative > 1 ? 2 : 1) * magnitude;
  const bottom = Math.floor(minimum / tick) * tick;
  const top = Math.ceil(maximum / tick) * tick || tick;
  ctx.font = "12px system-ui";
  ctx.textBaseline = "middle";
  ctx.textAlign = "right";
  const leftMargin = Math.min(82, Math.max(46, ctx.measureText(exact(bottom)).width + 12, ctx.measureText(exact(top)).width + 12));
  const plotWidth = Math.max(1, width - leftMargin - 13);
  const plotHeight = height - 36;
  const x = (index) => leftMargin + plotWidth * index / Math.max(1, points.length - 1);
  const y = (value) => 9 + (top - value) / (top - bottom) * plotHeight;
  for (let t = bottom; t <= top; t += tick) {
    const row = y(t);
    ctx.strokeStyle = t === 0 ? "#91a5ba" : "#e0e8ef";
    ctx.lineWidth = 1;
    ctx.beginPath();
    ctx.moveTo(leftMargin, row);
    ctx.lineTo(x(points.length - 1), row);
    ctx.stroke();
    ctx.fillStyle = "#4b6078";
    ctx.fillText(exact(t), leftMargin - 7, row);
  }
  if (selected != null) {
    ctx.fillStyle = "#e2f2ee";
    ctx.fillRect(x(selected) - 3, 7, 6, plotHeight + 3);
  }
  const colors = ["#00796f", "#a24728"];
  colors.forEach((color, series) => {
    ctx.lineWidth = 2;
    ctx.strokeStyle = color;
    ctx.setLineDash(series === 1 ? [6, 4] : []);
    ctx.beginPath();
    let lastY = null;
    points.forEach((point, index) => {
      const value = point.values[series];
      if (value == null) { lastY = null; return; }
      const pointY = y(Number(value));
      if (lastY == null) ctx.moveTo(x(index), pointY);
      else {
        if (stepped) ctx.lineTo(x(index), lastY);
        ctx.lineTo(x(index), pointY);
      }
      lastY = pointY;
    });
    ctx.stroke();
    ctx.setLineDash([]);
    points.forEach((point, index) => {
      if (point.values[series] == null || (stepped && selected !== index)) return;
      ctx.beginPath();
      ctx.arc(x(index), y(Number(point.values[series])), 4, 0, 2 * Math.PI);
      ctx.fillStyle = color;
      ctx.fill();
    });
  });
  ctx.fillStyle = "#4b6078";
  points.forEach((point, index) => {
    if (stepped && index !== 0 && index !== points.length - 1) return;
    ctx.textAlign = index === 0 ? "left" : index === points.length - 1 ? "right" : "center";
    ctx.fillText(point.label, x(index), height - 10);
  });
}

function watchChart(id, getData) {
  const canvas = byId(id);
  const paint = () => {
    const [points, selected, stepped] = getData();
    plot(canvas, points, selected, stepped);
  };
  if ("ResizeObserver" in window) new ResizeObserver(paint).observe(canvas);
  else window.addEventListener("resize", paint);
  return paint;
}

const health = (snapshot, id) => snapshot.health[id]?.Ok;
const actionOf = (request) => Object.entries(request.action.State ?? request.action)[0];
const group = (name, node) => {
  const result = el("div", null, "subtable");
  result.append(el("h3", name), node);
  return result;
};

function accountName(value) {
  return typeof value === "string" ? title(value) : "Trader " + value.Trader;
}

function fillTimeline(scenarios) {
  const scenarioControl = byId("scenario");
  const accountControl = byId("trader");
  const requestControl = byId("request");
  const slider = byId("step");
  const previous = byId("previous");
  const next = byId("next");
  let scenario = scenarios[0];
  let account = "1";
  let position = scenario.steps.findIndex((step) => actionOf(step.request)[0] === "Liquidate" && step.receipt.fills.length > 0);
  position = Math.max(position, 0);
  const chartPoints = () => scenario.steps.map(({request, snapshot}) => {
    const risk = health(snapshot, account);
    return {label: "Request " + request.id, values: [risk?.risk_equity, risk?.maintenance]};
  });
  const paint = watchChart("timeline-chart", () => [chartPoints(), position, true]);

  function renderStep() {
    const {request, receipt, snapshot, events, postings} = scenario.steps[position];
    const [action, fields] = actionOf(request);
    const trader = snapshot.accounts[account];
    const risk = health(snapshot, account);
    const marketSuffix = fields?.market == null ? "" : " · Market " + fields.market;
    const traderSuffix = fields?.account == null ? "" : " · Trader " + fields.account;
    requestControl.value = position;
    slider.value = position;
    slider.setAttribute("aria-valuetext", "Request " + request.id + ", " + title(action));
    byId("position").textContent = (position + 1) + " of " + scenario.steps.length;
    previous.disabled = position === 0;
    next.disabled = position === scenario.steps.length - 1;
    byId("request-caption").textContent = "Request " + request.id + " · " + title(action) + marketSuffix + traderSuffix +
      " · " + (receipt.accepted ? "Accepted" : "Rejected (" + receipt.reason + ")") +
      " · Financial revision " + receipt.after + " · Logical tick " + request.at;
    const fault = snapshot.health[account]?.Err;
    stats("account-metrics", [
      ["Marked equity", exact(risk?.marked_equity)], ["Risk-adjusted equity", exact(risk?.risk_equity)],
      ["Initial requirement", exact(risk?.initial)], ["Maintenance requirement", exact(risk?.maintenance)],
      ["Maintenance headroom", exact(risk?.maintenance_headroom)], ["Account state", trader ? title(trader.status) : "Unopened"],
    ]);

    const contributions = risk?.contributions.map((c) => [
      "Market " + c.market, exact(c.mark), exact(c.notional), exact(c.initial), exact(c.maintenance),
      exact(c.reserved), exact(c.upnl), exact(c.funding), exact(c.version),
    ]) ?? [];
    replaceTable(byId("risk-detail"), table("Risk contribution by market",
      ["Market", numeric("Mark"), numeric("Notional"), numeric("Initial"), numeric("Maintenance"),
        numeric("Reserved"), numeric("Unrealized P&L"), numeric("Funding"), numeric("Policy version")],
      contributions, fault ? "Risk unavailable (" + title(fault) + ")." : "No market exposure at this request."));

    const mode = trader?.mode;
    const allocation = mode?.Isolated ? "Isolated · Market " + mode.Isolated.market : (mode ?? "Unopened");
    const allocationRows = [["Collateral allocation", allocation],
      ...Object.entries(trader?.balances ?? {}).map(([asset, amount]) => [
        asset === "0" ? "Settlement cash (asset 0)" : "Collateral asset " + asset + " (asset atoms)",
        exact(amount),
      ]),
      ["Risk-adjusted collateral", exact(risk?.adjusted_collateral)],
      ["Withdrawable settlement cash", exact(risk?.withdrawable_cash)],
      ["Venue trading fee balance", exact(snapshot.fees)],
      ["Venue insurance balance", exact(snapshot.insurance)],
      ["Venue uncovered loss", exact(snapshot.uncovered)],
    ];
    replaceTable(byId("collateral-detail"), table("Collateral and settlement balances", ["Balance or allocation", numeric("Amount")], allocationRows));

    replaceTable(byId("fills"), table("Recorded executions on this request",
      ["Market", numeric("Buyer"), numeric("Seller"), numeric("Lots"), numeric("Execution price"), numeric("Valuation mark")],
      events.flatMap((event) => {
        const fill = event.command.Fill;
        if (!fill) return [];
        return [["Market " + fill.market, exact(fill.buyer), exact(fill.seller),
          exact(fill.qty), exact(fill.price), exact(snapshot.markets[fill.market]?.price?.mark)]];
      }), "No fill committed on this request."));

    replaceTable(byId("postings"), table("Ledger postings on this request",
      [numeric("Revision"), "Operation", "Debit", "Credit", "Asset", numeric("Amount")],
      postings.map((p) => [exact(p.revision), title(p.operation), accountName(p.debit), accountName(p.credit),
        p.asset === 0 ? "Settlement cash" : "Asset " + p.asset, exact(p.amount)]),
      "No ledger movements posted on this request."));
    paint();
  }

  function renderScenario() {
    slider.max = scenario.steps.length - 1;
    position = Math.min(position, scenario.steps.length - 1);
    options(accountControl, Object.keys(scenario.steps.at(-1).snapshot.accounts).map((id) => [id, "Trader " + id]), account);
    options(requestControl, scenario.steps.map(({request, receipt}, index) => {
      const [action, fields] = actionOf(request);
      const detail = fields?.market == null ? "" : " · M" + fields.market;
      return [index, request.id + " · " + title(action) + detail + (receipt.accepted ? "" : " · rejected")];
    }), position);
    const s = scenario.summary;
    stats("scenario-stats", [
      ["Trader 1 entry exposure", exact(s.entry_lots) + " lots"], ["Trader 1 initial requirement", exact(s.entry_margin)],
      ["Liquidation slippage vs mark", exact(s.slippage_cost)], ["Ending insurance", exact(s.fund_remaining)],
      ["Uncovered loss", exact(s.uncovered)],
    ]);
    replaceTable(byId("timeline-values"), table("Journal chart values", ["Request", numeric("Risk-adjusted equity"), numeric("Maintenance")],
      chartPoints().map((point) => [point.label, ...point.values.map(exact)])));
    renderStep();
  }

  function jump(index) { position = index; renderStep(); }
  options(scenarioControl, scenarios.map(({policy}) => [policy, title(policy)]), scenario.policy);
  scenarioControl.addEventListener("change", () => { scenario = scenarios.find(({policy}) => policy === scenarioControl.value); renderScenario(); });
  accountControl.addEventListener("change", () => { account = accountControl.value; renderScenario(); });
  requestControl.addEventListener("change", () => jump(Number(requestControl.value)));
  slider.addEventListener("input", () => jump(Number(slider.value)));
  previous.addEventListener("click", () => jump(position - 1));
  next.addEventListener("click", () => jump(position + 1));
  renderScenario();
}
function marginComparison(modes) {
  replaceTable(byId("margin-results"), table("Margin mode decisions and ending losses",
    ["Mode", numeric("Combined entry initial"), "Withdraw from M2", "M1 liquidation", "Actual exit",
      numeric("Insurance left"), numeric("Uncovered loss")],
    modes.map((m) => [
      title(m.mode),
      exact(Object.values(m.entry.accounts).reduce((sum, a) => sum + BigInt(a.initial), 0n)),
      m.withdraw_preview.accepted ? "Allowed" : "Denied (" + m.withdraw_preview.reason + ")",
      m.liquidation_receipt.accepted ? "Eligible" : m.liquidation_receipt.reason,
      m.exit_fills.map((f) => exact(f.quantity) + " lots at " + exact(f.price)).join(", ") || "No fill",
      exact(m.final.insurance), exact(m.final.uncovered),
    ])));
  const stage = byId("margin-stage");
  function update() {
    const rows = modes.flatMap((m) => Object.entries(m[stage.value].accounts).map(([account, a]) => [
      title(m.mode) + " · Trader " + account, exact(a.lots["1"] ?? 0) + " / " + exact(a.lots["2"] ?? 0),
      exact(a.marked_equity), exact(a.initial), exact(a.maintenance), exact(a.maintenance_headroom),
      exact(a.withdrawable_cash), title(a.status),
    ]));
    replaceTable(byId("margin-detail"), table("Margin mode stage results in quote atoms",
      ["Trader", numeric("M1 / M2 lots"), numeric("Marked equity"), numeric("Initial"), numeric("Maintenance"),
        numeric("MM headroom"), numeric("Withdrawable"), "Status"], rows));
  }
  stage.addEventListener("change", update);
  update();
}

function showPolicy(empirical) {
  const market = byId("asset");
  options(market, Object.keys(empirical.heldout).map((asset) => [asset, asset]), "BTC");
  byId("policy-period").textContent = "Policies effective " + empirical.cutoff.slice(0, 10) +
    " UTC · Held-out evaluation through " + empirical.test_end + " · Dataset " + empirical.dataset_version;
  function update() {
    const asset = market.value;
    const [flat, calibrated] = ["flat", "calibrated"].map((policy) => empirical.heldout[asset][policy]);
    const policyRows = [
      ["Modeled episodes", "episodes", exact],
      ["Collateral per $100 gross", "collateral_per_100_gross", (v) => "$" + decimal(v, 2)],
      ["Maintenance breaches", "breaches", exact],
      ["Insolvencies", "insolvencies", exact],
      ["Execution cost", "execution_cost_usd", (v) => "$" + decimal(v, 2)],
      ["Insurance paid", "insurance_usd", (v) => "$" + decimal(v, 2)],
      ["Uncovered loss", "uncovered_usd", (v) => "$" + decimal(v, 2)],
    ].map(([name, key, format]) => [name, format(flat[key]), format(calibrated[key])]);
    const frozen = empirical.markets[asset];
    const tiers = frozen.policy.tiers.map((tier, index) => [
      "Band " + (index + 1), exact(tier.initial_bps), exact(tier.maintenance_bps),
    ]);
    replaceTable(byId("policy-detail"),
      group("Held-out policy comparison", table(asset + " held-out outcomes", ["Metric", numeric("Flat"), numeric("Calibrated")], policyRows)),
      group("Frozen calibrated policy", table(asset + " candidate tiers",
        ["Exposure band", numeric("Initial (bp)"), numeric("Maintenance (bp)")], tiers)),
      el("p", "Pending simulated listing · Position limit " + exact(frozen.policy.max_position) +
        " lots · " + exact(frozen.units_per_lot) + " " + asset + " per lot", "muted"));
  }
  market.addEventListener("change", update);
  update();
}

function withCode(prose) {
  const p = el("p", null, "prose");
  for (const [index, segment] of prose.split(String.fromCharCode(96)).entries()) {
    p.append(index % 2 ? el("code", segment) : document.createTextNode(segment));
  }
  return p;
}

function showHistory(historical) {
  const h = historical.totals;
  stats("historical-stats", [["Trading fees", "$" + exact(h.trading_fees)],
    ["Liquidation fees", "$" + exact(h.liquidation_fees)], ["Insurance paid", "$" + exact(h.insurance)],
    ["Uncovered loss", "$" + exact(h.uncovered)]]);
  const observations = historical.observations;
  const details = el("details");
  details.append(el("summary", "Replay assumptions and reconciliation"), ...historical.narrative.map(withCode));
  byId("historical-detail").append(
    table("Historical reference observations and modeled account states",
      ["Price date", "Assumed receipt (UTC)", numeric("Mark (USD/BTC)"), numeric("Equity (USD)"),
        numeric("Initial (USD)"), numeric("Maintenance (USD)"), numeric("MM headroom (USD)")],
      observations.map((o) => [o.date, o.received, exact(o.mark), exact(o.equity), exact(o.initial), exact(o.maintenance), exact(o.headroom)])),
    details);
  const paint = watchChart("history-chart", () => [observations.map((o) => ({
    label: o.date, values: [o.equity, o.maintenance],
  })), null, false]);
  paint();
}

function showBenchmarks(measurements) {
  const selector = byId("benchmark");
  options(selector, measurements.map((m, index) => [index, m.label + " · " + m.revision.slice(0, 7)]), measurements.length - 1);
  function update() {
    const m = measurements[Number(selector.value)];
    const record = el("a", "Recorded measurement JSON");
    record.href = repository + "/blob/main/" + m.source;
    const commit = el("a", m.revision.slice(0, 7));
    commit.href = repository + "/commit/" + m.revision;
    const context = m.repetitions ? " · Median of " + exact(m.repetitions) + " repetitions per binary · " :
      " · " + exact(m.warmup_iterations) + " warm-up iterations · ";
    byId("bench-context").replaceChildren("Measured revision ", commit, context, record);
    const nsToUs = (value) => decimal(value / 1000, 3);
    const timed = (s) => [nsToUs(s.p50_ns), nsToUs(s.p95_ns), decimal(s.operations_per_second, 0)];
    const paths = Object.entries({
      resting_cpp_ffi: "Resting order · C++ and FFI",
      resting_with_pretrade: "Resting order · Rust pre-trade and reservation",
      crossing_cpp_ffi: "Crossing order · C++ and FFI",
      crossing_with_settlement: "Crossing order · pre-trade and paired settlement",
    });
    const matching = paths.map(([key, name]) => [name, ...timed(m.matching_workload[key])]);
    const phases = Object.entries({
      financial_price_commit: "Single-market price commit",
      single_account_margin: "One account margin and breakdown",
      full_portfolio_epoch: "Full portfolio recomputation",
      indexed_portfolio_epoch: "Indexed portfolio recomputation",
    });
    const portfolio = m.portfolio_workloads.flatMap((w) => phases.map(([key, name]) =>
      [exact(w.accounts), name, ...timed(w[key])]));
    const evaluations = m.portfolio_workloads.map((w) => [
      exact(w.accounts), exact(w.updates), exact(w.full_evaluations), exact(w.indexed_evaluations), exact(w.exact_comparisons),
    ]);
    const timings = [numeric("p50 (µs)"), numeric("p95 (µs)"), numeric("Timed ops/s")];
    replaceTable(byId("benchmark-detail"),
      group("Matching and settlement", table("Native matching paths", ["Timed path", ...timings], matching)),
      group("Portfolio workloads", table("Native portfolio timing", [numeric("Accounts"), "Timed path", ...timings], portfolio)),
      group("Risk evaluations and exact comparisons", table("Risk workload comparisons",
        [numeric("Accounts"), numeric("Measured updates"), numeric("Full evaluations"), numeric("Indexed evaluations"),
          numeric("Exact comparisons incl. warm-up")], evaluations)));
  }
  selector.addEventListener("change", update);
  update();
}

function showSolana(solana) {
  const rejected = solana.transactions.filter((t) => t.error != null).length;
  stats("solana-stats", [["Signed transactions", exact(solana.transactions.length)],
    ["Expected rejections", exact(rejected)], ["Shared financial vectors", exact(solana.shared_vectors.length)],
    ["Market account", exact(solana.market_account_bytes) + " bytes"]]);
  const filter = byId("transaction-filter");
  function update() {
    const rows = solana.transactions.filter((tx) => filter.value === "all" ||
      (tx.error == null ? filter.value === "accepted" : filter.value === "rejected")).map((tx) => {
      const signature = el("details");
      signature.append(el("summary", tx.signature.slice(0, 10) + "…"), el("code", tx.signature, "hash-value"));
      if (tx.error != null) signature.append(el("p", JSON.stringify(tx.error), "muted"));
      if (tx.resolved_after_timeout) signature.append(el("p", "Recovered by original signature after a simulated timeout.", "muted"));
      return [title(tx.operation), tx.error == null ? "Committed" : "Expected rejection", exact(tx.slot),
        exact(tx.compute_units), exact(tx.message_accounts), exact(tx.transaction_fee_lamports), signature];
    });
    replaceTable(byId("transactions"), table("Recorded local validator transactions",
      ["Operation", "Outcome", numeric("Finalized slot"), numeric("Compute units"), numeric("Message accounts"),
        numeric("Fee (lamports)"), "Signature and receipt notes"], rows));
  }
  filter.addEventListener("change", update);
  update();
  const recovery = byId("reconciliation");
  const details = el("details");
  details.append(el("summary", "Validator and program identity"),
    el("p", solana.validator, "prose"),
    withCode("SBF SHA-256 " + String.fromCharCode(96) + solana.sbf_sha256 + String.fromCharCode(96)));
  const source = el("a", "Recorded validator JSON");
  source.href = repository + "/blob/main/" + solana.source;
  recovery.append(el("h3", "Recovery after an indexing interruption"),
    el("p", "The off-chain indexer reconciled from finalized slot " + exact(solana.recovery.from_slot) +
      " to slot " + exact(solana.recovery.to_slot) + " against the local validator’s authoritative accounts.", "prose"),
    source, details);
}

async function start() {
  const response = await fetch("evidence.json");
  if (!response.ok) throw new Error("Evidence request failed (" + response.status + ")");
  const data = await response.json();
  if (data.schema !== 1) throw new Error("Unsupported evidence schema");
  bySource("timeline-source", data.sources.flagship);
  bySource("margin-source", data.sources.marginModes);
  bySource("policy-source", data.empirical.source);
  bySource("historical-source", data.historical.source);
  bySource("performance-source", data.native.source);
  bySource("solana-source", data.solana.methodology);

  byId("explorer").hidden = false;
  fillTimeline(data.flagship);
  marginComparison(data.marginModes);
  showPolicy(data.empirical);
  showHistory(data.historical);
  showBenchmarks(data.native.measurements);
  showSolana(data.solana);
  byId("load-status").hidden = true;

  // The sections were hidden while evidence loaded. Restore direct links after layout.
  const target = location.hash.slice(1);
  if (target) byId(target)?.scrollIntoView();
}

start().catch((error) => {
  console.error(error);
  byId("explorer").hidden = true;
  const report = el("a", "flagship operator report");
  report.href = repository + "/blob/main/platform/reports/margin-modes-operator.md";
  byId("load-status").replaceChildren("The evidence could not be loaded. See the ", report, " for the recorded liquidation and replay commands.");
});
