//! Parsers for DSRT v0 .net and .stim formats.

use std::collections::HashSet;
use std::fmt;

// ── Data types ──────────────────────────────────────────────────────────

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TxType {
    Nmos,
    Pmos,
}

impl fmt::Display for TxType {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            TxType::Nmos => write!(f, "nmos"),
            TxType::Pmos => write!(f, "pmos"),
        }
    }
}

#[derive(Debug, Clone)]
pub struct Transistor {
    pub id: String,
    pub tx_type: TxType,
    pub gate: String,
    pub u: String,
    pub v: String,
}

#[derive(Debug, Clone)]
pub struct Netlist {
    /// Node names in declaration order.
    pub nodes: Vec<String>,
    pub transistors: Vec<Transistor>,
}

#[derive(Debug, Clone)]
pub struct Assignment {
    pub node: String,
    pub value: String, // "0", "1", "L", "H"
}

#[derive(Debug, Clone)]
pub struct Step {
    pub time: f64,
    pub assigns: Vec<Assignment>,
}

#[derive(Debug, Clone)]
pub struct Stimulus {
    pub init: Vec<Assignment>,
    pub steps: Vec<Step>,
    pub stop_time: f64,
}

// ── Errors ──────────────────────────────────────────────────────────────

#[derive(Debug)]
pub struct ParseError {
    pub file: String,
    pub line: usize, // 0 means "whole file"
    pub message: String,
}

impl fmt::Display for ParseError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.line > 0 {
            write!(f, "{}:{}: {}", self.file, self.line, self.message)
        } else {
            write!(f, "{}: {}", self.file, self.message)
        }
    }
}

impl std::error::Error for ParseError {}

fn err(file: &str, line: usize, msg: impl Into<String>) -> ParseError {
    ParseError {
        file: file.to_string(),
        line,
        message: msg.into(),
    }
}

// ── .net parser ─────────────────────────────────────────────────────────

pub fn parse_net(text: &str, filename: &str) -> Result<Netlist, ParseError> {
    let mut nodes = Vec::new();
    let mut node_set = HashSet::new();
    let mut transistors = Vec::new();
    let mut tx_ids = HashSet::new();
    let mut got_schema = false;

    for (lineno, raw) in text.lines().enumerate() {
        let lineno = lineno + 1;
        let line = raw.split('#').next().unwrap().trim();
        if line.is_empty() {
            continue;
        }
        let tokens: Vec<&str> = line.split_whitespace().collect();
        let cmd = tokens[0];

        match cmd {
            "schema" => {
                if tokens.len() != 2 || tokens[1] != "dsrt-netlist/v0" {
                    return Err(err(filename, lineno, format!("bad schema: {:?}", line)));
                }
                got_schema = true;
            }
            "node" => {
                if tokens.len() != 2 {
                    return Err(err(filename, lineno, format!("bad node directive: {:?}", line)));
                }
                let name = tokens[1].to_string();
                if !node_set.insert(name.clone()) {
                    return Err(err(filename, lineno, format!("duplicate node: {:?}", name)));
                }
                nodes.push(name);
            }
            "tx" => {
                if tokens.len() != 6 {
                    return Err(err(filename, lineno, format!("bad tx directive: {:?}", line)));
                }
                let tx_id = tokens[1].to_string();
                let tx_type = match tokens[2] {
                    "nmos" => TxType::Nmos,
                    "pmos" => TxType::Pmos,
                    other => {
                        return Err(err(
                            filename,
                            lineno,
                            format!("bad tx type: {:?}", other),
                        ));
                    }
                };
                let gate = tokens[3].to_string();
                let u = tokens[4].to_string();
                let v = tokens[5].to_string();

                if !tx_ids.insert(tx_id.clone()) {
                    return Err(err(filename, lineno, format!("duplicate tx id: {:?}", tx_id)));
                }
                for nref in [&gate, &u, &v] {
                    if !node_set.contains(nref) {
                        return Err(err(
                            filename,
                            lineno,
                            format!("undeclared node: {:?}", nref),
                        ));
                    }
                }
                transistors.push(Transistor {
                    id: tx_id,
                    tx_type,
                    gate,
                    u,
                    v,
                });
            }
            _ => {
                return Err(err(filename, lineno, format!("unknown directive: {:?}", cmd)));
            }
        }
    }

    if !got_schema {
        return Err(err(filename, 0, "missing schema directive"));
    }
    if nodes.is_empty() {
        return Err(err(filename, 0, "no nodes declared"));
    }
    if transistors.is_empty() {
        return Err(err(filename, 0, "no transistors declared"));
    }

    Ok(Netlist { nodes, transistors })
}

