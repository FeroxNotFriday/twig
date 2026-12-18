use std::fs;
use std::path::PathBuf;
use std::process::{Command, Output};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, SystemTime};

static COUNTER: AtomicUsize = AtomicUsize::new(0);

struct Fixture {
    root: PathBuf,
}

impl Fixture {
    fn new(name: &str) -> Self {
        let dir = std::env::temp_dir().join(format!(
            "twig-test-{}-{}-{}",
            name,
            std::process::id(),
            COUNTER.fetch_add(1, Ordering::SeqCst)
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        Fixture { root: dir }
    }

    fn file(&self, rel: &str, content: &str) -> PathBuf {
        let p = self.root.join(rel);
        if let Some(parent) = p.parent() {
            fs::create_dir_all(parent).unwrap();
        }
        fs::write(&p, content).unwrap();
        p
    }

    fn dir(&self, rel: &str) -> PathBuf {
        let p = self.root.join(rel);
        fs::create_dir_all(&p).unwrap();
        p
    }

    fn path(&self, rel: &str) -> String {
        self.root.join(rel).to_str().unwrap().to_string()
    }

    fn run(&self, args: &[&str]) -> Output {
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_twig"));
        for a in args {
            if *a == "{root}" {
                cmd.arg(&self.root);
            } else {
                cmd.arg(a);
            }
        }
        cmd.output().expect("failed to run twig")
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.root);
    }
}

fn out(o: &Output) -> String {
    String::from_utf8_lossy(&o.stdout).replace('\r', "")
}

fn err(o: &Output) -> String {
    String::from_utf8_lossy(&o.stderr).into_owned()
}

#[test]
fn parse_error_aborts_without_tree() {
    let f = Fixture::new("parse");
    f.file("a.txt", "hello");
    let o = f.run(&["-r", "{root}", "..."]);
    assert_eq!(o.status.code(), Some(2), "stderr: {}", err(&o));
    assert!(out(&o).is_empty(), "stdout: {}", out(&o));
    assert!(err(&o).contains("twig error"), "stderr: {}", err(&o));
}

#[test]
fn invalid_regex_is_an_error() {
    let f = Fixture::new("regex");
    f.file("a.txt", "hello");
    let o = f.run(&["-r", "{root}", "/[/"]);
    assert_eq!(o.status.code(), Some(2), "stderr: {}", err(&o));
    assert!(out(&o).is_empty());
    assert!(err(&o).contains("invalid regex"), "stderr: {}", err(&o));
}

#[test]
fn exact_zero_matches_empty_file() {
    let f = Fixture::new("zero");
    f.file("zero.txt", "");
    f.file("a.rs", "x");
    let o = f.run(&["-r", "{root}", "=0"]);
    assert!(o.status.success(), "stderr: {}", err(&o));
    let s = out(&o);
    assert!(s.contains("zero.txt"), "stdout: {}", s);
    assert!(!s.contains("a.rs"), "stdout: {}", s);
    assert!(s.contains("1 file,"), "stdout: {}", s);
}

#[test]
fn double_percent_matches_separate_tokens() {
    let f = Fixture::new("percent");
    f.file("target/inside.txt", "x");
    f.file("keep.txt", "y");
    f.file("keep.rs", "z");
    let a = f.run(&["-r", "{root}", "%%*.txt"]);
    let b = f.run(&["-r", "{root}", "%", "%*.txt"]);
    assert!(a.status.success() && b.status.success());
    assert_eq!(out(&a), out(&b));
    assert!(out(&a).contains("inside.txt"), "stdout: {}", out(&a));
    assert!(out(&a).contains("keep.txt"), "stdout: {}", out(&a));
    assert!(!out(&a).contains("keep.rs"), "stdout: {}", out(&a));
}

#[test]
fn dot_slash_glob_matches_like_bare_glob() {
    let f = Fixture::new("dotslash");
    f.file("a.rs", "x");
    f.file("src/main.rs", "y");
    f.file("b.txt", "z");
    let a = f.run(&["-r", "{root}", "./*.rs"]);
    let b = f.run(&["-r", "{root}", "*.rs"]);
    assert!(a.status.success() && b.status.success());
    assert_eq!(out(&a), out(&b));
    assert!(out(&a).contains("a.rs"));
    assert!(out(&a).contains("main.rs"));
    assert!(!out(&a).contains("b.txt"));
}

#[test]
fn bare_word_matches_stem() {
    let f = Fixture::new("stem");
    f.file("Cargo.toml", "x");
    f.file("main.rs", "y");
    f.file("other.txt", "z");
    let cargo = f.run(&["-r", "{root}", "Cargo"]);
    assert!(
        out(&cargo).contains("Cargo.toml"),
        "stdout: {}",
        out(&cargo)
    );
    assert!(!out(&cargo).contains("main.rs"));
    let main = f.run(&["-r", "{root}", "main"]);
    assert!(out(&main).contains("main.rs"), "stdout: {}", out(&main));
    assert!(!out(&main).contains("Cargo.toml"));
}

#[test]
fn unknown_metrics_do_not_count_as_zero() {
    let f = Fixture::new("metrics");
    f.file("data.bin", "hello");
    f.file("a.txt", "hi");
    let o = f.run(&["-r", "{root}", "-500c"]);
    assert!(o.status.success(), "stderr: {}", err(&o));
    let s = out(&o);
    assert!(s.contains("a.txt"), "stdout: {}", s);
    assert!(!s.contains("data.bin"), "stdout: {}", s);
    let o = f.run(&["-r", "{root}", "=0c"]);
    assert!(!out(&o).contains("data.bin"), "stdout: {}", out(&o));
    let o = f.run(&["-r", "{root}", "%+100l"]);
    assert!(!out(&o).contains("data.bin"), "stdout: {}", out(&o));
}

#[test]
fn future_mtime_is_not_older_than_a_day() {
    let f = Fixture::new("future");
    let p = f.file("future.txt", "x");
    let file = fs::File::options().write(true).open(&p).unwrap();
    file.set_modified(SystemTime::now() + Duration::from_secs(5 * 86_400))
        .unwrap();
    drop(file);

    let older = f.run(&["-r", "{root}", "+1d"]);
    assert!(
        !out(&older).contains("future.txt"),
        "stdout: {}",
        out(&older)
    );
    let newer = f.run(&["-r", "{root}", "-1d"]);
    assert!(
        out(&newer).contains("future.txt"),
        "stdout: {}",
        out(&newer)
    );
    let exact = f.run(&["-r", "{root}", "=1d"]);
    assert!(
        !out(&exact).contains("future.txt"),
        "stdout: {}",
        out(&exact)
    );
}

#[test]
fn ignore_rules_are_opt_in() {
    let f = Fixture::new("ignore");
    f.file("ignored.txt", "x");
    f.file("gitignored.txt", "y");
    f.file("keep.txt", "z");
    f.file(".ignore", "ignored.txt\n");
    f.file(".gitignore", "gitignored.txt\n");

    let plain = f.run(&["-r", "-a", "{root}"]);
    let s = out(&plain);
    assert!(s.contains("ignored.txt"), "stdout: {}", s);
    assert!(s.contains("gitignored.txt"), "stdout: {}", s);
    assert!(s.contains("keep.txt"), "stdout: {}", s);

    let git = f.run(&["-r", "-a", "--gitignore", "{root}"]);
    let s = out(&git);
    assert!(!s.contains("ignored.txt"), "stdout: {}", s);
    assert!(!s.contains("gitignored.txt"), "stdout: {}", s);
    assert!(s.contains("keep.txt"), "stdout: {}", s);
}

#[test]
fn dirs_only_keeps_aggregates() {
    let f = Fixture::new("dirs");
    f.file("sub/big.txt", "0123456789");
    f.file("other.txt", "x");
    let o = f.run(&["-r", "-D", "-z", "-c", "-d", "1", "{root}"]);
    assert!(o.status.success(), "stderr: {}", err(&o));
    let s = out(&o);
    assert!(s.contains("sub"), "stdout: {}", s);
    assert!(s.contains("10 B"), "stdout: {}", s);
    assert!(s.contains("[1f, 0d]"), "stdout: {}", s);
    assert!(!s.contains("big.txt"), "stdout: {}", s);
}

#[test]
fn depth_does_not_truncate_folder_sizes() {
    let f = Fixture::new("depthz");
    f.file("sub/deep/big.txt", "0123456789");
    let o = f.run(&["-r", "-z", "-d", "1", "{root}"]);
    assert!(o.status.success(), "stderr: {}", err(&o));
    let s = out(&o);
    assert!(s.contains("10 B"), "stdout: {}", s);
    assert!(!s.contains("deep"), "stdout: {}", s);
    assert!(!s.contains("big.txt"), "stdout: {}", s);
}

#[test]
fn root_file_respects_filter_and_dirs_only() {
    let f = Fixture::new("rootfile");
    f.file("a.rs", "x");
    f.file("b.txt", "y");
    let a = f.path("a.rs");

    let o = f.run(&["-r", a.as_str(), "-D"]);
    assert!(o.status.success(), "stderr: {}", err(&o));
    assert!(out(&o).is_empty(), "stdout: {}", out(&o));

    let o = f.run(&["-r", a.as_str(), "*.txt"]);
    assert!(o.status.success(), "stderr: {}", err(&o));
    assert!(out(&o).is_empty(), "stdout: {}", out(&o));

    let o = f.run(&["-r", a.as_str(), "*.rs"]);
    assert!(o.status.success(), "stderr: {}", err(&o));
    let s = out(&o);
    assert!(s.contains("a.rs"), "stdout: {}", s);
    assert!(s.contains("1 file,"), "stdout: {}", s);
}

#[test]
fn double_dash_disables_flag_parsing() {
    let f = Fixture::new("dashdash");
    f.file(".hidden.txt", "x");
    f.file("shown.txt", "y");
    let o = f.run(&["-r", "{root}", "-a"]);
    assert!(out(&o).contains(".hidden.txt"), "stdout: {}", out(&o));

    let o = f.run(&["-r", "--", "{root}", "-a"]);
    assert!(o.status.success(), "stderr: {}", err(&o));
    assert!(!out(&o).contains(".hidden.txt"), "stdout: {}", out(&o));
}

#[test]
fn unknown_flag_is_an_error() {
    let f = Fixture::new("badflag");
    f.file("a.txt", "x");
    let o = f.run(&["-r", "--bogus", "{root}"]);
    assert_eq!(o.status.code(), Some(2));
    assert!(err(&o).contains("unknown option"), "stderr: {}", err(&o));

    let o = f.run(&["-r", "-q", "{root}"]);
    assert_eq!(o.status.code(), Some(2));
    assert!(err(&o).contains("unknown option"), "stderr: {}", err(&o));
}

#[test]
fn attached_and_long_depth_values_work() {
    let f = Fixture::new("depth");
    f.file("sub/deep/leaf.txt", "x");
    let a = f.run(&["-r", "-d1", "{root}"]);
    let b = f.run(&["-r", "-d", "1", "{root}"]);
    let c = f.run(&["-r", "--depth=1", "{root}"]);
    let d = f.run(&["-r", "--depth", "1", "{root}"]);
    for o in [&a, &b, &c, &d] {
        assert!(o.status.success(), "stderr: {}", err(o));
    }
    assert_eq!(out(&a), out(&b));
    assert_eq!(out(&a), out(&c));
    assert_eq!(out(&a), out(&d));
    assert!(out(&a).contains("sub"));
    assert!(!out(&a).contains("deep"));
}

#[test]
fn nonexistent_path_with_separator_is_an_error() {
    let f = Fixture::new("missing");
    f.file("a.txt", "x");
    let missing = f.path("missing/dir");
    let o = f.run(&["-r", missing.as_str()]);
    assert_eq!(o.status.code(), Some(1), "stderr: {}", err(&o));
    assert!(err(&o).contains("not found"), "stderr: {}", err(&o));
}

#[test]
fn json_respects_limit_and_dirs_only() {
    let f = Fixture::new("json");
    f.dir("d1");
    f.dir("d2");
    f.file("d1/a.txt", "x");
    f.file("c.txt", "y");
    let o = f.run(&["-j", "-n", "1", "-D", "{root}"]);
    assert!(o.status.success(), "stderr: {}", err(&o));
    let v: serde_json::Value = serde_json::from_str(&out(&o)).expect("valid json");
    let children = v["children"].as_array().expect("children array");
    assert_eq!(children.len(), 1, "json: {}", out(&o));
    assert_eq!(children[0]["name"], "d1");
    assert!(children[0]["is_dir"].as_bool().unwrap());
}

#[test]
fn pluralization() {
    let f = Fixture::new("plural");
    f.file("a.txt", "x");
    f.dir("sub");
    let o = f.run(&["-r", "{root}"]);
    assert!(
        out(&o).contains("1 file, 1 directory"),
        "stdout: {}",
        out(&o)
    );
}

#[test]
fn line_display_plural_as_well() {
    let f = Fixture::new("lines");
    f.file("one.txt", "a\n");
    f.file("zero.txt", "abc");
    let o = f.run(&["-r", "-l", "{root}"]);
    let s = out(&o);
    assert!(s.contains("1 line"), "stdout: {}", s);
    assert!(s.contains("0 lines"), "stdout: {}", s);
}

#[test]
fn colors_are_disabled_when_stdout_is_not_a_terminal() {
    let f = Fixture::new("color");
    f.file("a.txt", "x");
    let o = f.run(&["{root}"]);
    assert!(o.status.success(), "stderr: {}", err(&o));
    assert!(
        !out(&o).contains('\u{1b}'),
        "stdout has ANSI: {:?}",
        out(&o)
    );
}

#[cfg(windows)]
#[test]
fn backslash_filter_matches_like_slash() {
    let f = Fixture::new("windows");
    f.file("sub/with/deep/big.txt", "x");
    let a = f.run(&["-r", "{root}", "sub\\with\\deep"]);
    let b = f.run(&["-r", "{root}", "sub/with/deep"]);
    assert!(a.status.success() && b.status.success());
    assert_eq!(out(&a), out(&b));
    assert!(out(&a).contains("big.txt"), "stdout: {}", out(&a));
}
