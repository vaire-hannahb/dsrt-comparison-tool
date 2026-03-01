mod check;
mod convert;
mod irsim_log;
mod parse;
mod report;
mod runner;

use std::path::PathBuf;
use std::process;

use crate::check::CheckOptions;

/// Find an executable on PATH, like `which(1)`.
fn which(name: &str) -> Option<PathBuf> {
    std::env::var_os("PATH").and_then(|paths| {
        std::env::split_paths(&paths)
            .map(|dir| dir.join(name))
            .find(|p| p.is_file())
    })
}

fn main() {
    let args: Vec<String> = std::env::args().collect();

    if args.len() < 2 {
        print_usage(&args[0]);
        process::exit(1);
    }

    // Parse CLI arguments
    let mut irsim_bin: Option<PathBuf> = None;
    let mut prm_file: Option<PathBuf> = None;
    let mut results_dir = PathBuf::from("results");
    let mut run_all = false;
    let mut bench = false;
    let mut check_opts = CheckOptions::default();
    let mut positional = Vec::new();

    let mut i = 1;
    while i < args.len() {
        match args[i].as_str() {
            "--irsim-bin" => {
                i += 1;
                irsim_bin = Some(PathBuf::from(&args[i]));
            }
            "--prm" => {
                i += 1;
                prm_file = Some(PathBuf::from(&args[i]));
            }
            "--results-dir" => {
                i += 1;
                results_dir = PathBuf::from(&args[i]);
            }
            "--all" => {
                run_all = true;
            }
            "--bench" => {
                bench = true;
            }
            "--strict" => {
                check_opts.check_rev2 = true;
            }
            "--static" => {
                check_opts.check_stat = true;
            }
            "--help" | "-h" => {
                print_usage(&args[0]);
                process::exit(0);
            }
            _ => {
                positional.push(args[i].clone());
            }
        }
        i += 1;
    }

    let irsim_bin = irsim_bin.unwrap_or_else(|| {
        which("irsim").unwrap_or_else(|| {
            eprintln!("error: 'irsim' not found on PATH");
            eprintln!("  put the irsim binary on PATH, or use --irsim-bin <path>");
            process::exit(1);
        })
    });

    let prm_file = prm_file.unwrap_or_else(|| {
        std::env::var("IRSIM_PRM")
            .map(PathBuf::from)
            .unwrap_or_else(|_| {
                eprintln!("error: no .prm file specified");
                eprintln!("  set IRSIM_PRM=/path/to/scmos100.prm, or use --prm <path>");
                process::exit(1);
            })
    });

    if run_all {
        let circuits_dir = if positional.is_empty() {
            PathBuf::from("circuits")
        } else {
            PathBuf::from(&positional[0])
        };
        run_all_circuits(
            &circuits_dir,
            &irsim_bin,
            &prm_file,
            &results_dir,
            bench,
            &check_opts,
        );
    } else {
        if positional.len() < 2 {
            eprintln!("error: need <circuit.net> <circuit.stim> or --all [circuits_dir]");
            process::exit(1);
        }
        let net_path = PathBuf::from(&positional[0]);
        let stim_path = PathBuf::from(&positional[1]);
        run_single(
            &net_path,
            &stim_path,
            &irsim_bin,
            &prm_file,
            &results_dir,
            bench,
            &check_opts,
        );
    }
}

fn print_usage(prog: &str) {
    eprintln!("usage: {} <circuit.net> <circuit.stim> [options]", prog);
    eprintln!("       {} --all [circuits_dir] [options]", prog);
    eprintln!();
    eprintln!("options:");
    eprintln!("  --irsim-bin <path>   path to IRSIM binary");
    eprintln!("  --prm <path>         path to .prm technology file");
    eprintln!("  --results-dir <dir>  directory for .log and .report files (default: results/)");
    eprintln!("  --all                run all .net/.stim pairs in a directory");
    eprintln!("  --bench              include timing in reports");
    eprintln!("  --strict             also check REV2 (strict reversibility)");
    eprintln!("  --static             also check STAT (static operation)");
}

fn run_single(
    net_path: &PathBuf,
    stim_path: &PathBuf,
    irsim_bin: &PathBuf,
    prm_file: &PathBuf,
    results_dir: &PathBuf,
    bench: bool,
    check_opts: &CheckOptions,
) {
    let name = net_path
        .file_stem()
        .unwrap()
        .to_string_lossy()
        .to_string();

    match runner::run_circuit(
        &name,
        net_path,
        stim_path,
        irsim_bin,
        prm_file,
        results_dir,
        bench,
        check_opts,
    ) {
        Ok(result) => {
            if let Some(ref report) = result.report_text {
                print!("{}", report);
            } else {
                println!(
                    "{:<24} {:6}  {}",
                    result.name, result.status, result.detail
                );
            }
            if result.status == "FAIL" {
                process::exit(1);
            }
        }
        Err(e) => {
            eprintln!("error: {}: {}", name, e);
            process::exit(1);
        }
    }
}

fn run_all_circuits(
    circuits_dir: &PathBuf,
    irsim_bin: &PathBuf,
    prm_file: &PathBuf,
    results_dir: &PathBuf,
    bench: bool,
    check_opts: &CheckOptions,
) {
    let names = match runner::discover_circuits(circuits_dir) {
        Ok(names) => names,
        Err(e) => {
            eprintln!("error discovering circuits: {}", e);
            process::exit(1);
        }
    };

    if names.is_empty() {
        eprintln!("No circuits found in {}", circuits_dir.display());
        process::exit(1);
    }

    println!("Found {} circuits in {}", names.len(), circuits_dir.display());
    println!();

    let mut results = Vec::new();
    for name in &names {
        let net_path = circuits_dir.join(format!("{}.net", name));
        let stim_path = circuits_dir.join(format!("{}.stim", name));
        match runner::run_circuit(
            name,
            &net_path,
            &stim_path,
            irsim_bin,
            prm_file,
            results_dir,
            bench,
            check_opts,
        ) {
            Ok(r) => results.push(r),
            Err(e) => {
                eprintln!("error: {}: {}", name, e);
                results.push(runner::RunResult {
                    name: name.clone(),
                    status: "FAIL".to_string(),
                    detail: format!("error: {}", e),
                    exit_code: None,
                    report_text: None,
                });
            }
        }
    }

    // Summary table
    let max_name = results.iter().map(|r| r.name.len()).max().unwrap_or(7);
    println!(
        "{:<width$}  Status  Detail",
        "Circuit",
        width = max_name
    );
    println!("{}", "-".repeat(max_name + 50));
    for r in &results {
        println!(
            "{:<width$}  {:6}  {}",
            r.name,
            r.status,
            r.detail,
            width = max_name,
        );
    }

    let n_pass = results.iter().filter(|r| r.status == "PASS").count();
    let n_fail = results.iter().filter(|r| r.status == "FAIL").count();
    let n_warn = results.iter().filter(|r| r.status == "WARN").count();
    println!();
    println!(
        "{} passed, {} failed, {} warnings out of {} circuits",
        n_pass, n_fail, n_warn,
        results.len()
    );
    println!("Reports written to {}/", results_dir.display());

    if n_fail > 0 {
        process::exit(1);
    }
}
