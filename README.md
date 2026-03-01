# dsrt-comparison

Runs `.net`/`.stim` circuit pairs through every available DSRT engine, parses the `dsrt-report/v0` output, and compares node states and rule violations step by step.

## PATH requirements

All tools must be on your `PATH` before running anything.

| Tool               | Command | Notes |
|--------------------|---|---|
| DSRT Python engine | `dsrt-python` | install from `dsrt-python/` |
| DSRT Rust engine   | `dsrt` | install from `dsrt-rust/` |
| IRSIM wrapper      | `irsim-runner` | build from `dsrt-irsim/` with `cargo build --release` |
| IRSIM binary       | `irsim` | build from `dsrt-irsim/irsim-src/` |

The IRSIM `.prm` technology file must also be set:

```
export IRSIM_PRM=/path/to/scmos100.prm
```

At least two of the three engines (`dsrt-python`, `dsrt`, `irsim-runner`) must be available to run a comparison.

## Repository layout

```
dsrt-comparison-tool/     # comparison harness
  circuits/               # .net netlist + .stim stimulus pairs
  compare.py              # main harness
  report.py               # dsrt-report/v0 parser

dsrt-irsim/               # IRSIM wrapper (Rust)
  src/                    # irsim-runner source
  irsim-src/              # IRSIM source tree (build separately)
```

## Usage

```
python dsrt-comparison-tool/compare.py [options]
```

| Option | Description |
|---|---|
| `--circuits DIR` | Path to circuit directory (default: `./circuits`) |
| `--bench` | Include per-engine simulation and check timing |
| `--strict` | Enable REV2 rule checks |
| `--static` | Enable STAT (static) checks |
| `--clean` | Enable CLEAN checks |
| `--exhaustive` | Enable exhaustive state enumeration |
| `--save` | Save per-engine reports to `results/` |

## Test circuits

| Circuit | Description |
|---|---|
| `cmos_inverter` | Single CMOS inverter (1 PMOS + 1 NMOS) |
| `nand2` | 2-input NAND gate |
| `nor2` | 2-input NOR gate |
| `mux2` | 2-to-1 multiplexer |
| `pass_transistor` | Pass-transistor switch |
| `transmission_gate` | Transmission gate |
| `sram_cell` | 6-transistor SRAM bit cell |
| `buffer_chain` | Inverter chain (buffer) |
| `chain_25` | 25-transistor NMOS pass chain |
| `grid_5x5` | 5×5 NMOS switch grid |
| `s2lal_shift*` | S2LAL shift register (1–4096 stages) |
