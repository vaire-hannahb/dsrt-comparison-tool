//! Rule checking for DSRT transistor semantics against IRSIM state traces.
//!
//! Checks: CON, REV0, REV1, REV2, STAT.
//! Cannot check: CLEAN (IRSIM doesn't report strong/weak distinction).

use std::collections::{HashMap, VecDeque};

use crate::irsim_log::Snapshot;
use crate::parse::{Netlist, Stimulus, TxType};

// ── Indexed topology ────────────────────────────────────────────────────

/// Transistor with node indices instead of names.
#[derive(Debug, Clone)]
pub struct IndexedTx {
    pub id: String,
    pub tx_type: TxType,
    pub gate: usize,
    pub u: usize,
    pub v: usize,
}

/// Indexed topology for efficient rule checking.
pub struct Topology {
    pub node_names: Vec<String>,
    pub node_index: HashMap<String, usize>,
    pub transistors: Vec<IndexedTx>,
    /// For each node: list of (tx_index, other_endpoint_index).
    /// Only endpoint connections (u↔v), not gate connections.
    pub adjacency: Vec<Vec<(usize, usize)>>,
}

impl Topology {
    pub fn from_netlist(netlist: &Netlist) -> Self {
        let node_names = netlist.nodes.clone();
        let node_index: HashMap<String, usize> = node_names
            .iter()
            .enumerate()
            .map(|(i, n)| (n.clone(), i))
            .collect();

        let transistors: Vec<IndexedTx> = netlist
            .transistors
            .iter()
            .map(|tx| IndexedTx {
                id: tx.id.clone(),
                tx_type: tx.tx_type.clone(),
                gate: node_index[&tx.gate],
                u: node_index[&tx.u],
                v: node_index[&tx.v],
            })
            .collect();

        let n = node_names.len();
        let mut adjacency = vec![Vec::new(); n];
        for (ti, tx) in transistors.iter().enumerate() {
            adjacency[tx.u].push((ti, tx.v));
            adjacency[tx.v].push((ti, tx.u));
        }

        Topology {
            node_names,
            node_index,
            transistors,
            adjacency,
        }
    }

    pub fn node_count(&self) -> usize {
        self.node_names.len()
    }
}

// ── Powered map ─────────────────────────────────────────────────────────

/// Which nodes are externally driven, and to what value.
#[derive(Debug, Clone)]
pub struct PoweredMap {
    /// For each node index: Some('0' or '1') if driven, None if not.
    pub driven: Vec<Option<char>>,
}

/// Build the sequence of powered maps from the stimulus.
/// Returns N+1 maps: one for init, one for each step.
pub fn build_powered_maps(
    stimulus: &Stimulus,
    node_index: &HashMap<String, usize>,
    node_count: usize,
) -> Vec<PoweredMap> {
    let mut maps = Vec::new();

    // Start with init: all nodes in init are driven.
    let mut current = vec![None; node_count];
    for a in &stimulus.init {
        let idx = node_index[&a.node];
        current[idx] = Some(logic_char(&a.value));
    }
    maps.push(PoweredMap {
        driven: current.clone(),
    });

    // Each step updates the driven values cumulatively.
    for step in &stimulus.steps {
        for a in &step.assigns {
            let idx = node_index[&a.node];
            current[idx] = Some(logic_char(&a.value));
        }
        maps.push(PoweredMap {
            driven: current.clone(),
        });
    }

    maps
}

/// Convert a stim value string to logical character.
fn logic_char(val: &str) -> char {
    match val {
        "1" | "H" => '1',
        "0" | "L" => '0',
        _ => 'X',
    }
}

// ── Transistor on/off predicates ────────────────────────────────────────

fn is_tx_on(tx: &IndexedTx, snapshot: &Snapshot) -> bool {
    let gate_val = snapshot.values[tx.gate];
    match tx.tx_type {
        TxType::Nmos => gate_val == '1',
        TxType::Pmos => gate_val == '0',
    }
}

// ── Violation types ─────────────────────────────────────────────────────

#[derive(Debug, Clone)]
pub struct Violation {
    pub rule: String,    // "CON", "REV0", "REV1", "REV2", "STAT"
    pub element: String, // transistor id or node name
    pub reason: String,  // machine-comparable tag
    pub details: Vec<(String, String)>, // key=value pairs for context
}

/// Options for which rules to check.
pub struct CheckOptions {
    pub check_rev2: bool,
    pub check_stat: bool,
}

impl Default for CheckOptions {
    fn default() -> Self {
        CheckOptions {
            check_rev2: false,
            check_stat: false,
        }
    }
}

// ── Main check entry point ──────────────────────────────────────────────

/// Result for a single step transition.
pub struct StepResult {
    pub step_index: usize, // B state index (1-based in the trace)
    pub violations: Vec<Violation>,
    pub skipped: bool,     // true if X values forced us to skip
}

