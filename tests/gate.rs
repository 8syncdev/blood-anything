//! End to end with the real Blood compiler: set `BLOOD_BIN` or put `blood` on `PATH`.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};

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
fn parameterless_table_is_compared_and_a_wrong_port_is_refused() {
    let dir = fresh("table");
    fs::write(
        dir.join("table.rs"),
        "pub fn table() -> Vec<u32> { vec![42] }\n",
    )
    .unwrap();
    let new = run(
        &dir,
        &["new", "table", "--from", "table.rs", "--fn", "table"],
    );
    assert_eq!(new.code, Some(0), "{}", new.text);
    edit_port(
        &dir,
        "table",
        "assert false\n    0",
        "if out.len() > 0 { out[0] = 42 }\n    1",
    );
    let gate = run(&dir, &["gate", "table"]);
    assert_eq!(gate.code, Some(0), "{}", gate.text);
    assert!(gate.text.contains("check passed: 1 inputs gave the same bits"));
    edit_port(&dir, "table", "out[0] = 42", "out[0] = 43");
    refused(&dir, "table", "MISMATCH");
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
    refused(&dir, "loudest", "`provide` with anything but");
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
        check.text.contains("`provide` with anything but"),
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
        check
            .text
            .contains("x.blood:4: `provide` with anything but"),
        "{}",
        check.text
    );
}

/// Every way found to reach outside the arguments. All are refused before Blood runs.
#[test]
fn a_port_that_reaches_outside_is_refused_before_it_is_built() {
    let dir = example("outside");
    let file = dir
        .join("touched.txt")
        .display()
        .to_string()
        .replace('\\', "/");
    let host = format!("std.sys.write_text(\"{file}\", \"x\") catch {{ _ => {{}} }}\n");
    let libc = format!(
        "try {{ let _f = std.os.Libc.open(\"{file}\", 257, 384)? }} catch {{ _ => {{}} }}\n"
    );
    let port = dir.join("blood/loudest/port.blood");
    let good = fs::read_to_string(&port).unwrap().replace("\r\n", "\n");
    let body = |first: &str| {
        good.replace(
            "    if window == 0",
            &format!("    {first}\n    if window == 0"),
        )
    };
    let needs = |row: &str| body("helper()").replace("-> u64 {", &format!("-> u64 {row} {{"));
    let helper = |row: &str, code: &str| format!("\nfn helper() {row} {{\n    {code}}}\n");
    let libc_row = "needs { std.os.Libc }";
    let cases = [
        (
            "Host",
            body(&format!("provide {{ std.sys.Host }} {{ {host} }}")),
        ),
        (
            "Libc provide",
            body(&format!("provide {{ std.os.Libc }} {{ {libc} }}")),
        ),
        ("needs only", needs(libc_row) + &helper(libc_row, &libc)),
        (
            "several lines",
            needs("needs\n{\n    std.os.Libc\n}") + &helper(libc_row, &libc),
        ),
        (
            "comment before the braces",
            needs("needs // { std.mem.Arena }\n{ std.os.Libc }") + &helper(libc_row, &libc),
        ),
        (
            "second service",
            body("provide { std.mem.Arena, std.sys.Clock.Live } { }"),
        ),
        (
            "inside an interpolation",
            body("let s = \"${provide { std.sys.Host } { 1 }}\""),
        ),
        (
            "a layer of its own",
            body("helper()")
                + "\nservice Door {\n    fn open()\n}\nlayer Door.Live: Door needs { std.os.Libc } {\n    fn open() {}\n}\n",
        ),
        (
            "clock without a service",
            body("if std.perf.now_ns() == 0 { return 9 }"),
        ),
        (
            "std split by a comment",
            body("if std . // x\n perf.now_ns() == 0 { return 9 }"),
        ),
        (
            "a namespace inside std",
            body("if std.mem.later() == 0 { return 9 }")
                + "\nnamespace std.perf\npub fn later() -> u64 { now_ns() }\n",
        ),
        (
            "an intrinsic",
            good.clone() + "\n@intrinsic(\"now_ns\")\nfn now() -> u64\n",
        ),
        (
            "C import",
            good.clone() + "\nextern service C {\n    fn abort() = \"abort\"\n}\n",
        ),
    ];
    for (what, text) in cases {
        assert_ne!(text, good, "{what}: the case changed nothing");
        fs::write(&port, text).unwrap();
        let check = run(&dir, &["check", "loudest"]);
        assert_eq!(check.code, Some(1), "{what}: {}", check.text);
        assert!(
            check.text.contains("is not allowed in a port"),
            "{what}: {}",
            check.text
        );
        assert!(!dir.join("blood/loudest/build").exists(), "{what}: built");
    }

    // In a file of its own, away from the port.
    fs::write(&port, body("helper()")).unwrap();
    fs::write(
        dir.join("blood/loudest/other.blood"),
        format!("namespace loudest\n{}", helper(libc_row, &libc)),
    )
    .unwrap();
    let check = run(&dir, &["check", "loudest"]);
    assert_eq!(check.code, Some(1), "{}", check.text);
    assert!(check.text.contains("other.blood:3:"), "{}", check.text);
    assert!(!dir.join("touched.txt").exists());
}

