//! Port Rust functions to Blood behind a C ABI, and refuse ports that behave differently.

mod cases;
mod glue;
mod job;
mod policy;
mod project;
mod run;
mod scan;
mod sig;

use std::fs;
use std::path::PathBuf;
use std::process::{Command, ExitCode};
use std::time::Duration;

use project::{Project, absolute, find_blood, hash, tool_output, write};
use run::{Bench, Options};

const USAGE: &str = "usage: blood-anything <command>
  doctor                                   find Blood, rustc and the C toolchain
  scan [path] [--all]                      list what can be ported, and why the rest cannot
  scan [path] --report                     the same as counts for an issue, without your names
  new <name> --from <file.rs> --fn <fn>    scaffold blood/<name>/
  check <name>                             compare the port with the Rust original
  bench <name>                             time both
  gate <name>                              check, bench, write blood/<name>/report.json
  wrap <name>                              write the Rust wrapper for a port that passed
  recheck                                  check every port under blood/, say after a new Blood
options for check, bench, gate, recheck:
  --seed <n> (1)   --cases <random inputs> (2000)   --timeout-ms <n> (2000)";

fn main() -> ExitCode {
    if let Err(e) = job::kill_children_with_us() {
        eprintln!("warning: if this process is killed, a running port may keep running: {e}");
    }
    let args: Vec<String> = std::env::args().skip(1).collect();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let result = match args[..] {
        ["--help" | "-h"]
        | [
            "doctor" | "scan" | "new" | "check" | "bench" | "gate" | "wrap" | "recheck",
            "--help" | "-h",
        ] => {
            println!("{USAGE}");
            return ExitCode::SUCCESS;
        }
        ["--version"] => {
            println!("blood-anything {}", env!("CARGO_PKG_VERSION"));
            return ExitCode::SUCCESS;
        }
        ["doctor"] => doctor(),
        ["scan"] => scan(".", false),
        ["scan", "--all"] => scan(".", true),
        ["scan", "--report"] => report("."),
        ["scan", path, "--report"] | ["scan", "--report", path] => report(path),
        ["scan", path] if !path.starts_with('-') => scan(path, false),
        ["scan", path, "--all"] | ["scan", "--all", path] => scan(path, true),
        ["new", name, "--from", from, "--fn", function]
        | ["new", name, "--fn", function, "--from", from] => new(name, from, function),
        [command @ ("check" | "bench" | "gate"), name, ref rest @ ..] => match options(rest) {
            Some(options) => match command {
                "check" => check(name, &options),
                "bench" => bench(name, &options),
                _ => gate(name, &options),
            },
            None => return usage(),
        },
        ["recheck", ref rest @ ..] => match options(rest) {
            Some(options) => recheck(&options),
            None => return usage(),
        },
        ["wrap", name] => wrap(name),
        _ => return usage(),
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(message) => {
            eprintln!("{message}");
            ExitCode::FAILURE
        }
    }
}

fn usage() -> ExitCode {
    eprintln!("{USAGE}");
    ExitCode::from(2)
}

fn options(mut rest: &[&str]) -> Option<Options> {
    let mut options = Options::default();
    while let [flag, value, tail @ ..] = rest {
        let value: u64 = value.parse().ok()?;
        match *flag {
            "--seed" => options.seed = value,
            "--cases" => options.cases = value,
            "--timeout-ms" => options.timeout = Duration::from_millis(value),
            _ => return None,
        }
        rest = tail;
    }
    rest.is_empty().then_some(options)
}

fn new(name: &str, from: &str, function: &str) -> Result<(), String> {
    let dir = project::create(name, from, function)?;
    println!(
        "created {}\nedit {}, then: blood-anything check {name}",
        dir.display(),
        dir.join("port.blood").display()
    );
    Ok(())
}

fn scan(path: &str, all: bool) -> Result<(), String> {
    scan::Scan::of(path.as_ref())?.print(all);
    Ok(())
}

