#!/usr/bin/env python3
"""Record interleaved paired runs of two separately built risk_bench binaries."""

import argparse
import hashlib
import json
import os
import platform
import statistics
import subprocess
from datetime import datetime, timezone
from pathlib import Path


def command_output(*command):
    return subprocess.check_output(command, text=True).strip()


def fingerprint(binary, revision):
    with binary.open("rb") as source:
        return {"revision": revision, "sha256": hashlib.file_digest(source, "sha256").hexdigest()}


def compare(baseline, candidate, repetitions):
    for binary in (baseline, candidate):
        subprocess.run([binary], stdout=subprocess.DEVNULL, check=True)

    pairs = []
    for index in range(repetitions):
        order = ["baseline", "candidate"]
        if index % 2:
            order.reverse()
        binaries = {"baseline": baseline, "candidate": candidate}
        samples = {label: json.loads(command_output(binaries[label])) for label in order}
        pairs.append({"execution_order": order, **samples})

    # These keys describe the workloads, not timings. Reject a comparison across
    # changed populations or workloads even if they share the same benchmark name.
    def workload(run):
        def metadata(entry):
            return {
                key: value["samples"] if isinstance(value, dict) else value
                for key, value in entry.items()
            }

        return (
            run["schema"],
            run["clock"],
            run["warmup_iterations"],
            metadata(run["matching_workload"]),
            [metadata(entry) for entry in run["portfolio_workloads"]],
        )

    expected = workload(pairs[0]["baseline"])
    if any(workload(pair[label]) != expected for pair in pairs for label in ("baseline", "candidate")):
        raise ValueError("workloads differ between benchmark runs")

    def summarize(entries):
        result = {}
        for key, value in entries[0].items():
            if isinstance(value, dict):
                result[key] = {
                    field: statistics.median(entry[key][field] for entry in entries)
                    for field in ("samples", "p50_ns", "p95_ns", "p99_ns", "operations_per_second")
                }
            else:
                result[key] = value
        return result

    summaries = {}
    for label in ("baseline", "candidate"):
        runs = [pair[label] for pair in pairs]
        summaries[label] = {
            "matching_workload": summarize([run["matching_workload"] for run in runs]),
            "portfolio_workloads": [
                summarize(list(entries)) for entries in zip(*(run["portfolio_workloads"] for run in runs))
            ],
        }
    return pairs, summaries


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--baseline", required=True, type=Path)
    parser.add_argument("--candidate", required=True, type=Path)
    parser.add_argument("--baseline-revision", required=True)
    parser.add_argument("--candidate-revision", required=True)
    parser.add_argument("--repetitions", type=int, default=9)
    parser.add_argument("--output", required=True, type=Path)
    args = parser.parse_args()
    if args.repetitions < 3 or args.repetitions % 2 == 0:
        parser.error("use an odd number of repetitions, at least 3")

    cxx = os.environ.get("CXX", "c++")
    environment = {
        "platform": platform.platform(),
        "python_version": platform.python_version(),
        "cpu_model": next(
            row.partition(":")[2].strip()
            for row in Path("/proc/cpuinfo").read_text(encoding="utf-8").splitlines()
            if row.startswith("model name")
        ),
        "available_logical_cpus": os.cpu_count(),
        "cpu_affinity": sorted(os.sched_getaffinity(0)),
        "rustc": command_output("rustc", "-Vv").splitlines(),
        "cxx": command_output(cxx, "--version").splitlines()[0],
        "build_profile": "cargo release",
        "cargo_locked": True,
    }
    baseline = args.baseline.resolve(strict=True)
    candidate = args.candidate.resolve(strict=True)
    started_utc = datetime.now(timezone.utc).isoformat(timespec="seconds")
    pairs, summaries = compare(baseline, candidate, args.repetitions)
    report = {
        "schema": 1,
        "started_utc": started_utc,
        "environment": environment,
        "binaries": {
            "baseline": fingerprint(baseline, args.baseline_revision),
            "candidate": fingerprint(candidate, args.candidate_revision),
        },
        "process_warmups_per_binary": 1,
        "measured_repetitions_per_binary": args.repetitions,
        "summarization": "median of each metric across process runs",
        "median": summaries,
        "pairs": pairs,
    }
    args.output.parent.mkdir(parents=True, exist_ok=True)
    args.output.write_text(json.dumps(report, indent=2, ensure_ascii=False) + "\n", encoding="utf-8")


if __name__ == "__main__":
    main()