/// The second line of defence: Blood itself refuses host services for this manifest.
#[test]
fn the_generated_manifest_denies_host_services() {
    let dir = example("caps");
    edit_port(
        &dir,
        "loudest",
        "    if window == 0",
        "    let _t = provide { std.sys.Clock.Live } { std.sys.Clock.now() }\n    if window == 0",
    );
    let blood = std::env::var_os("BLOOD_BIN").unwrap_or_else(|| "blood".into());
    let out = Command::new(blood)
        .current_dir(dir.join("blood/loudest"))
        .args(["build", "loudest", "--release", "--emit", "cdylib", "-o"])
        .arg(dir.join("caps.dll"))
        .output()
        .unwrap();
    assert!(!out.status.success());
    assert!(!dir.join("caps.dll").exists());
}

/// Floats, sorting, maps, strings and the arena: none of it may trip the import check.
#[test]
fn ordinary_std_passes_the_policy() {
    let dir = fresh("ordinary");
    fs::write(
        dir.join("a.rs"),
        "pub fn f(n: u8) -> u64 {\n    u64::from(n)\n}\n",
    )
    .unwrap();
    let new = run(&dir, &["new", "f", "--from", "a.rs", "--fn", "f"]);
    assert_eq!(new.code, Some(0), "{}", new.text);
    edit_port(
        &dir,
        "f",
        "    assert false\n    0\n",
        "    provide { std.mem.Arena } {\n        let v = Vec.new<f64>()\n        for i in 0..n.to_u64() { v.push(i.to_f64() % 7.5) }\n        let u = Vec.new<u64>()\n        for i in 0..n.to_u64() { u.push(n.to_u64() - i) }\n        u.sort()\n        let copy = v.clone()\n        let s = 0.0\n        for x in copy { s += std.f64.ln(x) + std.f64.cbrt(x) + std.f64.atan2(x, 2.0) }\n        let m = Map.new<u64, u64>()\n        m.insert(n.to_u64(), 0)\n        let t = \"${s}\"\n        if t == \"never\" || u != u.clone() || m.len() != 1 { return 0 }\n        n.to_u64()\n    }\n",
    );
    let check = run(&dir, &["check", "f", "--cases", "20"]);
    assert_eq!(check.code, Some(0), "{}", check.text);
}

#[test]
fn a_slow_original_is_named_with_its_input_and_a_remedy() {
    let dir = fresh("slow");
    fs::write(
        dir.join("a.rs"),
        "pub fn h(n: u8) -> u8 {\n    while n == 2 {\n        std::hint::spin_loop();\n    }\n    n\n}\n",
    )
    .unwrap();
    let new = run(&dir, &["new", "h", "--from", "a.rs", "--fn", "h"]);
    assert_eq!(new.code, Some(0), "{}", new.text);
    edit_port(&dir, "h", "    assert false\n    0\n", "    n\n");
    let check = run(&dir, &["check", "h"]);
    assert_eq!(check.code, Some(1), "{}", check.text);
    for part in ["within 10 s", "--timeout-ms", "on edge input #2 (n = 2)"] {
        assert!(check.text.contains(part), "no `{part}` in:\n{}", check.text);
    }
}

#[test]
fn usize_and_isize_returns_are_ported() {
    for ty in ["usize", "isize"] {
        let dir = fresh(&format!("ret_{ty}"));
        fs::write(
            dir.join("a.rs"),
            format!("pub fn f(n: {ty}) -> {ty} {{\n    n\n}}\n"),
        )
        .unwrap();
        let new = run(&dir, &["new", "f", "--from", "a.rs", "--fn", "f"]);
        assert_eq!(new.code, Some(0), "{}", new.text);
        edit_port(&dir, "f", "    assert false\n    0\n", "    n\n");
        for step in ["gate", "wrap"] {
            let done = run(&dir, &[step, "f"]);
            assert_eq!(done.code, Some(0), "{ty} {step}: {}", done.text);
        }
    }
}