fn report(path: &str) -> Result<(), String> {
    print!("{}", scan::Scan::of(path.as_ref())?.report());
    Ok(())
}

fn first_line(text: &str) -> &str {
    text.lines().next().unwrap_or("").trim()
}

fn version(program: &std::ffi::OsStr) -> Result<String, String> {
    tool_output(Command::new(program).arg("--version")).map(|t| first_line(&t).to_string())
}

/// Builds a one-line Rust program and a one-export Blood DLL: the real test of both toolchains.
fn doctor() -> Result<(), String> {
    let dir = std::env::temp_dir().join(format!("blood-anything-doctor-{}", std::process::id()));
    let package = dir.join("doctor");
    fs::create_dir_all(&package).map_err(|e| e.to_string())?;
    let mut missing = 0;
    let mut report = |what: &str, result: Result<String, String>, fix: &str| match result {
        Ok(text) => println!("ok       {what}: {text}"),
        Err(e) => {
            missing += 1;
            println!("MISSING  {what}: {}\n         fix: {fix}", e.trim());
        }
    };

    let blood = find_blood()
        .and_then(|path| version(path.as_os_str()).map(|v| format!("{v} at {}", path.display())));
    let have_blood = blood.is_ok();
    report(
        "Blood",
        blood,
        "set BLOOD_BIN to blood.exe or add it to PATH; releases: https://github.com/anomalyco/blood/releases",
    );
    let rustc = version("rustc".as_ref());
    let have_rustc = rustc.is_ok();
    report("rustc", rustc, "install Rust from https://rustup.rs");
    if have_rustc {
        let source = dir.join("probe.rs");
        write(&source, "fn main() {}\n")?;
        let built = run::rustc(&source, &dir.join("probe.exe"));
        report(
            "rustc can link",
            built.map(|()| "built a program".into()),
            "install Visual Studio Build Tools with the C++ desktop workload",
        );
    }
    let clang = std::env::var_os("BLOOD_CC").unwrap_or_else(|| "clang".into());
    match version(&clang) {
        Ok(v) => println!("ok       clang: {v}"),
        Err(_) => println!(
            "note     clang is not on PATH; Blood also searches the usual LLVM directories"
        ),
    }
    if have_blood {
        write(
            &package.join("package.blood"),
            &project::package_text("doctor"),
        )?;
        write(
            &package.join("port.blood"),
            "namespace doctor\n\n@export(\"ba_doctor\")\npub fn port(x: u8) -> u8 { x }\n",
        )?;
        let built = project::blood_dll(
            &package,
            "doctor",
            &dir.join("doctor.dll"),
            &dir.join("doctor.h"),
        );
        report(
            "Blood can build a DLL",
            built.map(|()| "built a DLL".into()),
            "install Clang 16+ with lld-link, and Visual Studio Build Tools with a Windows SDK",
        );
    }
    if !cfg!(windows) {
        println!("note     only Windows x64 is supported: the DLL loader is Windows only");
    }
    let _ = fs::remove_dir_all(&dir);
    match missing {
        0 => Ok(()),
        n => Err(format!("{n} required item(s) missing")),
    }
}

fn check_project(project: &Project, out: &str, options: &Options) -> Result<run::Passed, String> {
    let passed = run::check(project, &project.dir.join("build").join(out), options)?;
    println!(
        "check passed: {} inputs gave the same bits, {} skipped, seed {} (any NaN counts as equal to any NaN)",
        passed.compared, passed.skipped, options.seed
    );
    Ok(passed)
}

fn check(name: &str, options: &Options) -> Result<(), String> {
    check_project(&Project::open(name)?, "check", options).map(drop)
}