// ── .stim parser ────────────────────────────────────────────────────────

fn parse_assigns(
    tokens: &[&str],
    node_set: &HashSet<String>,
    filename: &str,
    lineno: usize,
) -> Result<Vec<Assignment>, ParseError> {
    let mut assigns = Vec::new();
    for tok in tokens {
        let (name, val) = tok.split_once('=').ok_or_else(|| {
            err(filename, lineno, format!("bad assignment: {:?}", tok))
        })?;
        if !node_set.contains(name) {
            return Err(err(
                filename,
                lineno,
                format!("undeclared node in assignment: {:?}", name),
            ));
        }
        match val {
            "0" | "1" | "L" | "H" => {}
            _ => {
                return Err(err(filename, lineno, format!("bad value: {:?}", val)));
            }
        }
        assigns.push(Assignment {
            node: name.to_string(),
            value: val.to_string(),
        });
    }
    Ok(assigns)
}

pub fn parse_stim(
    text: &str,
    node_names: &[String],
    filename: &str,
) -> Result<Stimulus, ParseError> {
    let node_set: HashSet<String> = node_names.iter().cloned().collect();
    let mut init = Vec::new();
    let mut steps = Vec::new();
    let mut stop_time: Option<f64> = None;
    let mut got_schema = false;
    let mut got_timeunit = false;
    let mut last_time: f64 = -1.0;

    for (lineno, raw) in text.lines().enumerate() {
        let lineno = lineno + 1;
        let line = raw.split('#').next().unwrap().trim();
        if line.is_empty() {
            continue;
        }
        let tokens: Vec<&str> = line.split_whitespace().collect();
        let cmd = tokens[0];

        match cmd {
            "schema" => {
                if tokens.len() != 2 || tokens[1] != "dsrt-stimulus/v0" {
                    return Err(err(filename, lineno, format!("bad schema: {:?}", line)));
                }
                got_schema = true;
            }
            "timeunit" => {
                if tokens.len() != 2 || tokens[1] != "ns" {
                    return Err(err(filename, lineno, format!("bad timeunit: {:?}", line)));
                }
                got_timeunit = true;
            }
            "init" => {
                init = parse_assigns(&tokens[1..], &node_set, filename, lineno)?;
            }
            "step" => {
                if tokens.len() < 3 {
                    return Err(err(
                        filename,
                        lineno,
                        format!("bad step directive: {:?}", line),
                    ));
                }
                let t: f64 = tokens[1].parse().map_err(|_| {
                    err(filename, lineno, format!("bad step time: {:?}", tokens[1]))
                })?;
                if t <= last_time {
                    return Err(err(
                        filename,
                        lineno,
                        format!("step time {} not increasing (last={})", t, last_time),
                    ));
                }
                last_time = t;
                let assigns = parse_assigns(&tokens[2..], &node_set, filename, lineno)?;
                steps.push(Step { time: t, assigns });
            }
            "stop" => {
                if tokens.len() != 2 {
                    return Err(err(filename, lineno, format!("bad stop directive: {:?}", line)));
                }
                stop_time = Some(tokens[1].parse().map_err(|_| {
                    err(filename, lineno, format!("bad stop time: {:?}", tokens[1]))
                })?);
            }
            _ => {
                return Err(err(filename, lineno, format!("unknown directive: {:?}", cmd)));
            }
        }
    }

    if !got_schema {
        return Err(err(filename, 0, "missing schema directive"));
    }
    if !got_timeunit {
        return Err(err(filename, 0, "missing timeunit directive"));
    }
    if init.is_empty() {
        return Err(err(filename, 0, "missing init directive"));
    }
    if steps.is_empty() {
        return Err(err(filename, 0, "missing step directive"));
    }
    let stop_time = stop_time.ok_or_else(|| err(filename, 0, "missing stop directive"))?;

    Ok(Stimulus {
        init,
        steps,
        stop_time,
    })
}