/// Check all rules across the full trace.
/// Returns one StepResult per A→B transition.
pub fn check_all(
    topo: &Topology,
    powered: &[PoweredMap],
    trace: &[Snapshot],
    opts: &CheckOptions,
) -> Vec<StepResult> {
    assert_eq!(powered.len(), trace.len(),
        "powered map count ({}) != snapshot count ({})", powered.len(), trace.len());

    let mut results = Vec::new();

    for i in 0..trace.len() - 1 {
        let a = &trace[i];
        let b = &trace[i + 1];
        let powered_a = &powered[i];
        let powered_b = &powered[i + 1];

        // Skip if any node has X in either A or B
        let has_x = a.values.iter().any(|&v| v == 'X')
            || b.values.iter().any(|&v| v == 'X');

        if has_x {
            results.push(StepResult {
                step_index: i + 1,
                violations: Vec::new(),
                skipped: true,
            });
            continue;
        }

        let mut violations = Vec::new();

        // CON(A, B)
        check_con(topo, b, &mut violations);

        // REV0(A, B)
        check_rev0(topo, a, b, &mut violations);

        // REV1(A, B)
        check_rev1(topo, a, b, powered_a, powered_b, &mut violations);

        // REV2(A, B) — optional
        if opts.check_rev2 {
            check_rev2(topo, a, b, &mut violations);
        }

        // STAT(A, B) — optional
        if opts.check_stat {
            check_stat(topo, b, powered_b, &mut violations);
        }

        let has_violations = !violations.is_empty();
        results.push(StepResult {
            step_index: i + 1,
            violations,
            skipped: false,
        });
        if has_violations {
            break;
        }
    }

    results
}

// ── CON check ───────────────────────────────────────────────────────────

/// CON(A, B): If two nodes are B-connected, they have the same value in B.
///
/// Find connected components through transistors on in B.
/// Each component must have a uniform value.
fn check_con(topo: &Topology, b: &Snapshot, violations: &mut Vec<Violation>) {
    let n = topo.node_count();
    let mut visited = vec![false; n];

    for start in 0..n {
        if visited[start] {
            continue;
        }

        // BFS through B-on transistors
        let mut component = Vec::new();
        let mut queue = VecDeque::new();
        queue.push_back(start);
        visited[start] = true;

        while let Some(node) = queue.pop_front() {
            component.push(node);
            for &(ti, other) in &topo.adjacency[node] {
                if !visited[other] && is_tx_on(&topo.transistors[ti], b) {
                    visited[other] = true;
                    queue.push_back(other);
                }
            }
        }

        // Check uniform value within the component
        if component.len() > 1 {
            let first_val = b.values[component[0]];
            for &node in &component[1..] {
                if b.values[node] != first_val {
                    violations.push(Violation {
                        rule: "CON".to_string(),
                        element: topo.node_names[node].clone(),
                        reason: "B_connected_different_values".to_string(),
                        details: vec![
                            (topo.node_names[component[0]].clone(), first_val.to_string()),
                            (topo.node_names[node].clone(), b.values[node].to_string()),
                        ],
                    });
                }
            }
        }
    }
}

// ── REV0 check ──────────────────────────────────────────────────────────

/// REV0(A, B): If gate changes, endpoints must agree in A and agree in B.
fn check_rev0(
    topo: &Topology,
    a: &Snapshot,
    b: &Snapshot,
    violations: &mut Vec<Violation>,
) {
    for tx in &topo.transistors {
        let a_gate = a.values[tx.gate];
        let b_gate = b.values[tx.gate];

        if a_gate == b_gate {
            continue; // gate didn't change
        }

        let a_u = a.values[tx.u];
        let a_v = a.values[tx.v];
        let b_u = b.values[tx.u];
        let b_v = b.values[tx.v];

        if a_u != a_v {
            violations.push(Violation {
                rule: "REV0".to_string(),
                element: tx.id.clone(),
                reason: "A_endpoints_differ".to_string(),
                details: vec![
                    (topo.node_names[tx.u].clone(), a_u.to_string()),
                    (topo.node_names[tx.v].clone(), a_v.to_string()),
                ],
            });
        }

        if b_u != b_v {
            violations.push(Violation {
                rule: "REV0".to_string(),
                element: tx.id.clone(),
                reason: "B_endpoints_differ".to_string(),
                details: vec![
                    (topo.node_names[tx.u].clone(), b_u.to_string()),
                    (topo.node_names[tx.v].clone(), b_v.to_string()),
                ],
            });
        }
    }
}

// ── REV1 check ──────────────────────────────────────────────────────────

