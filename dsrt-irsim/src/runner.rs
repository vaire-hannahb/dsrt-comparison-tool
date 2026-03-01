//! IRSIM subprocess invocation, log capture, rule checking, and reporting.

use std::collections::HashSet;
use std::fs;
use std::path::Path;
use std::process::Command;
use std::time::Instant;

use crate::check::{self, CheckOptions, Topology};
use crate::convert;
use crate::irsim_log;
use crate::parse;
use crate::report::{self, Timing};

// ── Result type ─────────────────────────────────────────────────────────

pub struct RunResult {
    pub name: String,
    pub status: String, // "PASS", "FAIL", "WARN"
    pub detail: String,
    pub exit_code: Option<i32>,
    pub report_text: Option<String>,
}

// ── Error patterns ──────────────────────────────────────────────────────

fn is_error_line(line: &str) -> bool {
    let lower = line.to_lowercase();
    lower.contains("error")
        || lower.contains("unknown")
        || lower.contains("bad")
        || lower.contains("unrecognized")
        || lower.contains("can't")
        || lower.contains("no such node")
        || lower.contains("not found")
}

fn is_warn_line(line: &str) -> bool {
    line.to_lowercase().contains("warning")
}

// ── Discover circuits ───────────────────────────────────────────────────

pub fn discover_circuits(dir: &Path) -> Result<Vec<String>, Box<dyn std::error::Error>> {
    let mut nets = HashSet::new();
    let mut stims = HashSet::new();

    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        let path = entry.path();
        if let Some(ext) = path.extension() {
            if let Some(stem) = path.file_stem() {
                let stem = stem.to_string_lossy().to_string();
                match ext.to_string_lossy().as_ref() {
                    "net" => {
                        nets.insert(stem);
                    }
                    "stim" => {
                        stims.insert(stem);
                    }
                    _ => {}
                }
            }
        }
    }

    let mut names: Vec<String> = nets.intersection(&stims).cloned().collect();
    names.sort();
    Ok(names)
}

// ── Run one circuit ─────────────────────────────────────────────────────

