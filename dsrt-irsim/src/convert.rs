//! Convert parsed DSRT .net/.stim to IRSIM .sim/.cmd formats.

use crate::parse::{Netlist, Stimulus, TxType};

/// Format an f64 compactly (strip trailing zeros, like Python's {:g}).
fn format_f64_compact(v: f64) -> String {
    if v == v.floor() {
        format!("{}", v as i64)
    } else {
        format!("{}", v)
    }
}

// ── .sim emitter (netlist) ──────────────────────────────────────────────

pub fn emit_sim(netlist: &Netlist, source_name: &str) -> String {
    let mut lines = Vec::new();
    lines.push("| units: 100 tech: scmos".to_string());
    if !source_name.is_empty() {
        lines.push(format!("| Generated from {} by irsim-runner", source_name));
    }

    let default_l = 2;
    let default_w = 4;

    for tx in &netlist.transistors {
        let t = match tx.tx_type {
            TxType::Nmos => "n",
            TxType::Pmos => "p",
        };
        lines.push(format!(
            "{} {} {} {} {} {}",
            t, tx.gate, tx.u, tx.v, default_l, default_w
        ));
    }

    lines.push(String::new()); // trailing newline
    lines.join("\n")
}

// ── .cmd emitter (stimulus) ─────────────────────────────────────────────

fn val_cmd(val: &str) -> &str {
    match val {
        "1" | "H" => "h",
        "0" | "L" => "l",
        _ => "l", // shouldn't happen after validation
    }
}

pub fn emit_cmd(
    nodes: &[String],
    stimulus: &Stimulus,
    source_name: &str,
) -> String {
    let mut lines = Vec::new();
    if !source_name.is_empty() {
        lines.push(format!(
            "| Generated from {} by irsim-runner",
            source_name
        ));
    }
    lines.push("stepsize 10".to_string());

    // IRSIM hard limits (rsim.h): MAXARGS=100 args per line, LSIZE=2000 chars per line.
    // The "d" command counts as one arg, leaving 99 slots for node names.
    // Chunk the display list so each "d" line stays within both limits.
    const IRSIM_D_CHUNK: usize = 20;
    let d_lines: Vec<String> = nodes
        .chunks(IRSIM_D_CHUNK)
        .map(|chunk| format!("d {}", chunk.join(" ")))
        .collect();

    // Initial conditions
    lines.push("| init".to_string());
    for a in &stimulus.init {
        lines.push(format!("{} {}", val_cmd(&a.value), a.node));
    }
    lines.push("s".to_string());
    for dl in &d_lines {
        lines.push(dl.clone());
    }

    // Timed steps — display after each so the log captures every transition
    for step in &stimulus.steps {
        // Format time without trailing zeros (like Python's {:g})
        let t_str = format_f64_compact(step.time);
        lines.push(format!("| t={}ns", t_str));
        for a in &step.assigns {
            lines.push(format!("{} {}", val_cmd(&a.value), a.node));
        }
        lines.push("s".to_string());
        for dl in &d_lines {
            lines.push(dl.clone());
        }
    }

    lines.push("exit".to_string());
    lines.push(String::new()); // trailing newline
    lines.join("\n")
}
