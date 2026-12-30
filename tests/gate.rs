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
    let dll = dir.join("blood/loudest/build/gate/loudest.dll");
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
}
