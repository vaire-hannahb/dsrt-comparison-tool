//! Emit dsrt-report/v0 format output.

use crate::check::{StepResult, Violation};
use crate::irsim_log::Snapshot;

/// Timing information (optional, only when --bench is used).
pub struct Timing {
    pub sim_ns: u128,
    pub check_ns: u128,
}

/// Emit a complete dsrt-report/v0 to a String.
pub fn emit_report(
    circuit_name: &str,
    node_names: &[String],
    trace: &[Snapshot],
    step_results: &[StepResult],
    timing: Option<&Timing>,
) -> String {
    let mut out = String::new();

    // Header
    out.push_str("schema dsrt-report/v0\n");
    out.push('\n');
    out.push_str(&format!("circuit: {}\n", circuit_name));
    out.push_str("engine: irsim\n");
    out.push_str(&format!("nodes: {}\n", node_names.join(" ")));
    out.push('\n');

    // State lines + violations
    // Only emit states up to where checking stopped (state 0 + checked steps).
    let states_to_emit = 1 + step_results.len();
    for si in 0..states_to_emit.min(trace.len()) {
        let snap = &trace[si];
        let vals: Vec<&str> = snap
            .values
            .iter()
            .map(|c| match c {
                '0' => "0",
                '1' => "1",
                _ => "X",
            })
            .collect();
        out.push_str(&format!("state {}  {}\n", si, vals.join(" ")));

        // Violations are attached to the B state (step_results[i] covers
        // the transition from trace[i] to trace[i+1], so its violations
        // belong to state i+1).
        if si > 0 {
            // step_results[si-1] covers transition to state si
            let sr = &step_results[si - 1];
            if sr.skipped {
                out.push_str("  # skipped: X values present\n");
            }
            for v in &sr.violations {
                out.push_str(&format_violation(v));
            }
        }
    }

    // Summary
    out.push('\n');
    let total_steps = step_results.len();
    let total_violations: usize = step_results.iter().map(|s| s.violations.len()).sum();
    let mut rule_counts = std::collections::HashMap::new();
    for sr in step_results {
        for v in &sr.violations {
            *rule_counts.entry(v.rule.clone()).or_insert(0usize) += 1;
        }
    }

    let mut summary = format!(
        "summary: steps={} violations={}",
        total_steps, total_violations
    );
    // Append per-rule counts in a stable order
    for rule in &["CON", "REV0", "REV1", "REV2", "STAT"] {
        if let Some(&count) = rule_counts.get(*rule) {
            summary.push_str(&format!(" {}={}", rule, count));
        }
    }
    out.push_str(&summary);
    out.push('\n');

    // Bench line (optional)
    if let Some(t) = timing {
        out.push_str(&format!(
            "bench: sim_ns={} check_ns={}\n",
            t.sim_ns, t.check_ns
        ));
    }

    out
}

fn format_violation(v: &Violation) -> String {
    let mut s = format!("  violation {} {} {}", v.rule, v.element, v.reason);
    for (k, val) in &v.details {
        s.push_str(&format!(" {}={}", k, val));
    }
    s.push('\n');
    s
}