pub fn run_circuit(
    name: &str,
    net_path: &Path,
    stim_path: &Path,
    irsim_bin: &Path,
    prm_file: &Path,
    results_dir: &Path,
    bench: bool,
    check_opts: &CheckOptions,
) -> Result<RunResult, Box<dyn std::error::Error>> {
    // Parse DSRT files
    let net_text = fs::read_to_string(net_path)?;
    let stim_text = fs::read_to_string(stim_path)?;

    let net_filename = net_path.file_name().unwrap().to_string_lossy();
    let stim_filename = stim_path.file_name().unwrap().to_string_lossy();

    let netlist = parse::parse_net(&net_text, &net_filename)?;
    let stimulus = parse::parse_stim(&stim_text, &netlist.nodes, &stim_filename)?;

    // Convert to IRSIM formats
    let sim_text = convert::emit_sim(&netlist, &net_filename);
    let cmd_text = convert::emit_cmd(&netlist.nodes, &stimulus, &stim_filename);

    // Write temp files
    fs::create_dir_all(results_dir)?;
    let sim_path = results_dir.join(format!("{}.sim", name));
    let cmd_path = results_dir.join(format!("{}.cmd", name));
    fs::write(&sim_path, &sim_text)?;
    fs::write(&cmd_path, &cmd_text)?;

    // Invoke IRSIM (timed if --bench)
    let sim_start = Instant::now();
    let output = Command::new(irsim_bin)
        .arg(prm_file)
        .arg(&sim_path)
        .arg(format!("-{}", cmd_path.display()))
        .output()?;
    let sim_elapsed = sim_start.elapsed();

    let stdout = String::from_utf8_lossy(&output.stdout).to_string();
    let stderr = String::from_utf8_lossy(&output.stderr).to_string();
    let exit_code = output.status.code();

    // Clean up temp .sim/.cmd
    let _ = fs::remove_file(&sim_path);
    let _ = fs::remove_file(&cmd_path);

    // Classify IRSIM run
    let combined = format!("{}{}", stdout, stderr);
    let (irsim_status, irsim_detail) = if exit_code != Some(0) {
        (
            "FAIL",
            format!(
                "exit code {}",
                exit_code.map_or("unknown".to_string(), |c| c.to_string())
            ),
        )
    } else if combined.lines().any(is_error_line) {
        ("FAIL", "error string in output".to_string())
    } else if combined.lines().any(is_warn_line) {
        ("WARN", "warning in output".to_string())
    } else {
        ("PASS", String::new())
    };

    // Write raw IRSIM log
    let log_path = results_dir.join(format!("{}.log", name));
    let log_contents = format!(
        "--- circuit: {name}\n\
         --- status: {status}\n\
         {detail_line}\
         --- exit_code: {exit_code}\n\
         --- stdout ---\n\
         {stdout}\
         --- stderr ---\n\
         {stderr}\
         --- end ---\n",
        name = name,
        status = irsim_status,
        detail_line = if irsim_detail.is_empty() {
            String::new()
        } else {
            format!("--- detail: {}\n", irsim_detail)
        },
        exit_code = exit_code.map_or("none".to_string(), |c| c.to_string()),
        stdout = stdout,
        stderr = stderr,
    );
    fs::write(&log_path, &log_contents)?;

    // If IRSIM failed, skip rule checking
    if irsim_status == "FAIL" {
        return Ok(RunResult {
            name: name.to_string(),
            status: irsim_status.to_string(),
            detail: irsim_detail,
            exit_code,
            report_text: None,
        });
    }

    // Parse IRSIM stdout → snapshots
    let trace = irsim_log::parse_irsim_stdout(&stdout, &netlist.nodes)
        .map_err(|e| -> Box<dyn std::error::Error> { e.into() })?;

    // Build topology and powered maps
    let topo = Topology::from_netlist(&netlist);
    let powered = check::build_powered_maps(&stimulus, &topo.node_index, topo.node_count());

    // Verify alignment: powered maps and trace should have same count
    let expected_snapshots = 1 + stimulus.steps.len(); // init + N steps
    if trace.len() != expected_snapshots {
        return Err(format!(
            "snapshot count mismatch: expected {} (1 init + {} steps), got {} from IRSIM",
            expected_snapshots,
            stimulus.steps.len(),
            trace.len()
        )
        .into());
    }

    // Rule checking (timed if --bench)
    let check_start = Instant::now();
    let step_results = check::check_all(&topo, &powered, &trace, check_opts);
    let check_elapsed = check_start.elapsed();

    // Timing
    let timing = if bench {
        Some(Timing {
            sim_ns: sim_elapsed.as_nanos(),
            check_ns: check_elapsed.as_nanos(),
        })
    } else {
        None
    };

    // Emit report
    let report_text = report::emit_report(
        name,
        &netlist.nodes,
        &trace,
        &step_results,
        timing.as_ref(),
    );

    // Write report
    let report_path = results_dir.join(format!("{}.report", name));
    fs::write(&report_path, &report_text)?;

    // Final status: any violations → note them in detail
    let total_violations: usize = step_results.iter().map(|s| s.violations.len()).sum();
    let detail = if total_violations > 0 {
        let mut counts = std::collections::HashMap::new();
        for sr in &step_results {
            for v in &sr.violations {
                *counts.entry(v.rule.clone()).or_insert(0usize) += 1;
            }
        }
        let mut parts: Vec<String> = Vec::new();
        for rule in &["CON", "REV0", "REV1", "REV2", "STAT"] {
            if let Some(&c) = counts.get(*rule) {
                parts.push(format!("{}={}", rule, c));
            }
        }
        format!("{} violations ({})", total_violations, parts.join(" "))
    } else {
        irsim_detail
    };

    // IRSIM passed but we may have rule violations — that's not a FAIL,
    // the circuit just isn't reversible. Status reflects IRSIM success.
    Ok(RunResult {
        name: name.to_string(),
        status: irsim_status.to_string(),
        detail,
        exit_code,
        report_text: Some(report_text),
    })
}
