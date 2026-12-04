#!/usr/bin/env python3
"""Render the README's native timing figure from the retained measurements."""

import argparse
import json
from pathlib import Path

import matplotlib

matplotlib.use("Agg")
import matplotlib.pyplot as plt
from matplotlib.lines import Line2D
from matplotlib.patches import Patch


ROOT = Path(__file__).resolve().parents[1]
REPORTS = ROOT / "platform" / "reports"
INK = "#172438"
MUTED = "#405671"
BLUE = "#2c6ac2"
TEAL = "#087e77"
GRID = "#dce5ef"


def read_report(name):
    return json.loads((REPORTS / name).read_text(encoding="utf-8"))


def for_population(report, accounts):
    return next(row for row in report["portfolio_workloads"] if row["accounts"] == accounts)


def draw_timings(ax, rows):
    for row, (label, timing, color) in enumerate(rows):
        p50 = timing["p50_ns"] / 1000
        p95 = timing["p95_ns"] / 1000
        ax.barh(row, p50, height=0.43, color=color, zorder=3)
        ax.plot([p50, p95], [row, row], color=color, linewidth=2, zorder=3)
        ax.plot(p95, row, "|", color=color, markersize=12, markeredgewidth=2, zorder=3)
        ax.annotate(
            f"{p50:.3f} / {p95:.3f}",
            (p95, row),
            xytext=(7, 0),
            textcoords="offset points",
            va="center",
            fontsize=10,
            color=INK,
        )

    ax.set_yticks(range(len(rows)), labels=[label for label, _, _ in rows], color=INK)
    ax.set_ylim(len(rows) - 0.5, -0.5)
    ax.set_xlim(0, max(timing["p95_ns"] / 1000 for _, timing, _ in rows) * 1.35)
    ax.tick_params(axis="both", length=0, labelsize=10, pad=8, labelcolor=MUTED)
    ax.xaxis.grid(True, color=GRID, linewidth=0.8)
    ax.xaxis.set_major_locator(plt.MaxNLocator(6))
    ax.set_xlabel("Elapsed time (µs)", color=MUTED, fontsize=10, loc="right", labelpad=6)
    for edge in ax.spines.values():
        edge.set_visible(False)


def render(output):
    refresh = read_report("risk-benchmark-release.json")
    matching = refresh["median"]["candidate"]["matching_workload"]
    archived_baseline = for_population(read_report("risk-benchmark-baseline.json"), 256)
    archived_optimized = for_population(read_report("risk-benchmark.json"), 256)
    revision = refresh["binaries"]["candidate"]["revision"][:7]
    repetitions = refresh["measured_repetitions_per_binary"]
    order_pairs = matching["order_pairs"]
    accounts = archived_optimized["accounts"]
    updates = archived_optimized["updates"]

    fig = plt.figure(figsize=(11.8, 7.0), facecolor="white")
    fig.text(0.055, 0.932, "Where the engine spends time", fontsize=25, weight="bold", color=INK)
    fig.legend(
        handles=[
            Patch(facecolor=BLUE, label="p50"),
            Line2D([], [], marker="|", markersize=12, color=BLUE, label="p95", linestyle="none"),
        ],
        loc="upper right",
        bbox_to_anchor=(0.956, 0.941),
        frameon=False,
        ncol=2,
        labelcolor=MUTED,
    )
    fig.text(0.055, 0.850, "Native order path", fontsize=16, weight="bold", color=INK)
    fig.text(
        0.055, 0.811,
        f"{revision} · {repetitions} paired runs · {order_pairs:,} measured order pairs per run · in process",
        fontsize=11, color=MUTED,
    )
    matching_ax = fig.add_axes((0.34, 0.515, 0.61, 0.261))
    draw_timings(
        matching_ax,
        [
            ("Resting · C++ + Rust FFI", matching["resting_cpp_ffi"], BLUE),
            ("Resting · with margin reservation", matching["resting_with_pretrade"], TEAL),
            ("Crossing · C++ + Rust FFI", matching["crossing_cpp_ffi"], BLUE),
            ("Crossing · with paired settlement", matching["crossing_with_settlement"], TEAL),
        ],
    )

    fig.text(0.055, 0.375, "Single-market price commit", fontsize=16, weight="bold", color=INK)
    fig.text(
        0.055, 0.336,
        f"Archived optimization · {accounts} accounts · {updates} measured price updates per revision",
        fontsize=11, color=MUTED,
    )
    pricing_ax = fig.add_axes((0.34, 0.166, 0.61, 0.135))
    draw_timings(
        pricing_ax,
        [
            ("Full-state staging · bd3f747", archived_baseline["financial_price_commit"], BLUE),
            ("Targeted commit · 10683cc", archived_optimized["financial_price_commit"], TEAL),
        ],
    )
    fig.text(
        0.055, 0.040,
        "Native order timings exclude durable SQLite admission and networking. Price commit excludes portfolio repricing.",
        color=MUTED, fontsize=10.5,
    )
    output.parent.mkdir(parents=True, exist_ok=True)
    fig.savefig(output, dpi=160, metadata={"Title": "Perpetual Futures Risk Engine native timings"})
    plt.close(fig)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--output", type=Path, default=ROOT / "docs" / "media" / "native-benchmark.png")
    render(parser.parse_args().output)


if __name__ == "__main__":
    main()
