#!/usr/bin/env python3
"""
dsrt-comparison — invoke engines on test circuits and compare their reports.

Usage:
    python compare.py [--circuits DIR] [--bench] [--strict] [--static] [--clean] [--exhaustive] [--save]
"""

from __future__ import annotations

import argparse
import shutil
import subprocess
import sys
from pathlib import Path

from report import Report, StateRecord, Violation, parse_report, ParseError

ENGINES: dict[str, list[str]] = {
    "dsrt-rust": {
        "cmd": ["dsrt", "{net}", "{stim}"],
    },
    "dsrt-python": {
        "cmd": ["dsrt-python", "{net}", "{stim}"],
    },
    "irsim": {
        "cmd": ["irsim-runner", "{net}", "{stim}"],
    },
}


def main() -> None:
    args = parse_args()
    circuits_dir = Path(args.circuits)
    results_dir = Path(__file__).resolve().parent / "results"

    if not circuits_dir.is_dir():
        print(f"error: circuits directory not found: {circuits_dir}", file=sys.stderr)
        sys.exit(1)

    # Discover available engines via PATH
    available: dict[str, list[str]] = {}
    for name, engine in ENGINES.items():
        if shutil.which(engine["cmd"][0]):
            available[name] = engine["cmd"]
        else:
            print(f"  skip {name}: '{engine['cmd'][0]}' not found on PATH")

    if len(available) < 2:
        print("error: need at least 2 engines to compare", file=sys.stderr)
        print(f"  found: {list(available.keys()) or '(none)'}", file=sys.stderr)
        print(f"  hint: install tools so 'dsrt' and 'dsrt-python' are on PATH", file=sys.stderr)
        sys.exit(1)

    # Build extra flags
    extra_flags: list[str] = []
    if args.bench:
        extra_flags.append("--bench")
    if args.strict:
        extra_flags.append("--strict")
    if args.static:
        extra_flags.append("--static")
    if args.clean:
        extra_flags.append("--clean")
    if args.exhaustive:
        extra_flags.append("--exhaustive")

    # Discover circuits
    net_files = sorted(circuits_dir.glob("*.net"))
    if not net_files:
        print(f"error: no .net files found in {circuits_dir}", file=sys.stderr)
        sys.exit(1)

    circuits: list[tuple[Path, Path]] = []
    for net in net_files:
        stim = net.with_suffix(".stim")
        if stim.exists():
            circuits.append((net, stim))
        else:
            print(f"  warn: no matching .stim for {net.name}, skipping")

    print(f"Engines: {', '.join(available.keys())}")
    print(f"Circuits: {len(circuits)}")
    print(f"Flags: {' '.join(extra_flags) if extra_flags else '(default)'}")
    print()

    # Run and compare
    total_circuits = 0
    total_match = 0
    total_differ = 0
    total_errors = 0
    bench_rows: list[dict] = []

    for net, stim in circuits:
        circuit_name = net.stem
        reports: dict[str, Report] = {}

        for engine_name, cmd_template in available.items():
            cmd = [
                t.replace("{net}", str(net)).replace("{stim}", str(stim))
                for t in cmd_template
            ] + extra_flags

            try:
                result = subprocess.run(
                    cmd, capture_output=True, text=True, timeout=30,
                )
                if result.returncode != 0:
                    print(f"  {circuit_name}/{engine_name}: FAIL (exit {result.returncode})")
                    if result.stderr.strip():
                        for line in result.stderr.strip().splitlines()[:3]:
                            print(f"    {line}")
                    total_errors += 1
                    continue
                report = parse_report(result.stdout)
                reports[engine_name] = report

                if args.save:
                    results_dir.mkdir(exist_ok=True)
                    out = results_dir / f"{circuit_name}.{engine_name}.report"
                    out.write_text(result.stdout)

            except subprocess.TimeoutExpired:
                print(f"  {circuit_name}/{engine_name}: TIMEOUT")
                total_errors += 1
            except ParseError as e:
                print(f"  {circuit_name}/{engine_name}: PARSE ERROR: {e}")
                total_errors += 1

        if len(reports) < 2:
            continue

        total_circuits += 1
        diffs = compare_reports(circuit_name, reports)

        if diffs:
            total_differ += 1
            print(f"  {circuit_name}: DIFFERS")
            for d in diffs:
                print(f"    {d}")
        else:
            total_match += 1
            print(f"  {circuit_name}: MATCH")

        # Collect bench data
        if args.bench:
            row = {"circuit": circuit_name}
            for ename, r in reports.items():
                if r.bench:
                    row[f"{ename}_sim_ns"] = r.bench.get("sim_ns", 0)
                    row[f"{ename}_check_ns"] = r.bench.get("check_ns", 0)
            bench_rows.append(row)

    # Summary
    print()
    print(f"Summary: {total_match} match, {total_differ} differ, {total_errors} errors out of {total_circuits} compared")

    if bench_rows and args.bench:
        print()
        print_bench_table(bench_rows, list(available.keys()))


