use clap::Parser;
use std::collections::HashSet;
use std::io::IsTerminal;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::Arc;
use twig::model::*;
use twig::parse;

#[global_allocator]
static GLOBAL: mimalloc::MiMalloc = mimalloc::MiMalloc;

const BOOL_SHORT: &[char] = &['s', 'z', 'l', 't', 'c', 'a', 'D', 'x', 'j', 'r', 'h', 'V'];
const VALUE_SHORT: &[char] = &['d', 'n'];
const LONG_FLAGS: &[&str] = &["--gitignore", "--help", "--version"];
const LONG_VALUES: &[&str] = &["--depth", "--limit"];

#[derive(Parser, Debug)]
#[command(
    name = "twig",
    version,
    about = "Fast, modern directory tree with a filter expression language."
)]
pub struct Cli {
    #[arg(
        value_name = "EXPR",
        help = "Path and/or filter expression",
        allow_hyphen_values = true
    )]
    pub args: Vec<String>,

    #[arg(short = 'd', long = "depth", value_name = "N", help = "Max tree depth")]
    pub depth: Option<usize>,

    #[arg(
        short = 'n',
        long = "limit",
        value_name = "N",
        help = "Max files per directory"
    )]
    pub limit: Option<usize>,

    #[arg(long = "gitignore", help = "Respect .gitignore")]
    pub respect_gitignore: bool,

    #[arg(short = 's', help = "Show file sizes")]
    pub show_bytes: bool,

    #[arg(short = 'z', help = "Show recursive folder sizes")]
    pub show_disk: bool,

    #[arg(short = 'l', help = "Show lines of code")]
    pub show_loc: bool,

    #[arg(short = 't', help = "Show modification times")]
    pub show_dates: bool,

    #[arg(short = 'c', help = "Show file/dir counters")]
    pub show_count: bool,

    #[arg(short = 'a', help = "Show hidden files")]
    pub show_all: bool,

    #[arg(short = 'D', help = "Directories only")]
    pub dirs_only: bool,

    #[arg(short = 'x', help = "Stay on same filesystem")]
    pub same_fs: bool,

    #[arg(short = 'j', help = "JSON output")]
    pub json: bool,

    #[arg(short = 'r', help = "Raw output (no ANSI colors)")]
    pub raw: bool,
}

fn preprocess_args(raw: Vec<String>) -> Result<Vec<String>, String> {
    let mut flags: Vec<String> = Vec::with_capacity(raw.len());
    let mut positionals: Vec<String> = Vec::new();
    let mut after_dd = false;
    let mut used_dd = false;
    let mut seen_bool: HashSet<char> = HashSet::new();
    let mut with_value: Vec<(String, String)> = Vec::new();

    let mut iter = raw.into_iter();
    if let Some(prog) = iter.next() {
        flags.push(prog);
    }

    while let Some(arg) = iter.next() {
        if after_dd {
            positionals.push(arg);
            continue;
        }
        if arg == "--" {
            after_dd = true;
            used_dd = true;
            continue;
        }
        if arg.starts_with("--") {
            let (name, inline_val): (&str, Option<String>) = match arg.split_once('=') {
                Some((n, v)) => (n, Some(v.to_string())),
                None => (arg.as_str(), None),
            };
            if LONG_FLAGS.contains(&name) {
                if inline_val.is_some() {
                    return Err(format!("option '{}' does not take a value", name));
                }
                if !flags.iter().any(|f| f == name) {
                    flags.push(name.to_string());
                }
                continue;
            }
            if LONG_VALUES.contains(&name) {
                let val = match inline_val {
                    Some(v) => v,
                    None => iter
                        .next()
                        .ok_or_else(|| format!("option '{}' requires a value", name))?,
                };
                with_value.retain(|(k, _)| k != name);
                with_value.push((name.to_string(), val));
                continue;
            }
            return Err(format!("unknown option '{}'", name));
        }
        if arg.len() >= 2 && arg.starts_with('-') {
            let bytes = arg.as_bytes();
            // Negative quantities like "-1d" or "-500ms" are filters, not flags.
            if bytes[1].is_ascii_digit() || bytes[1] == b'.' {
                positionals.push(arg);
                continue;
            }
            let body = &arg[1..];
            let chars: Vec<char> = body.chars().collect();
            let mut idx = 0;
            let mut valid = true;
            while idx < chars.len() {
                let c = chars[idx];
                if BOOL_SHORT.contains(&c) {
                    if seen_bool.insert(c) {
                        flags.push(format!("-{}", c));
                    }
                    idx += 1;
                } else if VALUE_SHORT.contains(&c) {
                    let rest: String = chars[idx + 1..].iter().collect();
                    let rest = rest.strip_prefix('=').unwrap_or(&rest).to_string();
                    let val = if rest.is_empty() {
                        iter.next()
                            .ok_or_else(|| format!("option '-{}' requires a value", c))?
                    } else {
                        rest
                    };
                    let key = format!("-{}", c);
                    with_value.retain(|(k, _)| k != &key);
                    with_value.push((key, val));
                    idx = chars.len();
                } else {
                    valid = false;
                    break;
                }
            }
            if valid {
                continue;
            }
            return Err(format!("unknown option '{}'", arg));
        }
        positionals.push(arg);
    }

    for (k, v) in with_value {
        flags.push(k);
        flags.push(v);
    }
    if used_dd {
        flags.push("--".to_string());
    }
    flags.extend(positionals);
    Ok(flags)
}