/// REV1(A, B): Any node that changes value must be AB-connected to
/// an A-powered node AND AB-connected to a B-powered node.
///
/// AB-connected = reachable through transistors on in both A and B
/// (stably-on), following the existing Rust simulator's approach.
fn check_rev1(
    topo: &Topology,
    a: &Snapshot,
    b: &Snapshot,
    powered_a: &PoweredMap,
    powered_b: &PoweredMap,
    violations: &mut Vec<Violation>,
) {
    let n = topo.node_count();

    // Flood fill from A-powered nodes through stably-on transistors
    let reachable_a = flood_fill_from_powered(topo, a, b, powered_a);
    // Flood fill from B-powered nodes through stably-on transistors
    let reachable_b = flood_fill_from_powered(topo, a, b, powered_b);

    for node in 0..n {
        if a.values[node] != b.values[node] {
            // Node changed — must be reachable from both
            if !reachable_a[node] {
                violations.push(Violation {
                    rule: "REV1".to_string(),
                    element: topo.node_names[node].clone(),
                    reason: "not_AB_connected_to_A_powered".to_string(),
                    details: vec![
                        ("A_val".to_string(), a.values[node].to_string()),
                        ("B_val".to_string(), b.values[node].to_string()),
                    ],
                });
            }
            if !reachable_b[node] {
                violations.push(Violation {
                    rule: "REV1".to_string(),
                    element: topo.node_names[node].clone(),
                    reason: "not_AB_connected_to_B_powered".to_string(),
                    details: vec![
                        ("A_val".to_string(), a.values[node].to_string()),
                        ("B_val".to_string(), b.values[node].to_string()),
                    ],
                });
            }
        }
    }
}

/// BFS from powered nodes through transistors that are on in BOTH A and B.
fn flood_fill_from_powered(
    topo: &Topology,
    a: &Snapshot,
    b: &Snapshot,
    powered: &PoweredMap,
) -> Vec<bool> {
    let n = topo.node_count();
    let mut reached = vec![false; n];
    let mut queue = VecDeque::new();

    // Seed with powered nodes
    for node in 0..n {
        if powered.driven[node].is_some() {
            reached[node] = true;
            queue.push_back(node);
        }
    }

    // BFS through stably-on transistors (on in both A and B)
    while let Some(node) = queue.pop_front() {
        for &(ti, other) in &topo.adjacency[node] {
            if !reached[other] {
                let tx = &topo.transistors[ti];
                if is_tx_on(tx, a) && is_tx_on(tx, b) {
                    reached[other] = true;
                    queue.push_back(other);
                }
            }
        }
    }

    reached
}

// ── REV2 check ──────────────────────────────────────────────────────────

/// REV2(A, B): If gate changes, all four endpoint values must be identical.
fn check_rev2(
    topo: &Topology,
    a: &Snapshot,
    b: &Snapshot,
    violations: &mut Vec<Violation>,
) {
    for tx in &topo.transistors {
        let a_gate = a.values[tx.gate];
        let b_gate = b.values[tx.gate];

        if a_gate == b_gate {
            continue;
        }

        let a_u = a.values[tx.u];
        let a_v = a.values[tx.v];
        let b_u = b.values[tx.u];
        let b_v = b.values[tx.v];

        // All four must be equal
        if !(a_u == a_v && a_v == b_u && b_u == b_v) {
            violations.push(Violation {
                rule: "REV2".to_string(),
                element: tx.id.clone(),
                reason: "endpoints_not_constant".to_string(),
                details: vec![
                    (format!("A_{}", topo.node_names[tx.u]), a_u.to_string()),
                    (format!("A_{}", topo.node_names[tx.v]), a_v.to_string()),
                    (format!("B_{}", topo.node_names[tx.u]), b_u.to_string()),
                    (format!("B_{}", topo.node_names[tx.v]), b_v.to_string()),
                ],
            });
        }
    }
}

// ── STAT check ──────────────────────────────────────────────────────────

/// STAT(A, B): Every node in B is B-connected to a B-powered node.
fn check_stat(
    topo: &Topology,
    b: &Snapshot,
    powered_b: &PoweredMap,
    violations: &mut Vec<Violation>,
) {
    let n = topo.node_count();
    let mut reached = vec![false; n];
    let mut queue = VecDeque::new();

    // Seed with B-powered nodes
    for node in 0..n {
        if powered_b.driven[node].is_some() {
            reached[node] = true;
            queue.push_back(node);
        }
    }

    // BFS through B-on transistors
    while let Some(node) = queue.pop_front() {
        for &(ti, other) in &topo.adjacency[node] {
            if !reached[other] && is_tx_on(&topo.transistors[ti], b) {
                reached[other] = true;
                queue.push_back(other);
            }
        }
    }

    // Any unreached node is a STAT violation
    for node in 0..n {
        if !reached[node] {
            violations.push(Violation {
                rule: "STAT".to_string(),
                element: topo.node_names[node].clone(),
                reason: "not_B_connected_to_powered".to_string(),
                details: vec![
                    ("B_val".to_string(), b.values[node].to_string()),
                ],
            });
        }
    }
}
