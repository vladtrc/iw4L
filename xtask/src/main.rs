use std::process::ExitCode;

use xtask::dotenv::Env;
use xtask::repo_root;
use xtask::shell::Res;

const TRACE_TOOLS: &[&str] = &[
    "bench [trace.pftrace]",
    "perf-compare HASH... [--rounds N] [--warmup N] [--replay run.json]",
    "query [trace] <sql>",
    "visual-golden <record|verify> [--dir PATH] [--bin PATH] [--packs DIR] [--require-zero-parse]",
    "cook-pack MAP [--out PATH] [--bin PATH]",
    "bundle-zip ARCHIVE FILE...",
];

/// The clone lifecycle and the formatter. These touch git in this working
/// tree and nothing outside it.
const REPO_TOOLS: &[&str] = &[
    "mr new <name>",
    "mr ship <name>",
    "mr ls",
    "mr fmt FILE.rs...",
    "publish-check",
    "licenses",
    "check-workspace [--structure-only]",
];

const SHIP_TOOLS: &[&str] = &[
    "windows [build|setup]",
    "certs <name> <host>",
    "release [bundles]",
    "publish [NAME...]",
    "deploy [NAME...]",
    "github-release <tag> --notes FILE",
    "logs NAME [--since 2h]",
    "master install user@host --name NAME --port PORT [--ca DIR]",
    "master <update|status|logs|uninstall> NAME [--since 10min]",
    "loc",
];

fn print_tools() {
    println!("xtask trace tools:");
    println!("  {}", TRACE_TOOLS.join(" | "));
    println!("xtask repo tools:");
    for tool in REPO_TOOLS {
        println!("  {tool}");
    }
    println!("xtask ship tools:");
    for tool in SHIP_TOOLS {
        println!("  {tool}");
    }
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let cmd = args.first().cloned().unwrap_or_else(|| "all".to_string());
    let rest = args.get(1..).unwrap_or(&[]);

    if cmd == "all" || cmd == "help" || cmd == "-h" || cmd == "--help" {
        print_tools();
        return ExitCode::SUCCESS;
    }
    // The repo tools and the ship commands report their own failure and carry no pass/fail verdict;
    // the trace gates below print "ok"/"failed" because that verdict is the point.
    if let Some(result) = repo(&cmd, rest).or_else(|| ship(&cmd, rest)) {
        return match result {
            Ok(()) => ExitCode::SUCCESS,
            Err(error) => {
                eprintln!("{cmd}: {error}");
                ExitCode::FAILURE
            }
        };
    }
    let ok = match cmd.as_str() {
        "bench" => xtask::perfetto_query::bench_gate(rest.first().map(std::path::PathBuf::from)),
        "perf-compare" => xtask::perf_compare::run(&repo_root(), rest.to_vec()),
        "query" => xtask::perfetto_query::query_gate(rest.to_vec()),
        "visual-golden" => xtask::visual_golden::run(&repo_root(), rest),
        "cook-pack" => xtask::visual_golden::cook_pack(&repo_root(), rest),
        other => {
            println!("unknown command: {other}");
            print_tools();
            false
        }
    };
    finish(ok)
}

/// `None` when `cmd` is not a repo tool. These read no `.env`: a clone is made
/// and landed with nothing but git and rustfmt.
fn repo(cmd: &str, rest: &[String]) -> Option<Res<()>> {
    let root = repo_root();
    match cmd {
        "check-workspace" => Some(xtask::org::check_workspace(&root, rest)),
        "licenses" => Some(xtask::licenses::run_cli(&root)),
        "mr" => Some(xtask::mrs::run_cli(&root, rest)),
        "publish-check" => Some(xtask::publish_check::run_cli(&root)),
        _ => None,
    }
}

/// `None` when `cmd` is not a ship command, so the trace gates get their turn.
fn ship(cmd: &str, rest: &[String]) -> Option<Res<()>> {
    if cmd == "bundle-zip" {
        return Some(xtask::bundle_zip::run(rest.to_vec()));
    }
    if !matches!(
        cmd,
        "windows"
            | "certs"
            | "release"
            | "publish"
            | "deploy"
            | "github-release"
            | "logs"
            | "master"
            | "loc"
    ) {
        return None;
    }
    let root = repo_root();
    Some(Env::load(&root).and_then(|env| match cmd {
        "windows" => xtask::windows::run_cli(&env, rest),
        "certs" => xtask::certs::run_cli(&env, rest),
        "release" => xtask::release::run_cli(&root, &env, rest),
        "publish" => xtask::publish::run_cli(&root, rest),
        "deploy" => xtask::publish::deploy(&root, &env, rest),
        "github-release" => xtask::github::run_cli(&root, rest),
        "logs" => xtask::publish::logs(&env, rest),
        "master" => xtask::master::run_cli(&root, &env, rest),
        "loc" => xtask::loc::run_cli(&root),
        other => Err(format!("unknown command: {other}")),
    }))
}

fn finish(ok: bool) -> ExitCode {
    println!();
    if ok {
        println!("ok");
        ExitCode::SUCCESS
    } else {
        println!("failed");
        ExitCode::FAILURE
    }
}