fn resolve_path(s: &str) -> Option<PathBuf> {
    if s.len() > 2 && s.chars().all(|c| c == '.') {
        return None;
    }
    if s.starts_with('%') || s.starts_with('$') {
        return None;
    }
    if Path::new(s).exists() {
        return Some(PathBuf::from(s));
    }
    #[cfg(windows)]
    {
        if s.starts_with('/') && !s.starts_with("//") && s.len() > 1 {
            let alt = s.trim_start_matches('/').trim_end_matches('/');
            if !alt.is_empty() && Path::new(alt).exists() {
                return Some(PathBuf::from(alt));
            }
        }
    }
    None
}

fn looks_like_path(s: &str) -> bool {
    s == "."
        || s == ".."
        || s.contains('/')
        || s.contains('\\')
        || (s.len() >= 2 && s.as_bytes()[1] == b':')
}

fn looks_like_filter(s: &str) -> bool {
    s.starts_with('%')
        || s.starts_with('$')
        || s.contains('*')
        || s.contains('?')
        || (s.contains('[') && s.contains(']'))
        || (s.len() > 2 && s.starts_with('/') && s.ends_with('/'))
}

fn has_raw_flag(args: &[String]) -> bool {
    args.iter().any(|a| {
        a == "-r"
            || (a.len() > 2
                && a.starts_with('-')
                && !a.starts_with("--")
                && a.contains('r')
                && a[1..].chars().all(|c| BOOL_SHORT.contains(&c)))
    })
}

fn print_error(msg: &str, raw: bool) {
    let color = !raw && std::env::var_os("NO_COLOR").is_none() && std::io::stderr().is_terminal();
    if color {
        eprintln!("\x1b[1;31mtwig error:\x1b[0m {}", msg);
    } else {
        eprintln!("twig error: {}", msg);
    }
}

fn main() -> ExitCode {
    let raw_args: Vec<String> = std::env::args_os()
        .map(|a| a.to_string_lossy().into_owned())
        .collect();
    let raw_hint = has_raw_flag(&raw_args);

    let cli = match preprocess_args(raw_args) {
        Ok(args) => match Cli::try_parse_from(args) {
            Ok(cli) => cli,
            Err(e) => {
                let code = if e.use_stderr() { 2u8 } else { 0u8 };
                let _ = e.print();
                return ExitCode::from(code);
            }
        },
        Err(msg) => {
            print_error(&msg, raw_hint);
            return ExitCode::from(2);
        }
    };

    let raw = cli.raw;

    let mut config = Config {
        respect_gitignore: cli.respect_gitignore,
        show_bytes: cli.show_bytes,
        show_disk: cli.show_disk,
        show_loc: cli.show_loc,
        show_dates: cli.show_dates,
        show_count: cli.show_count,
        show_all: cli.show_all,
        dirs_only: cli.dirs_only,
        same_fs: cli.same_fs,
        json: cli.json,
        raw,
        depth: cli.depth,
        limit: cli.limit,
        ..Default::default()
    };

    let mut target_path: Option<PathBuf> = None;
    let mut filter_tokens: Vec<String> = Vec::new();
    let mut missing_path: Option<String> = None;

    for raw_arg in &cli.args {
        let s = raw_arg.trim();
        if s.is_empty() {
            continue;
        }
        if target_path.is_none() {
            if let Some(p) = resolve_path(s) {
                target_path = Some(p);
                continue;
            }
            if looks_like_path(s) && !looks_like_filter(s) && missing_path.is_none() {
                missing_path = Some(s.to_string());
            }
        }
        filter_tokens.push(s.to_string());
    }

    config.path = match target_path {
        Some(p) => p,
        None => match missing_path {
            Some(miss) => {
                print_error(&format!("path '{}' not found or inaccessible", miss), raw);
                return ExitCode::from(1);
            }
            None => PathBuf::from("."),
        },
    };

    match parse::parse_expression(&filter_tokens) {
        Ok(expr) => config.expr = Some(expr),
        Err(msg) => {
            print_error(&msg, raw);
            return ExitCode::from(2);
        }
    }

    let matcher = match twig::filter::Matcher::new(&config) {
        Ok(m) => Arc::new(m),
        Err(msg) => {
            print_error(&msg, raw);
            return ExitCode::from(2);
        }
    };

    let mut root = match twig::crawler::crawl(&config, &matcher) {
        Ok(Some(root)) => root,
        Ok(None) => return ExitCode::SUCCESS,
        Err(msg) => {
            print_error(&msg, raw);
            return ExitCode::from(1);
        }
    };

    twig::prune::prune_and_aggregate(&mut root, &config);

    match twig::render::render_tree(&root, &config) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) if e.kind() == std::io::ErrorKind::BrokenPipe => ExitCode::SUCCESS,
        Err(e) => {
            print_error(&format!("failed to write output: {}", e), raw);
            ExitCode::from(1)
        }
    }
}