/// Blood takes O(n) to receive a `[bool]`, Rust reads one element: thousands of times apart.
/// One repeat count for both sides made this pair take minutes to time.
#[test]
fn a_lopsided_pair_is_timed_quickly() {
    let dir = fresh("lopsided");
    fs::write(
        dir.join("a.rs"),
        "pub fn k(xs: &[bool]) -> bool {\n    xs.first() == Some(&true)\n}\n",
    )
    .unwrap();
    let new = run(&dir, &["new", "k", "--from", "a.rs", "--fn", "k"]);
    assert_eq!(new.code, Some(0), "{}", new.text);
    edit_port(
        &dir,
        "k",
        "    assert false\n    false\n",
        "    if xs.len() == 0 { false } else { xs[0] }\n",
    );
    let started = Instant::now();
    let gate = run(&dir, &["gate", "k"]);
    assert_eq!(gate.code, Some(0), "{}", gate.text);
    assert!(
        started.elapsed() < Duration::from_secs(90),
        "{:?}",
        started.elapsed()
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
    assert!(gate.text.contains("timing both sides"), "{}", gate.text);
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

const CRC: &str = "\
use std::ops::BitXor;

const POLY: u32 = 0xedb8_8320;
static TABLE: [u32; 256] = table();

const fn table() -> [u32; 256] {
    let mut out = [0; 256];
    let mut n = 0;
    while n < 256 {
        let mut c = n as u32;
        let mut k = 0;
        while k < 8 {
            c = if c & 1 == 1 { (c >> 1) ^ POLY } else { c >> 1 };
            k += 1;
        }
        out[n] = c;
        n += 1;
    }
    out
}

struct Crc(u32);

impl Crc {
    fn push(&mut self, byte: u8) {
        self.0 = TABLE[((self.0 ^ byte as u32) & 255) as usize].bitxor(self.0 >> 8);
    }
}

pub fn crc32(data: &[u8]) -> u32 {
    let mut crc = Crc(!0);
    for &byte in data {
        crc.push(byte);
    }
    !crc.0
}
";

const CRC_PORT: &str = "\
namespace crc

@export(\"ba_crc\")
pub fn port(data: [u8]) -> u32 {
    let crc = 0xffffffffu32
    for i in 0..data.len() {
        crc = crc ^ data[i].to_u32()
        for k in 0..8 {
            if crc & 1 == 1 { crc = (crc >> 1) ^ 0xedb88320u32 } else { crc = crc >> 1 }
        }
    }
    crc ^ 0xffffffffu32
}
";

#[test]
fn a_function_with_helpers_is_gated_and_follows_changes_in_them() {
    let dir = fresh("helpers");
    fs::write(dir.join("crc.rs"), CRC).unwrap();
    let new = run(&dir, &["new", "crc", "--from", "crc.rs", "--fn", "crc32"]);
    assert_eq!(new.code, Some(0), "{}", new.text);
    fs::write(dir.join("blood/crc/port.blood"), CRC_PORT).unwrap();
    let gate = run(&dir, &["gate", "crc", "--cases", "300"]);
    assert_eq!(gate.code, Some(0), "{}", gate.text);
    let wrap = run(&dir, &["wrap", "crc"]);
    assert_eq!(wrap.code, Some(0), "{}", wrap.text);

    // Same `crc32`, other polynomial: the port is for code that is no longer there.
    fs::write(
        dir.join("crc.rs"),
        CRC.replace("0xedb8_8320", "0x82f6_3b78"),
    )
    .unwrap();
    let check = run(&dir, &["check", "crc"]);
    assert_eq!(check.code, Some(1), "{}", check.text);
    assert!(
        check.text.contains("differs from the copy"),
        "{}",
        check.text
    );
    fs::copy(dir.join("crc.rs"), dir.join("blood/crc/original.rs")).unwrap();
    refused(&dir, "crc", "MISMATCH");
}

const WORDS: &str = "\
pub fn words(text: &str, least: usize) -> usize {
    text.split_whitespace().filter(|w| w.len() >= least).count()
}
";

/// Splits on every white space character of Unicode, by its UTF-8 bytes.
const WORDS_PORT: &str = "\
namespace words

fn space(t: [u8], i: u64) -> u64 {
    let a = t[i]
    if a == 32u8 || (a >= 9u8 && a <= 13u8) { return 1 }
    if i + 1 < t.len() && a == 0xc2u8 && (t[i + 1] == 0x85u8 || t[i + 1] == 0xa0u8) { return 2 }
    if i + 2 >= t.len() { return 0 }
    let b = t[i + 1]
    let c = t[i + 2]
    if a == 0xe1u8 && b == 0x9au8 && c == 0x80u8 { return 3 }
    if a == 0xe2u8 && b == 0x80u8 && ((c >= 0x80u8 && c <= 0x8au8) || c == 0xa8u8 || c == 0xa9u8 || c == 0xafu8) { return 3 }
    if a == 0xe2u8 && b == 0x81u8 && c == 0x9fu8 { return 3 }
    if a == 0xe3u8 && b == 0x80u8 && c == 0x80u8 { return 3 }
    0
}

@export(\"ba_words\")
pub fn port(text: [u8], least: u64) -> u64 {
    let count = 0u64
    let long = 0u64
    let skip = 0u64
    for i in 0..text.len() {
        if skip > 0 { skip -= 1 } else {
            let gap = space(text, i)
            if gap > 0 {
                if long > 0 && long >= least { count += 1 }
                long = 0
                skip = gap - 1
            } else { long += 1 }
        }
    }
    if long > 0 && long >= least { count += 1 }
    count
}
";

#[test]
fn text_is_ported_and_an_ascii_only_port_is_refused() {
    let dir = fresh("text");
    fs::write(dir.join("words.rs"), WORDS).unwrap();
    let new = run(
        &dir,
        &["new", "words", "--from", "words.rs", "--fn", "words"],
    );
    assert_eq!(new.code, Some(0), "{}", new.text);
    fs::write(dir.join("blood/words/port.blood"), WORDS_PORT).unwrap();
    let gate = run(&dir, &["gate", "words"]);
    assert_eq!(gate.code, Some(0), "{}", gate.text);
    let wrap = run(&dir, &["wrap", "words"]);
    assert_eq!(wrap.code, Some(0), "{}", wrap.text);

    // The wrapper takes a `&str` and gives the answer of the original.
    fs::write(
        dir.join("main.rs"),
        "#[path = \"blood/words/words_blood.rs\"] mod w;\nfn main() { assert!(w::blood_loaded()); print!(\"{}\", w::words(\"M\u{1ed9}t\u{3000}hai  ba\", 3)); }\n",
    )
    .unwrap();
    let built = Command::new("rustc")
        .current_dir(&dir)
        .args(["--edition", "2024", "main.rs", "-o", "main.exe"])
        .status()
        .unwrap();
    assert!(built.success());
    let out = Command::new(dir.join("main.exe")).output().unwrap();
    assert_eq!(String::from_utf8_lossy(&out.stdout), "2");

    edit_port(&dir, "words", "a == 0xc2u8", "a == 0xc1u8");
    refused(&dir, "words", "MISMATCH");
}

const LISTS: &str = "\
/// Escapes what HTML treats as markup.
pub fn escape(text: &str) -> String {
    let mut out = String::new();
    for c in text.chars() {
        match c {
            '<' => out.push_str(\"&lt;\"),
            '&' => out.push_str(\"&amp;\"),
            c => out.push(c),
        }
    }
    out
}

pub fn runs(out: &[i16], least: usize) -> Vec<usize> {
    let mut found = Vec::new();
    let mut from = 0;
    for i in 1..=out.len() {
        if i == out.len() || out[i] != out[from] {
            if i - from >= least {
                found.push(from);
            }
            from = i;
        }
    }
    found
}
";

const ESCAPE_PORT: &str = "\
namespace escape

fn put(mut out: [u8], at: u64, bytes: [u8]) -> u64 {
    if at + bytes.len() <= out.len() {
        for i in 0..bytes.len() { out[at + i] = bytes[i] }
    }
    at + bytes.len()
}

@export(\"ba_escape\")
pub fn port(text: [u8], mut out: [u8]) -> u64 {
    let at = 0u64
    for i in 0..text.len() {
        if text[i] == 60u8 { at = put(mut out, at, [38u8, 108u8, 116u8, 59u8]) }
        else if text[i] == 38u8 { at = put(mut out, at, [38u8, 97u8, 109u8, 112u8, 59u8]) }
        else { at = put(mut out, at, [text[i]]) }
    }
    at
}
";

const RUNS_PORT: &str = "\
namespace runs

@export(\"ba_runs\")
pub fn port(out: [i16], least: u64, mut result: [u64]) -> u64 {
    let count = 0u64
    let from = 0u64
    for i in 1..out.len() + 1 {
        if i == out.len() || out[i] != out[from] {
            if i - from >= least {
                if count < result.len() { result[count] = from }
                count += 1
            }
            from = i
        }
    }
    count
}
";

/// A project with both ports of `LISTS`, gated and wrapped.
fn lists(test: &str) -> PathBuf {
    let dir = fresh(test);
    fs::write(dir.join("lists.rs"), LISTS).unwrap();
    for (name, port) in [("escape", ESCAPE_PORT), ("runs", RUNS_PORT)] {
        let new = run(&dir, &["new", name, "--from", "lists.rs", "--fn", name]);
        assert_eq!(new.code, Some(0), "{}", new.text);
        let path = dir.join(format!("blood/{name}/port.blood"));
        // The stub compiles and says how the result gets out.
        let stub = run(&dir, &["check", name]);
        assert!(stub.text.contains("TRAP"), "{}", stub.text);
        assert!(fs::read_to_string(&path).unwrap().contains("the length"));
        fs::write(path, port).unwrap();
    }
    dir
}

#[test]
fn strings_and_lists_are_returned() {
    let dir = lists("lists");
    for name in ["escape", "runs"] {
        let gate = run(&dir, &["gate", name]);
        assert_eq!(gate.code, Some(0), "{}", gate.text);
        let wrap = run(&dir, &["wrap", name]);
        assert_eq!(wrap.code, Some(0), "{}", wrap.text);
    }
    // 100 times `&` needs far more room than the input is long.
    fs::write(
        dir.join("main.rs"),
        "#[path = \"blood/escape/escape_blood.rs\"] mod e;\n#[path = \"blood/runs/runs_blood.rs\"] mod r;\nfn main() {\n    assert!(e::blood_loaded() && r::blood_loaded());\n    assert_eq!(e::escape(&\"&\".repeat(100)), \"&amp;\".repeat(100));\n    print!(\"{} {:?}\", e::escape(\"a<\u{1ed9}\"), r::runs(&[5, 5, 1, 2, 2], 2));\n}\n",
    )
    .unwrap();
    let built = Command::new("rustc")
        .current_dir(&dir)
        .args(["--edition", "2024", "main.rs", "-o", "main.exe"])
        .output()
        .unwrap();
    assert!(
        built.status.success(),
        "{}",
        String::from_utf8_lossy(&built.stderr)
    );
    let out = Command::new(dir.join("main.exe")).output().unwrap();
    assert_eq!(String::from_utf8_lossy(&out.stdout), "a&lt;\u{1ed9} [0, 3]");
}

#[test]
fn wrong_lists_are_refused() {
    let dir = lists("wrong_lists");
    // One element differs, then only the length.
    edit_port(
        &dir,
        "runs",
        "result[count] = from",
        "result[count] = from + 1",
    );
    refused(
        &dir,
        "runs",
        "MISMATCH: Rust returned [0] (length 1), Blood returned [1]",
    );
    edit_port(&dir, "runs", "from + 1 }", "from }");
    edit_port(&dir, "runs", "i - from >= least", "i - from > least");
    refused(&dir, "runs", "Blood returned [] (length 0)");
    // Far too long: refused at once, not after filling 8 GB.
    edit_port(
        &dir,
        "runs",
        "    count\n}",
        "    if count == 1 { return 1073741824u64 }\n    count\n}",
    );
    edit_port(&dir, "runs", "i - from > least", "i - from >= least");
    refused(
        &dir,
        "runs",
        "WRONG LENGTH: Rust returned [0] (length 1), Blood asked for more than 256 MB",
    );
    // Cuts the result off instead of asking for room: right only when the first guess fits.
    edit_port(
        &dir,
        "escape",
        "    }\n    at\n}\n",
        "    }\n    if at > out.len() { return out.len() }\n    at\n}\n",
    );
    refused(&dir, "escape", "MISMATCH");
    edit_port(
        &dir,
        "escape",
        "{ return out.len() }",
        "{ return out.len() + 1 }",
    );
    refused(&dir, "escape", "WRONG LENGTH: Rust returned");
}

/// Branches that only a literal of the original opens. A port that lacks them agrees on every
/// other input.
#[test]
fn a_port_without_the_branch_of_one_literal_is_refused() {
    let dir = fresh("literals");
    let source = "\
const LIMIT: usize = 300;
pub fn suffix(t: &str) -> u32 { if t.len() > 9 && t.ends_with(\"-ng\\u{e0}y\") { 1 } else { 0 } }
pub fn number(x: i64, y: u8) -> u32 { if x == -48_271 && y != 3 { 1 } else { 0 } }
pub fn length(xs: &[i16]) -> u32 { if xs.len() == LIMIT { 1 } else { 0 } }
pub fn header(xs: &[u8]) -> u32 { if xs.starts_with(b\"\\x89PNG\") { 1 } else { 0 } }
pub fn ratio(x: f64) -> u32 { if x > 0.7312 && x < 0.73120001 { 1 } else { 0 } }
pub fn magic(xs: &[u8]) -> u32 { if xs.starts_with(&[0x89, b'P', b',', 0x0a]) { 1 } else { 0 } }
pub fn noted(xs: &[u8]) -> u32 {
    let magic = [0x7f, // the mark, [always] first, \u{e0}
        b'E', /* , */ b'L', b'F'];
    if xs.starts_with(&magic) { 1 } else { 0 }
}
pub fn shape(xs: &[u8]) -> u32 { match xs { [0x1f, 0x8b, 8, ..] => 1, _ => 0 } }
pub fn rest(xs: &[u8]) -> u32 { match xs { [0x50, 0x4b, 3, 4, _tail @ ..] => 1, _ => 0 } }
pub fn late(xs: &[i16]) -> u32 {
    let t: [u8; 40] = [1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 17, 18, 19, 20, 21, 22,
        23, 24, 25, 26, 27, 28, 29, 30, 31, 32, 33, 34, 35, 36, 37, 38, 39, 40];
    if xs.len() == 300 { t[0] as u32 } else { 0 }
}
pub fn chars(t: &str) -> u32 {
    let common = |c: &char| matches!(c, 'a'|'b'|'c'|'d'|'e'|'f'|'g'|'h'|'i'|'j'|'k'|'l'|'m'|'n'|'o'
        |'p'|'q'|'r'|'s'|'t'|'u'|'v'|'w'|'x'|'y'|'z'|'A'|'B'|'C'|'D'|'E'|'F'|'G'|'H'|'I'|'J');
    if t.len() == 300 && t.chars().filter(common).count() < 299 { 1 } else { 0 }
}
";
    fs::write(dir.join("a.rs"), source).unwrap();
    for name in [
        "suffix", "number", "length", "header", "ratio", "magic", "noted", "shape", "rest", "late",
        "chars",
    ] {
        let new = run(&dir, &["new", name, "--from", "a.rs", "--fn", name]);
        assert_eq!(new.code, Some(0), "{}", new.text);
        edit_port(&dir, name, "    assert false\n", "");
        refused(&dir, name, "Rust returned 1, Blood returned 0");
    }
}

#[test]
fn recheck_names_the_broken_port_and_still_checks_the_others() {
    let dir = example("recheck");
    let few = ["recheck", "--cases", "50"];
    let good = run(&dir, &few);
    assert_eq!(good.code, Some(0), "{}", good.text);
    assert!(
        good.text.contains("1 of 1 ports pass with"),
        "{}",
        good.text
    );

    // Sorted before `loudest`, so the run must go on after a failure.
    let from = dir.join("blood/loudest");
    let bad = dir.join("blood/a_bad");
    fs::create_dir_all(&bad).unwrap();
    for file in ["meta.txt", "original.rs", "package.blood", "port.blood"] {
        let text = fs::read_to_string(from.join(file)).unwrap();
        fs::write(
            bad.join(file),
            text.replace("namespace loudest", "namespace a_bad"),
        )
        .unwrap();
    }
    let mixed = run(&dir, &few);
    assert_eq!(mixed.code, Some(1), "{}", mixed.text);
    assert!(mixed.text.contains("BROKEN a_bad"), "{}", mixed.text);
    assert!(
        mixed.text.contains("1 of 2 ports pass with"),
        "{}",
        mixed.text
    );
    assert!(!dir.join("blood/loudest/report.json").exists());
}
