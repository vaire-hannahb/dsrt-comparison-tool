#!/usr/bin/env python3
"""One-shot generator for chain_25 and grid_5x5 circuit files.
Run once, then delete — the .net/.stim files are the deliverables."""

from pathlib import Path

HERE = Path(__file__).parent


def write_chain(n: int):
    lines = ["schema dsrt-netlist/v0", "", "node gate"]
    for i in range(n + 1):
        lines.append(f"node c{i}")
    lines.append("")
    for i in range(n):
        lines.append(f"tx t{i} nmos gate c{i} c{i+1}")
    lines.append("")
    (HERE / f"chain_{n}.net").write_text("\n".join(lines))

    stim = f"""\
schema dsrt-stimulus/v0
timeunit ns

init gate=1 c0=0
step 10 c0=1
stop 20
"""
    (HERE / f"chain_{n}.stim").write_text(stim)
    print(f"wrote chain_{n}.net / .stim  ({n} transistors, {n+1} signal nodes)")


def write_grid(rows: int, cols: int):
    lines = ["schema dsrt-netlist/v0", "", "node gate"]
    for r in range(rows):
        for c in range(cols):
            lines.append(f"node n{r}_{c}")
    lines.append("")
    for r in range(rows):
        for c in range(cols - 1):
            lines.append(f"tx h{r}_{c} nmos gate n{r}_{c} n{r}_{c+1}")
    for r in range(rows - 1):
        for c in range(cols):
            lines.append(f"tx v{r}_{c} nmos gate n{r}_{c} n{r+1}_{c}")
    lines.append("")
    (HERE / f"grid_{rows}x{cols}.net").write_text("\n".join(lines))

    stim = f"""\
schema dsrt-stimulus/v0
timeunit ns

init gate=1 n0_0=0
step 10 n0_0=1
stop 20
"""
    (HERE / f"grid_{rows}x{cols}.stim").write_text(stim)
    n_tx = rows * (cols - 1) + (rows - 1) * cols
    print(f"wrote grid_{rows}x{cols}.net / .stim  ({n_tx} transistors, {rows*cols} signal nodes)")


if __name__ == "__main__":
    write_chain(25)
    write_grid(5, 5)
