#!/usr/bin/env python3
"""Generate S2LAL shift register test circuits of arbitrary length.

Usage:
    python gen_s2lal_shift.py <stages> <input_sequence>

Examples:
    python gen_s2lal_shift.py 8 10          # 8-stage, inputs HIGH then LOW
    python gen_s2lal_shift.py 16 1010       # 16-stage, alternating
    python gen_s2lal_shift.py 32 11110000   # 32-stage, burst pattern

The input sequence is a string of 0s and 1s. Each character is one data value
injected at the source on successive clock cycles. The simulation runs long
enough for every value to propagate through all stages and for the full
adiabatic recovery to complete.

Outputs: circuits/s2lal_shift<N>.net  and  circuits/s2lal_shift<N>.stim
"""

import argparse
from pathlib import Path

HERE = Path(__file__).parent


def clk_high(phase: int, tick: int) -> bool:
    """True when clock `phase` is HIGH at `tick` (4-tick pulse, 8-tick cycle)."""
    return (tick - phase) % 8 < 4


def generate(n_stages: int, inputs: str):
    n_clocks = 8  # always 8 phases; stages use clk{phase % 8}
    n_signals = n_stages + 1  # sig0 .. sigN
    n_tx = n_stages * 20

    # ── Netlist ──────────────────────────────────────────────────────────

    net = ["schema dsrt-netlist/v0", ""]
    net.append("# Power rails")
    net.append("node Vdd")
    net.append("node Gnd")
    net.append("")

    net.append("# Clock signals (dual-rail, phases 0-7)")
    for i in range(8):
        net.append(f"node clk{i}_s")
        net.append(f"node clk{i}_x")
    net.append("")

    net.append(f"# Pipeline data signals (dual-rail, sig0-sig{n_stages})")
    for i in range(n_signals):
        net.append(f"node sig{i}_s")
        net.append(f"node sig{i}_x")
    net.append("")

    for i in range(n_stages):
        net.append(f"# Stage {i} internals")
        net.append(f"node fwd{i}_s")
        net.append(f"node fwd{i}_x")
        net.append(f"node bwd{i}_s")
        net.append(f"node bwd{i}_x")
    net.append("")

    for i in range(n_stages):
        phase = i
        c0 = phase % 8       # tgate clock (forward)
        c1 = (phase + 1) % 8 # buffer clock (forward)
        c2 = (phase + 2) % 8 # buffer clock (backward)
        c3 = (phase + 3) % 8 # tgate clock (backward)
        prev = f"sig{i}"
        nxt = f"sig{i + 1}"

        net.append(f"# ── Stage {i}: {prev} → {nxt} (phase {phase}) "
                    + "─" * max(1, 50 - len(f"Stage {i}: {prev} → {nxt} (phase {phase}) ")))

        # Forward unlatched buffer (prev → fwd, driven by c1)
        net.append(f"# Forward unlatched buffer ({prev} → fwd{i}, driven by clk{c1})")
        net.append(f"tx s{i}_ftn0 nmos {prev}_s clk{c1}_s fwd{i}_s")
        net.append(f"tx s{i}_ftp0 pmos {prev}_x clk{c1}_s fwd{i}_s")
        net.append(f"tx s{i}_ftn1 nmos {prev}_x fwd{i}_s Gnd")
        net.append(f"tx s{i}_ftp1 pmos {prev}_s Vdd fwd{i}_x")
        net.append(f"tx s{i}_ftn2 nmos {prev}_s fwd{i}_x clk{c1}_x")
        net.append(f"tx s{i}_ftp2 pmos {prev}_x fwd{i}_x clk{c1}_x")
        net.append("")

        # Forward tgate (fwd → next, controlled by c0)
        net.append(f"# Forward tgate (fwd{i} → {nxt}, controlled by clk{c0})")
        net.append(f"tx s{i}_ftn3 nmos clk{c0}_s fwd{i}_s {nxt}_s")
        net.append(f"tx s{i}_ftp3 pmos clk{c0}_x fwd{i}_s {nxt}_s")
        net.append(f"tx s{i}_ftn4 nmos clk{c0}_s fwd{i}_x {nxt}_x")
        net.append(f"tx s{i}_ftp4 pmos clk{c0}_x fwd{i}_x {nxt}_x")
        net.append("")

        # Backward unlatched buffer (next → bwd, driven by c2)
        net.append(f"# Backward unlatched buffer ({nxt} → bwd{i}, driven by clk{c2})")
        net.append(f"tx s{i}_btn0 nmos {nxt}_s clk{c2}_s bwd{i}_s")
        net.append(f"tx s{i}_btp0 pmos {nxt}_x clk{c2}_s bwd{i}_s")
        net.append(f"tx s{i}_btn1 nmos {nxt}_x bwd{i}_s Gnd")
        net.append(f"tx s{i}_btp1 pmos {nxt}_s Vdd bwd{i}_x")
        net.append(f"tx s{i}_btn2 nmos {nxt}_s bwd{i}_x clk{c2}_x")
        net.append(f"tx s{i}_btp2 pmos {nxt}_x bwd{i}_x clk{c2}_x")
        net.append("")

        # Backward tgate (bwd → prev, controlled by c3)
        net.append(f"# Backward tgate (bwd{i} → {prev}, controlled by clk{c3})")
        net.append(f"tx s{i}_btn3 nmos clk{c3}_s bwd{i}_s {prev}_s")
        net.append(f"tx s{i}_btp3 pmos clk{c3}_x bwd{i}_s {prev}_s")
        net.append(f"tx s{i}_btn4 nmos clk{c3}_s bwd{i}_x {prev}_x")
        net.append(f"tx s{i}_btp4 pmos clk{c3}_x bwd{i}_x {prev}_x")
        net.append("")

    # ── Stimulus ─────────────────────────────────────────────────────────

    k = len(inputs)
    # Total ticks: each input needs 8 ticks to cycle, plus n_stages ticks
    # for the last value to propagate, plus 6 more for its adiabatic recovery.
    # But signal k goes HIGH at cycle*8 + k and LOW at cycle*8 + k + 6.
    # The last signal to go LOW is sig{n_stages} at tick (k-1)*8 + n_stages + 6
    # for a HIGH input (for LOW inputs, the signal stays LOW throughout).
    # We need one extra tick after the last transition.
    #
    # Find the last tick with any transition:
    last_tick = 0
    for cycle_idx, bit in enumerate(inputs):
        if bit == '1':
            # sig{n_stages} goes LOW at cycle_idx*8 + n_stages + 6
            last_tick = max(last_tick, cycle_idx * 8 + n_stages + 6)
        # Clock transitions continue for all cycles regardless of data
    # Even for all-0 inputs, clocks still cycle. The last clock transition
    # for cycle k-1 is at tick (k-1)*8 + 7.
    last_tick = max(last_tick, (k - 1) * 8 + 7)
    total_ticks = last_tick + 1

    # Compute full state at each tick
    def sig_value(sig_idx: int, tick: int) -> bool:
        """Whether signal sig_idx is HIGH at tick."""
        for cycle_idx, bit in enumerate(inputs):
            if bit != '1':
                continue
            rise = cycle_idx * 8 + sig_idx
            fall = rise + 6
            if rise <= tick < fall:
                return True
        return False

    # Build per-tick state and emit only changes
    stim = [
        "schema dsrt-stimulus/v0",
        "timeunit ns",
        "",
        f"# S2LAL {n_stages}-stage shift register",
        f"# Input sequence: {inputs}",
        f"# {n_clocks} clocks, {n_signals} data signals, {total_ticks} ticks",
        "",
    ]

    # Compute init state (tick -1, i.e. the state before tick 0)
    # We init at tick 7 of the "pre-cycle": all clocks at their tick-7 state
    # For the init, we use tick = -1 which maps to the state just before tick 0.
    # Clock phase j at tick -1: (−1 − j) % 8 < 4 → (7 − j) % 8 < 4
    prev_clk = {}
    prev_sig = {}

    init_parts = ["init Vdd=1 Gnd=0"]
    for j in range(8):
        h = clk_high(j, -1)
        prev_clk[j] = h
        init_parts.append(f"clk{j}_s={'1' if h else '0'} clk{j}_x={'0' if h else '1'}")

    for s in range(n_signals):
        prev_sig[s] = False  # all LOW at init
        init_parts.append(f"sig{s}_s=0 sig{s}_x=1")

    stim.append(" ".join(init_parts))
    stim.append("")

    for tick in range(total_ticks):
        changes = []

        # Clock changes
        for j in range(8):
            h = clk_high(j, tick)
            if h != prev_clk[j]:
                prev_clk[j] = h
                changes.append(f"clk{j}_s={'1' if h else '0'} clk{j}_x={'0' if h else '1'}")

        # Data signal changes
        for s in range(n_signals):
            h = sig_value(s, tick)
            if h != prev_sig[s]:
                prev_sig[s] = h
                changes.append(f"sig{s}_s={'1' if h else '0'} sig{s}_x={'0' if h else '1'}")

        if changes:
            time_ns = (tick + 1) * 10
            stim.append(f"step {time_ns} {' '.join(changes)}")

    stim.append("")
    stim.append(f"stop {(total_ticks + 1) * 10}")
    stim.append("")

    # ── Write files ──────────────────────────────────────────────────────

    stem = f"s2lal_shift{n_stages}"
    (HERE / f"{stem}.net").write_text("\n".join(net))
    (HERE / f"{stem}.stim").write_text("\n".join(stim))

    n_nodes = 2 + 8 * 2 + n_signals * 2 + n_stages * 4
    print(f"wrote {stem}.net / .stim")
    print(f"  {n_stages} stages, {n_nodes} nodes, {n_tx} transistors")
    print(f"  8 clocks (mod 8), {n_signals} data signals")
    print(f"  input sequence: {inputs} ({k} values)")
    print(f"  {total_ticks} ticks, stop at {(total_ticks + 1) * 10} ns")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(
        description="Generate S2LAL shift register test circuits")
    parser.add_argument("stages", type=int, help="Number of pipeline stages")
    parser.add_argument("inputs", type=str,
                        help="Input sequence as string of 0s and 1s (e.g. '10' or '1010')")
    args = parser.parse_args()

    if args.stages < 1:
        parser.error("stages must be >= 1")
    if not all(c in '01' for c in args.inputs) or len(args.inputs) == 0:
        parser.error("inputs must be a non-empty string of 0s and 1s")

    generate(args.stages, args.inputs)