/// Checks every port again. Reports and wrappers stay as they are: only `gate` may replace them.
fn recheck(options: &Options) -> Result<(), String> {
    let blood = version(find_blood()?.as_os_str())?;
    let mut names = Vec::new();
    for entry in fs::read_dir("blood").map_err(|e| format!("cannot read blood/: {e}"))? {
        let entry = entry.map_err(|e| e.to_string())?;
        if entry.path().join("meta.txt").is_file() {
            names.push(entry.file_name().to_string_lossy().into_owned());
        }
    }
    if names.is_empty() {
        return Err("blood/ holds no ports".into());
    }
    names.sort();
    let mut broken = 0;
    for name in &names {
        println!("== {name}");
        if let Err(e) = check(name, options) {
            broken += 1;
            println!("BROKEN {name}: {e}");
        }
    }
    println!(
        "\n{} of {} ports pass with {blood}",
        names.len() - broken,
        names.len()
    );
    match broken {
        0 => Ok(()),
        n => Err(format!("{n} port(s) broken")),
    }
}

fn print_bench(bench: &Bench) {
    for (side, t) in [("Rust ", &bench.rust), ("Blood", &bench.blood)] {
        println!(
            "{side} median {:.1} ns per call (p10 {:.1}, p90 {:.1})",
            t.median, t.low, t.high
        );
    }
    println!(
        "{}: Blood/Rust median time {:.2} on {} inputs",
        bench.verdict(),
        bench.blood.median / bench.rust.median,
        bench.inputs
    );
}

fn bench(name: &str, options: &Options) -> Result<(), String> {
    let project = Project::open(name)?;
    let mut passed = check_project(&project, "bench", options)?;
    print_bench(&run::bench(&project, &mut passed, options)?);
    Ok(())
}

