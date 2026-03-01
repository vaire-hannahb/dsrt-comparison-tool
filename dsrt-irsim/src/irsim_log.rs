//! Parse IRSIM stdout to extract state snapshots.
//!
//! IRSIM `d` output looks like:
//!   Vdd=1 Gnd=0 inp=0 out=1
//! For large circuits it wraps across multiple lines.
//! We accumulate consecutive assignment lines into a single snapshot.

use std::collections::HashMap;

/// A single state snapshot: node values in the order defined by the netlist.
#[derive(Debug, Clone)]
pub struct Snapshot {
    /// One value per node, in netlist node order. '0', '1', or 'X'.
    pub values: Vec<char>,
}

/// Parse IRSIM stdout into a sequence of state snapshots.
///
/// `node_names` defines the expected node order (from the .net file).
/// Returns one Snapshot per simulation step found in the log.
///
/// When the display list is large, `irsim_log.rs` emits the `d` command in
/// chunks (to stay within IRSIM's MAXARGS=100 / LSIZE=2000 limits).  Each
/// chunk produces a separate `values … time = X.000ns` block in stdout.
/// Chunks for the *same* simulation step all carry the *same* timestamp.
/// We must accumulate across same-time blocks and only flush when the
/// timestamp advances (a new `s` step) or at EOF.
pub fn parse_irsim_stdout(
    stdout: &str,
    node_names: &[String],
) -> Result<Vec<Snapshot>, String> {
    let node_count = node_names.len();
    let node_index: HashMap<&str, usize> = node_names
        .iter()
        .enumerate()
        .map(|(i, n)| (n.as_str(), i))
        .collect();

    let mut snapshots = Vec::new();
    // Accumulator for the current step's node values (merged across d chunks)
    let mut current_assigns: HashMap<usize, char> = HashMap::new();
    // Last time-stamp seen; used to detect step boundaries vs. intra-step chunks
    let mut last_time: Option<String> = None;

    for line in stdout.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            // Blank line terminates any in-progress dump
            if !current_assigns.is_empty() {
                snapshots.push(flush_snapshot(&current_assigns, node_count)?);
                current_assigns.clear();
                last_time = None;
            }
            continue;
        }

        // Handle "time = X.000ns[; ...]" markers.
        // A marker with a *new* time value means a new simulation step has
        // started (output from `s`): flush the snapshot accumulated so far.
        // A marker with the *same* time value is a trailing marker from a `d`
        // chunk call for the current step: do NOT flush, keep accumulating.
        if let Some(t) = extract_time_ns(trimmed) {
            if last_time.as_deref() != Some(&t) {
                if !current_assigns.is_empty() {
                    snapshots.push(flush_snapshot(&current_assigns, node_count)?);
                    current_assigns.clear();
                }
                last_time = Some(t);
            }
            // Same time → trailing marker from a d chunk, continue accumulating
            continue;
        }

        // Skip other non-assignment lines (headers, errors, etc.)
        if !is_assignment_line(trimmed) {
            if !current_assigns.is_empty() {
                snapshots.push(flush_snapshot(&current_assigns, node_count)?);
                current_assigns.clear();
                last_time = None;
            }
            continue;
        }

        // Parse assignment tokens: "name=val name=val ..."
        for tok in trimmed.split_whitespace() {
            if let Some((name, val_str)) = tok.split_once('=') {
                if let Some(&idx) = node_index.get(name) {
                    let val = match val_str {
                        "0" => '0',
                        "1" => '1',
                        "X" | "x" => 'X',
                        _ => {
                            return Err(format!(
                                "unexpected IRSIM value for node {}: {:?}",
                                name, val_str
                            ));
                        }
                    };
                    current_assigns.insert(idx, val);
                }
                // Ignore unknown node names (e.g. IRSIM internal nodes)
            }
        }
    }

    // Flush any trailing dump
    if !current_assigns.is_empty() {
        snapshots.push(flush_snapshot(&current_assigns, node_count)?);
    }

    Ok(snapshots)
}

/// Extract the time value from a "time = X.000ns[; ...]" line.
/// Returns the time token (e.g. `"10.000ns"`) or `None` if the line is not a
/// time marker.
fn extract_time_ns(line: &str) -> Option<String> {
    let rest = line.strip_prefix("time = ")?;
    // Time value ends at the first semicolon, space, or end-of-string
    let end = rest
        .find(|c: char| c == ';' || c == ' ')
        .unwrap_or(rest.len());
    let t = &rest[..end];
    if t.ends_with("ns") {
        Some(t.to_string())
    } else {
        None
    }
}

/// Check if a line looks like IRSIM assignment output (name=val pairs).
fn is_assignment_line(line: &str) -> bool {
    // Must contain at least one '=' and not be a "time = ..." line
    if !line.contains('=') {
        return false;
    }
    // "time = 10.000ns" is not a state line
    if line.starts_with("time") {
        return false;
    }
    // Skip IRSIM header/info lines
    if line.starts_with("***")
        || line.starts_with("Using")
        || line.starts_with("Read")
        || line.starts_with("|")
    {
        return false;
    }
    // At least one token should look like "name=val"
    line.split_whitespace()
        .any(|tok| tok.contains('=') && !tok.starts_with('-'))
}

/// Convert accumulated assignments into a Snapshot.
fn flush_snapshot(
    assigns: &HashMap<usize, char>,
    node_count: usize,
) -> Result<Snapshot, String> {
    let mut values = vec!['X'; node_count];
    for (&idx, &val) in assigns {
        values[idx] = val;
    }
    Ok(Snapshot { values })
}
