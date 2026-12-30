//! End to end with the real Blood compiler: set `BLOOD_BIN` or put `blood` on `PATH`.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

const EXAMPLE: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/examples/loudest");

struct Outcome {
    code: Option<i32>,
    text: String,
}

fn run(dir: &Path, args: &[&str]) -> Outcome {
    let out = Command::new(env!("CARGO_BIN_EXE_blood-anything"))
        .current_dir(dir)
        .args(args)
        .output()
        .unwrap();
    Outcome {
        code: out.status.code(),
        text: String::from_utf8_lossy(&out.stdout).into_owned()
            + &String::from_utf8_lossy(&out.stderr),
    }
}

fn fresh(test: &str) -> PathBuf {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join(test);
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

/// A copy of the shipped example.
fn example(test: &str) -> PathBuf {
    let dir = fresh(test);
    fs::create_dir_all(dir.join("blood/loudest")).unwrap();
    for file in [
        "loudest.rs",
        "blood/loudest/meta.txt",
        "blood/loudest/original.rs",
        "blood/loudest/package.blood",
        "blood/loudest/port.blood",
    ] {
        fs::copy(Path::new(EXAMPLE).join(file), dir.join(file)).unwrap();
    }
    dir
}

fn edit_port(dir: &Path, name: &str, from: &str, to: &str) {
    let path = dir.join(format!("blood/{name}/port.blood"));
    let port = fs::read_to_string(&path).unwrap().replace("\r\n", "\n");
    assert!(port.contains(from), "port has no `{from}`");
    fs::write(path, port.replacen(from, to, 1)).unwrap();
}

/// Runs the gate and expects a refusal that names `reason`.
fn refused(dir: &Path, name: &str, reason: &str) {
    let gate = run(
        dir,
        &["gate", name, "--cases", "300", "--timeout-ms", "1000"],
    );
    assert_eq!(gate.code, Some(1), "{}", gate.text);
    assert!(
        gate.text.contains(reason),
        "no `{reason}` in:\n{}",
        gate.text
    );
    let wrap = run(dir, &["wrap", name]);
    assert_eq!(wrap.code, Some(1), "{}", wrap.text);
}

#[test]
fn help_and_version_succeed_and_unknown_arguments_exit_2() {
    let call = |args: &[&str]| {
        Command::new(env!("CARGO_BIN_EXE_blood-anything"))
            .args(args)
            .output()
            .unwrap()
    };
    for args in [
        &["--help"][..],
        &["-h"],
        &["gate", "--help"],
        &["new", "-h"],
    ] {
        let out = call(args);
        assert_eq!(out.status.code(), Some(0), "{args:?}");
        assert!(out.stdout.starts_with(b"usage:"), "{args:?}");
        assert!(out.stderr.is_empty(), "{args:?}");
    }
    let version = call(&["--version"]);
    assert_eq!(version.status.code(), Some(0));
    let wanted = format!("blood-anything {}", env!("CARGO_PKG_VERSION"));
    assert_eq!(String::from_utf8_lossy(&version.stdout).trim(), wanted);
    for args in [
        &["nope"][..],
        &["nope", "--help"],
        &["--nope"],
        &["check", "x", "--nope", "1"],
    ] {
        let out = call(args);
        assert_eq!(out.status.code(), Some(2), "{args:?}");
        assert!(out.stdout.is_empty(), "{args:?}");
        assert!(out.stderr.starts_with(b"usage:"), "{args:?}");
    }
}

#[test]
fn off_by_one_is_refused() {
    let dir = example("off_by_one");
    edit_port(
        &dir,
        "loudest",
        "at = i + 1 - window",
        "at = i + 2 - window",
    );
    refused(&dir, "loudest", "MISMATCH");
}

#[test]
fn trap_on_the_empty_slice_is_refused() {
    // Rust returns 0 here and a trapped export also returns 0: only the trap code tells.
    let dir = example("empty_trap");
    edit_port(
        &dir,
        "loudest",
        "    if window == 0",
        "    let first = sound[0]\n    if window == 0",
    );
    refused(&dir, "loudest", "TRAP: Rust returned 0");
}

#[test]
fn endless_loop_is_refused() {
    let dir = example("endless");
    edit_port(
        &dir,
        "loudest",
        "    if window == 0",
        "    if sound.len() == 3 {\n        let i = 0u64\n        while i < 1 { i = i * 1 }\n        return i\n    }\n    if window == 0",
    );
    refused(&dir, "loudest", "HANG");
}

#[test]
fn unedited_stub_is_refused() {
    let dir = fresh("stub");
    fs::copy(
        Path::new(EXAMPLE).join("loudest.rs"),
        dir.join("loudest.rs"),
    )
    .unwrap();
    let new = run(
        &dir,
        &["new", "loudest", "--from", "loudest.rs", "--fn", "loudest"],
    );
    assert_eq!(new.code, Some(0), "{}", new.text);
    refused(&dir, "loudest", "assertion_failed");
}

#[test]
fn wrong_overflow_behaviour_is_refused() {
    let dir = fresh("overflow");
    fs::write(
        dir.join("total.rs"),
        "pub fn total(xs: &[i32]) -> i32 {\n    xs.iter().fold(0, |a, &b| a.wrapping_add(b))\n}\n",
    )
    .unwrap();
    let new = run(
        &dir,
        &["new", "total", "--from", "total.rs", "--fn", "total"],
    );
    assert_eq!(new.code, Some(0), "{}", new.text);
    // Blood's `+=` traps where the original wraps.
    edit_port(
        &dir,
        "total",
        "    assert false\n    0\n",
        "    let a = 0i32\n    for i in 0..xs.len() { a += xs[i] }\n    a\n",
    );
    refused(&dir, "total", "integer_overflow");
    // And the port that wraps passes.
    edit_port(&dir, "total", "@export", "@overflow(wrap)\n@export");
    let gate = run(&dir, &["gate", "total"]);
    assert_eq!(gate.code, Some(0), "{}", gate.text);
}

#[test]
fn other_signature_and_unsafe_are_refused() {
    let dir = example("shape");
    edit_port(&dir, "loudest", "window: u64", "window: u32");
    edit_port(
        &dir,
        "loudest",
        "sound.len() < window",
        "sound.len() < window.to_u64()",
    );
    let check = run(&dir, &["check", "loudest"]);
    assert_eq!(check.code, Some(1), "{}", check.text);

    let dir = example("unsafe");
    edit_port(
        &dir,
        "loudest",
        "    if window == 0",
        "    provide { std.Unsafe } { }\n    if window == 0",
    );
    refused(&dir, "loudest", "`Unsafe` is not allowed");
}

#[test]
fn unsafe_behind_a_string_or_in_the_build_directory_is_refused() {
    let dir = example("unsafe_string");
    edit_port(
        &dir,
        "loudest",
        "    if window == 0",
        "    let s = \"//\"; provide { std.Unsafe } { }\n    if window == 0",
    );
    let check = run(&dir, &["check", "loudest"]);
    assert_eq!(check.code, Some(1), "{}", check.text);
    assert!(
        check.text.contains("`Unsafe` is not allowed"),
        "{}",
        check.text
    );

    let dir = example("unsafe_build");
    fs::create_dir_all(dir.join("blood/loudest/build")).unwrap();
    fs::write(
        dir.join("blood/loudest/build/x.blood"),
        "namespace loudest\n\npub fn extra() -> u64 {\n    provide { std.Unsafe } { }\n    0\n}\n",
    )
    .unwrap();
    edit_port(&dir, "loudest", "    at\n}", "    at + loudest.extra()\n}");
    let check = run(&dir, &["check", "loudest"]);
    assert_eq!(check.code, Some(1), "{}", check.text);
    assert!(
        check.text.contains("x.blood:4: `Unsafe` is not allowed"),
        "{}",
        check.text
    );
}

#[test]
fn a_source_added_under_build_after_the_gate_is_noticed() {
    let dir = example("build_hash");
    let gate = run(&dir, &["gate", "loudest", "--cases", "50"]);
    assert_eq!(gate.code, Some(0), "{}", gate.text);
    fs::write(
        dir.join("blood/loudest/build/x.blood"),
        "namespace loudest\n\npub fn extra() -> u64 { 0 }\n",
    )
    .unwrap();
    let wrap = run(&dir, &["wrap", "loudest"]);
    assert_eq!(wrap.code, Some(1), "{}", wrap.text);
    assert!(wrap.text.contains("a .blood file changed"), "{}", wrap.text);
}

#[test]
fn wrap_refuses_another_function_in_meta_txt() {
    let dir = fresh("meta");
    fs::write(
        dir.join("a.rs"),
        "pub fn f(a: u32) -> u32 { a / 2 }\npub fn g(a: u32) -> u32 { a / 3 }\n",
    )
    .unwrap();
    let new = run(&dir, &["new", "f", "--from", "a.rs", "--fn", "f"]);
    assert_eq!(new.code, Some(0), "{}", new.text);
    edit_port(&dir, "f", "    assert false\n    0\n", "    a / 2\n");
    let gate = run(&dir, &["gate", "f", "--cases", "50"]);
    assert_eq!(gate.code, Some(0), "{}", gate.text);
    let meta = dir.join("blood/f/meta.txt");
    let text = fs::read_to_string(&meta).unwrap();
    fs::write(&meta, text.replace("fn=f", "fn=g")).unwrap();
    let wrap = run(&dir, &["wrap", "f"]);
    assert_eq!(wrap.code, Some(1), "{}", wrap.text);
    assert!(wrap.text.contains("meta.txt"), "{}", wrap.text);
    assert!(!dir.join("blood/f/f_blood.rs").exists());
}

#[test]
fn a_narrow_accumulator_is_caught_on_long_slices() {
    let dir = fresh("mean");
    fs::write(
        dir.join("mean.rs"),
        "pub fn mean(xs: &[u16]) -> u16 {\n    if xs.is_empty() {\n        return 0;\n    }\n    let s: u64 = xs.iter().map(|&x| x as u64).sum();\n    (s / xs.len() as u64) as u16\n}\n",
    )
    .unwrap();
    let new = run(&dir, &["new", "mean", "--from", "mean.rs", "--fn", "mean"]);
    assert_eq!(new.code, Some(0), "{}", new.text);
    edit_port(
        &dir,
        "mean",
        "    assert false\n    0\n",
        "    if xs.len() == 0 { return 0 }\n    let s = 0u32\n    for i in 0..xs.len() { s = s.wrapping_add(xs[i].to_u32()) }\n    (s.to_u64() / xs.len()).to_u16()\n",
    );
    refused(&dir, "mean", "MISMATCH");
}

/// Runs a PowerShell filter over the processes started from `program`, and counts them.
#[cfg(windows)]
fn processes(program: &Path, then: &str) -> usize {
    let script = format!(
        "@(Get-Process harness -ErrorAction SilentlyContinue | Where-Object {{ $_.Path -eq '{}' }} {then}).Count",
        program.display().to_string().replace('\'', "''")
    );
    let out = Command::new("powershell")
        .args(["-NoProfile", "-Command", &script])
        .output()
        .unwrap();
    String::from_utf8_lossy(&out.stdout).trim().parse().unwrap()
}

#[cfg(windows)]
#[test]
fn killing_the_tool_kills_a_hanging_port() {
    use std::time::{Duration, Instant};

    let dir = example("killed");
    edit_port(
        &dir,
        "loudest",
        "    if window == 0",
        "    let i = 0u64\n    while i < 1 { i = i * 1 }\n    if window == 0",
    );
    let harness = std::path::absolute(dir.join("blood/loudest/build/check/harness.exe")).unwrap();
    let mut tool = Command::new(env!("CARGO_BIN_EXE_blood-anything"))
        .current_dir(&dir)
        .args(["check", "loudest", "--timeout-ms", "600000"])
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .unwrap();
    // CPU time shows the port is inside its loop.
    let start = Instant::now();
    let looping = loop {
        if processes(&harness, "| Where-Object { $_.CPU -gt 0.5 }") == 1 {
            break true;
        }
        if start.elapsed() > Duration::from_secs(120) || tool.try_wait().unwrap().is_some() {
            break false;
        }
        std::thread::sleep(Duration::from_millis(200));
    };
    tool.kill().unwrap();
    tool.wait().unwrap();
    assert!(looping, "the port never started looping");
    let killed = Instant::now();
    while processes(&harness, "") != 0 {
        if killed.elapsed() > Duration::from_secs(10) {
            processes(&harness, "| Stop-Process -Force -PassThru");
            panic!("the harness outlived the tool");
        }
        std::thread::sleep(Duration::from_millis(200));
    }
}

#[test]
fn correct_port_passes_wraps_and_falls_back() {
    let dir = example("correct");
    // Indexes out of bounds only at a length the gate never tries: a real trap for the wrapper.
    edit_port(
        &dir,
        "loudest",
        "    if window == 0",
        "    if sound.len() == 4000 { return sound[sound.len()].to_u64() }\n    if window == 0",
    );
    let gate = run(&dir, &["gate", "loudest"]);
    assert_eq!(gate.code, Some(0), "{}", gate.text);
    let wrap = run(&dir, &["wrap", "loudest"]);
    assert_eq!(wrap.code, Some(0), "{}", wrap.text);

    fs::write(
        dir.join("main.rs"),
        "#[path = \"blood/loudest/loudest_blood.rs\"]\nmod w;\nfn main() {\n    let mut s = vec![1i16; 4000];\n    s[3000] = 900;\n    println!(\"{} {} {}\", w::blood_loaded(), w::loudest(&s, 10), w::loudest(&s[..3999], 10));\n}\n",
    )
    .unwrap();
    let built = Command::new("rustc")
        .current_dir(&dir)
        .args([
            "--edition",
            "2024",
            "-D",
            "warnings",
            "-o",
            "app.exe",
            "main.rs",
        ])
        .output()
        .unwrap();
    assert!(
        built.status.success(),
        "{}",
        String::from_utf8_lossy(&built.stderr)
    );
    let app = |off: &str| {
        let out = Command::new(dir.join("app.exe"))
            .env("BLOOD_ANYTHING_OFF", off)
            .output()
            .unwrap();
        String::from_utf8_lossy(&out.stdout).trim().to_string()
    };
    assert_eq!(app("0"), "true 2991 2991");
    assert_eq!(app("1"), "false 2991 2991");

    let dll = fs::read_dir(dir.join("blood/loudest/build/passed"))
        .unwrap()
        .next()
        .unwrap()
        .unwrap()
        .path();
    fs::rename(&dll, dll.with_extension("away")).unwrap();
    assert_eq!(app("0"), "false 2991 2991");
    fs::rename(dll.with_extension("away"), &dll).unwrap();

    edit_port(&dir, "loudest", "    at\n}", "    at // edited\n}");
    let wrap = run(&dir, &["wrap", "loudest"]);
    assert_eq!(wrap.code, Some(1), "{}", wrap.text);
    assert!(
        wrap.text.contains("changed after the gate"),
        "{}",
        wrap.text
    );
    assert!(!dir.join("blood/loudest/loudest_blood.rs").exists());

    // A later gate that fails must not reach the program that is already built.
    edit_port(
        &dir,
        "loudest",
        "at = i + 1 - window",
        "at = i + 2 - window",
    );
    let gate = run(&dir, &["gate", "loudest", "--cases", "300"]);
    assert_eq!(gate.code, Some(1), "{}", gate.text);
    assert_eq!(app("0"), "true 2991 2991");
}