fn json_string(text: &str) -> String {
    let mut out = String::from("\"");
    for c in text.chars() {
        match c {
            '"' | '\\' => out.extend(['\\', c]),
            c if c < ' ' => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

/// The value of a field in the report this tool wrote.
fn field<'a>(report: &'a str, key: &str) -> Option<&'a str> {
    let line = report
        .lines()
        .find_map(|l| l.trim().strip_prefix(&format!("\"{key}\": ")))?;
    Some(line.trim_end_matches(',').trim_matches('"'))
}

fn gate(name: &str, options: &Options) -> Result<(), String> {
    let project = Project::open(name)?;
    let path = project.dir.join("report.json");
    // An interrupted gate must not leave an old pass behind.
    let _ = fs::remove_file(&path);
    let hashes = project.hashes()?;
    let blood = version(find_blood()?.as_os_str())?;
    let head = format!(
        "{{\n  \"tool\": \"blood-anything {}\",\n  \"blood\": {},\n  \"function\": {},\n  \"function_fnv1a64\": \"{}\",\n  \"original_fnv1a64\": \"{}\",\n  \"port_fnv1a64\": \"{}\",\n  \"seed\": {},\n  \"random_cases\": {},\n",
        env!("CARGO_PKG_VERSION"),
        json_string(&blood),
        json_string(&project.function.name),
        project.function_hash(),
        hashes.original,
        hashes.port,
        options.seed,
        options.cases,
    );
    let outcome = check_project(&project, "gate", options).and_then(|mut passed| {
        let bench = run::bench(&project, &mut passed, options)?;
        Ok((passed, bench))
    });
    let (passed, bench) = match outcome {
        Ok(done) => done,
        Err(reason) => {
            write(
                &path,
                &format!(
                    "{head}  \"passed\": false,\n  \"reason\": {}\n}}\n",
                    json_string(&reason)
                ),
            )?;
            return Err(format!("{reason}\ngate FAILED: see {}", path.display()));
        }
    };
    print_bench(&bench);
    let dll = project.dir.join("build/gate").join(format!("{name}.dll"));
    let dll_hash = hash(&fs::read(&dll).map_err(|e| e.to_string())?);
    write(
        &path,
        &format!(
            "{head}  \"passed\": true,\n  \"compared\": {},\n  \"skipped_original_panicked\": {},\n  \"unsafe_in_port\": false,\n  \"rust_median_ns\": {:.1},\n  \"rust_p10_ns\": {:.1},\n  \"rust_p90_ns\": {:.1},\n  \"blood_median_ns\": {:.1},\n  \"blood_p10_ns\": {:.1},\n  \"blood_p90_ns\": {:.1},\n  \"verdict\": \"{}\",\n  \"dll_fnv1a64\": \"{dll_hash}\"\n}}\n",
            passed.compared,
            passed.skipped,
            bench.rust.median,
            bench.rust.low,
            bench.rust.high,
            bench.blood.median,
            bench.blood.low,
            bench.blood.high,
            bench.verdict(),
        ),
    )?;
    println!("gate passed: {}", path.display());
    Ok(())
}

fn wrap(name: &str) -> Result<(), String> {
    let project = Project::open(name)?;
    let out = project.dir.join(format!("{name}_blood.rs"));
    let refuse = |why: &str| {
        let _ = fs::remove_file(&out);
        Err(format!(
            "wrap refused: {why}. Run `blood-anything gate {name}`"
        ))
    };
    let Ok(report) = fs::read_to_string(project.dir.join("report.json")) else {
        return refuse("there is no gate report");
    };
    if field(&report, "passed") != Some("true") {
        return refuse("the last gate failed");
    }
    // meta.txt picks the function, so the report must be about that one.
    if field(&report, "function") != Some(&project.function.name)
        || field(&report, "function_fnv1a64") != Some(&project.function_hash())
    {
        return refuse("meta.txt or the function it names changed after the gate");
    }
    let hashes = project.hashes()?;
    if field(&report, "original_fnv1a64") != Some(&hashes.original) {
        return refuse("original.rs changed after the gate");
    }
    if field(&report, "port_fnv1a64") != Some(&hashes.port) {
        return refuse("a .blood file changed after the gate");
    }
    project.refuse_forbidden()?;
    let built = project.dir.join("build/gate").join(format!("{name}.dll"));
    let Ok(bytes) = fs::read(&built) else {
        return refuse("the DLL that passed the gate is gone");
    };
    let dll_hash = hash(&bytes);
    if field(&report, "dll_fnv1a64") != Some(&dll_hash) {
        return refuse("the DLL is not the one that passed the gate");
    }
    let dll = publish(&project, &bytes, &dll_hash)?;
    write(
        &out,
        &glue::wrapper(
            &project.function,
            &project::export_name(name),
            &dll.to_string_lossy(),
        ),
    )?;
    println!("wrote {}", out.display());
    if field(&report, "verdict") == Some("keep Rust") {
        println!("note: the gate measured `keep Rust`. The wrapper is not a speed-up.");
    }
    Ok(())
}

/// Stores a passed DLL under its hash, where no later build writes. A wrapper that is
/// already compiled keeps loading the file it was generated with.
fn publish(project: &Project, bytes: &[u8], dll_hash: &str) -> Result<PathBuf, String> {
    let dir = project.dir.join("build/passed");
    let dll = dir.join(format!("{}-{dll_hash}.dll", project.name));
    let fail = |e: std::io::Error| format!("cannot write {}: {e}", dll.display());
    match fs::read(&dll) {
        Ok(old) if old == bytes => {}
        Ok(_) => {
            return Err(format!(
                "{} exists with other content. Delete it and run `wrap` again",
                dll.display()
            ));
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            fs::create_dir_all(&dir).map_err(fail)?;
            // Renamed into place, so a half written DLL never has the final name.
            let partial = dll.with_extension(format!("{}.tmp", std::process::id()));
            fs::write(&partial, bytes).map_err(fail)?;
            fs::rename(&partial, &dll).map_err(fail)?;
        }
        Err(e) => return Err(fail(e)),
    }
    absolute(&dll)
}