# ── Comparison logic ─────────────────────────────────────────────────────

def compare_reports(circuit: str, reports: dict[str, Report]) -> list[str]:
    """Compare reports from multiple engines. Return list of difference descriptions."""
    diffs: list[str] = []
    engines = list(reports.keys())

    # Check node lists agree
    ref_nodes = reports[engines[0]].nodes
    for e in engines[1:]:
        if reports[e].nodes != ref_nodes:
            diffs.append(f"node lists differ: {engines[0]}={ref_nodes} vs {e}={reports[e].nodes}")
            return diffs  # can't compare further

    # Check state count agrees
    ref_len = len(reports[engines[0]].states)
    for e in engines[1:]:
        if len(reports[e].states) != ref_len:
            diffs.append(f"state count differs: {engines[0]}={ref_len} vs {e}={len(reports[e].states)}")

    # Compare states pairwise
    min_len = min(len(reports[e].states) for e in engines)
    for si in range(min_len):
        # Compare values
        ref_vals = reports[engines[0]].states[si].values
        for e in engines[1:]:
            other_vals = reports[e].states[si].values
            for ni, (rv, ov) in enumerate(zip(ref_vals, other_vals)):
                if rv == ov:
                    continue
                # X is wildcard — unknown doesn't disagree with anything
                if rv == "X" or ov == "X":
                    continue
                node_name = ref_nodes[ni] if ni < len(ref_nodes) else f"node{ni}"
                diffs.append(
                    f"state {si} node {node_name}: "
                    f"{engines[0]}={rv} vs {e}={ov}"
                )

        # Compare violations
        ref_viol = {v.key for v in reports[engines[0]].states[si].violations}
        for e in engines[1:]:
            other_viol = {v.key for v in reports[e].states[si].violations}
            only_ref = ref_viol - other_viol
            only_other = other_viol - ref_viol
            for vk in only_ref:
                diffs.append(
                    f"state {si} violation {vk[0]} {vk[1]}: "
                    f"in {engines[0]} but not {e}"
                )
            for vk in only_other:
                diffs.append(
                    f"state {si} violation {vk[0]} {vk[1]}: "
                    f"in {e} but not {engines[0]}"
                )

    return diffs


# ── Bench table ──────────────────────────────────────────────────────────

def print_bench_table(rows: list[dict], engines: list[str]) -> None:
    # Build columns
    cols = ["circuit"]
    for e in engines:
        cols.append(f"{e} (sim)")
        cols.append(f"{e} (chk)")

    # Header
    widths = [max(len(c), 12) for c in cols]
    widths[0] = max(widths[0], max(len(r["circuit"]) for r in rows))
    header = "  ".join(c.ljust(w) for c, w in zip(cols, widths))
    print(header)
    print("  ".join("-" * w for w in widths))

    for row in rows:
        parts = [row["circuit"].ljust(widths[0])]
        for e in engines:
            sim = row.get(f"{e}_sim_ns")
            chk = row.get(f"{e}_check_ns")
            parts.append(_fmt_ns(sim).rjust(widths[len(parts)]))
            parts.append(_fmt_ns(chk).rjust(widths[len(parts)]))
        print("  ".join(parts))


def _fmt_ns(ns: int | None) -> str:
    if ns is None:
        return "-"
    if ns < 1_000:
        return f"{ns} ns"
    if ns < 1_000_000:
        return f"{ns / 1_000:.1f} us"
    return f"{ns / 1_000_000:.1f} ms"


# ── Utilities ────────────────────────────────────────────────────────────

def parse_args() -> argparse.Namespace:
    p = argparse.ArgumentParser(
        description="Compare dsrt engines on a set of test circuits.",
    )
    p.add_argument(
        "--circuits", default=str(Path(__file__).resolve().parent / "circuits"),
        help="path to directory of .net/.stim pairs (default: ./circuits)",
    )
    p.add_argument("--bench", action="store_true", help="include timing")
    p.add_argument("--strict", action="store_true", help="enable REV2 checks")
    p.add_argument("--static", action="store_true", help="enable STAT checks")
    p.add_argument("--clean", action="store_true", help="enable CLEAN checks")
    p.add_argument("--exhaustive", action="store_true", help="enable exhaustive state enumeration")
    p.add_argument("--save", action="store_true", help="save per-engine reports to results/")
    return p.parse_args()


if __name__ == "__main__":
    main()
