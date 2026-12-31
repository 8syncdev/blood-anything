//! Builds both sides and compares them in a child process.

use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc::{Receiver, RecvTimeoutError, channel};
use std::time::Duration;

use crate::cases::{self, Arg, Rng};
use crate::glue;
use crate::project::{Project, tool_output};
use crate::sig::{self, Function, Param, Ty};

pub struct Options {
    pub seed: u64,
    pub cases: u64,
    pub timeout: Duration,
}

impl Default for Options {
    fn default() -> Self {
        Options {
            seed: 1,
            cases: 2000,
            timeout: Duration::from_millis(2000),
        }
    }
}

/// How the port failed on one input.
#[derive(Debug)]
pub enum Failure {
    Differs {
        rust: Arg,
        blood: Arg,
    },
    Trap {
        rust: Arg,
        code: i64,
        message: String,
    },
    Crash(String),
    Hang,
}

impl Failure {
    fn same_kind(&self, other: &Failure) -> bool {
        match (self, other) {
            (Failure::Trap { code: a, .. }, Failure::Trap { code: b, .. }) => a == b,
            _ => std::mem::discriminant(self) == std::mem::discriminant(other),
        }
    }
}

enum Outcome {
    Same,
    OriginalPanicked(String),
    Failed(Failure),
}

struct Harness {
    program: PathBuf,
    dll: PathBuf,
    running: Option<(Child, ChildStdin, Receiver<String>)>,
}

impl Drop for Harness {
    fn drop(&mut self) {
        self.stop();
    }
}

impl Harness {
    fn stop(&mut self) -> String {
        let Some((mut child, stdin, _)) = self.running.take() else {
            return String::new();
        };
        drop(stdin);
        let _ = child.kill();
        child.wait().map(|s| s.to_string()).unwrap_or_default()
    }

    fn start(&mut self) -> Result<(), String> {
        if self.running.is_some() {
            return Ok(());
        }
        let mut child = Command::new(&self.program)
            .arg(&self.dll)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|e| format!("cannot start the harness: {e}"))?;
        let stdin = child.stdin.take().expect("piped");
        let stdout = child.stdout.take().expect("piped");
        let (send, receive) = channel();
        std::thread::spawn(move || {
            for line in BufReader::new(stdout).split(b'\n') {
                let Ok(line) = line else { break };
                // Anything the port prints itself is ignored.
                if let Some(reply) = String::from_utf8_lossy(&line).strip_prefix("@ba ")
                    && send.send(reply.trim_end().to_string()).is_err()
                {
                    break;
                }
            }
        });
        self.running = Some((child, stdin, receive));
        Ok(())
    }

    fn send(&mut self, command: char, case: &[Arg]) -> Result<(), String> {
        self.start()?;
        let mut line = String::from(command);
        for arg in case {
            line.push(' ');
            match arg {
                Arg::One(v) => line.push_str(&format!("{v:x}")),
                Arg::Many(v) => {
                    let items: Vec<String> = v.iter().map(|v| format!("{v:x}")).collect();
                    line.push_str(&format!("[{}]", items.join(",")));
                }
            }
        }
        self.write(&line)
    }

    fn write(&mut self, line: &str) -> Result<(), String> {
        let (_, stdin, _) = self.running.as_mut().expect("started");
        writeln!(stdin, "{line}")
            .and_then(|()| stdin.flush())
            .map_err(|e| format!("cannot write to the harness: {e}"))
    }

    /// `Err(None)` is a timeout, `Err(Some(status))` is a dead child.
    fn receive(&mut self, timeout: Duration) -> Result<String, Option<String>> {
        let (_, _, receive) = self.running.as_ref().expect("started");
        match receive.recv_timeout(timeout) {
            Ok(line) => Ok(line),
            Err(RecvTimeoutError::Timeout) => {
                self.stop();
                Err(None)
            }
            Err(RecvTimeoutError::Disconnected) => {
                // The pipe closed, so the process is ending: wait before `kill` can touch its status.
                let status = match self.running.take() {
                    Some((mut child, ..)) => {
                        child.wait().map(|s| s.to_string()).unwrap_or_default()
                    }
                    None => String::new(),
                };
                Err(Some(status))
            }
        }
    }

    fn run(&mut self, ret: &Param, case: &[Arg], timeout: Duration) -> Result<Outcome, String> {
        self.send('C', case)?;
        let wait = timeout.max(Duration::from_secs(10));
        let first = self
            .receive(wait)
            .map_err(|e| match e {
                None => format!(
                    "the Rust original did not return within {} s. The port is not at fault; if the original is only slow, raise --timeout-ms (milliseconds per input, above {})",
                    wait.as_secs(),
                    wait.as_millis()
                ),
                Some(status) => format!("the Rust original crashed the harness ({status})"),
            })?;
        if let Some(panic) = first.strip_prefix('P') {
            return Ok(Outcome::OriginalPanicked(panic.trim().to_string()));
        }
        let rust = first
            .strip_prefix("R ")
            .and_then(read_value)
            .ok_or_else(|| format!("unexpected harness reply: {first}"))?;
        let second = match self.receive(timeout) {
            Ok(line) => line,
            Err(None) => return Ok(Outcome::Failed(Failure::Hang)),
            Err(Some(status)) => return Ok(Outcome::Failed(Failure::Crash(status))),
        };
        let mut parts = second.splitn(4, ' ').skip(1);
        let blood = parts.next().and_then(read_value);
        let code = parts.next().and_then(|v| v.parse::<i64>().ok());
        let (Some(blood), Some(code)) = (blood, code) else {
            return Err(format!("unexpected harness reply: {second}"));
        };
        if code != 0 {
            let message = parts.next().unwrap_or("").to_string();
            return Ok(Outcome::Failed(Failure::Trap {
                rust,
                code,
                message,
            }));
        }
        Ok(if equal(ret.ty, &rust, &blood) {
            Outcome::Same
        } else {
            Outcome::Failed(Failure::Differs { rust, blood })
        })
    }
}

/// Bit for bit, except that every NaN equals every NaN.
fn equal(ty: Ty, a: &Arg, b: &Arg) -> bool {
    let same = |a: u64, b: u64| {
        a == b
            || match ty {
                Ty::F32 => f32::from_bits(a as u32).is_nan() && f32::from_bits(b as u32).is_nan(),
                Ty::F64 => f64::from_bits(a).is_nan() && f64::from_bits(b).is_nan(),
                _ => false,
            }
    };
    match (a, b) {
        (Arg::One(a), Arg::One(b)) => same(*a, *b),
        (Arg::Many(a), Arg::Many(b)) => {
            a.len() == b.len() && a.iter().zip(b).all(|(&a, &b)| same(a, b))
        }
        _ => false,
    }
}

/// `1f`, or `[1,1f]` for a list.
fn read_value(text: &str) -> Option<Arg> {
    let number = |v: &str| u64::from_str_radix(v, 16).ok();
    let Some(list) = text.strip_prefix('[') else {
        return number(text).map(Arg::One);
    };
    let list = list.strip_suffix(']')?.split(',').filter(|v| !v.is_empty());
    list.map(number).collect::<Option<_>>().map(Arg::Many)
}

fn show_value(ty: Ty, bits: u64) -> String {
    match ty {
        Ty::Bool => (bits != 0).to_string(),
        Ty::F32 => format!("{:?} (bits {bits:#010x})", f32::from_bits(bits as u32)),
        Ty::F64 => format!("{:?} (bits {bits:#018x})", f64::from_bits(bits)),
        t if t.is_signed() => (bits as i64).to_string(),
        _ => bits.to_string(),
    }
}

/// A value in full, or the start of a long one with its size.
fn show(p: &Param, value: &Arg) -> String {
    match value {
        Arg::One(v) => show_value(p.ty, *v),
        Arg::Many(v) if p.text => {
            let bytes: Vec<u8> = v.iter().map(|&b| b as u8).collect();
            // A port can return bytes that are not UTF-8.
            let Ok(text) = String::from_utf8(bytes) else {
                return format!("{} bytes that are not UTF-8", v.len());
            };
            let shown: String = text.chars().take(80).collect();
            let more = if shown.len() < text.len() { ".." } else { "" };
            format!("{shown:?}{more} ({} bytes)", v.len())
        }
        Arg::Many(v) => {
            let shown: Vec<String> = v.iter().take(32).map(|&v| show_value(p.ty, v)).collect();
            let more = if v.len() > 32 { ", .." } else { "" };
            format!("[{}{more}] (length {})", shown.join(", "), v.len())
        }
    }
}

fn show_input(f: &Function, case: &[Arg]) -> String {
    f.params
        .iter()
        .zip(case)
        .map(|(p, a)| format!("  {} = {}\n", p.name, show(p, a)))
        .collect()
}

/// The size of an input: slice lengths and scalar values.
fn shape(f: &Function, case: &[Arg]) -> String {
    let parts: Vec<String> = f
        .params
        .iter()
        .zip(case)
        .map(|(p, a)| match a {
            Arg::One(v) => format!("{} = {}", p.name, show_value(p.ty, *v)),
            Arg::Many(v) if p.text => format!("{}: {} bytes", p.name, v.len()),
            Arg::Many(v) => format!("{}: {} elements", p.name, v.len()),
        })
        .collect();
    parts.join(", ")
}

/// Builds the DLL and the harness into `out`.
fn build(project: &Project, out: &Path) -> Result<Harness, String> {
    let dll = project.build_dll(out)?;
    let program = out.join(format!("harness{}", std::env::consts::EXE_SUFFIX));
    project.build_harness(out, &program)?;
    Ok(Harness {
        program,
        dll,
        running: None,
    })
}

pub struct Passed {
    pub compared: u64,
    pub skipped: u64,
    harness: Harness,
}

/// Compares the two sides. `Err` is a refusal and carries the whole explanation.
pub fn check(project: &Project, out: &Path, options: &Options) -> Result<Passed, String> {
    let f = &project.function;
    let mut harness = build(project, out)?;
    let mut rng = Rng(options.seed);
    let literals = sig::literals(&f.text);
    let edges = cases::edge_inputs(&f.params, &literals, &mut rng);
    let edge_count = edges.len();
    let random_count = if f.params.is_empty() {
        0
    } else {
        options.cases
    };
    let long_from = edge_count + random_count as usize;
    let inputs = edges
        .into_iter()
        .chain((0..random_count).map(|_| cases::random_input(&f.params, &literals, &mut rng)))
        .chain(cases::long_inputs(&f.params, &literals, options.seed));
    let (mut compared, mut skipped, mut example) = (0, 0, None);
    for (index, case) in inputs.enumerate() {
        let (kind, timeout) = if index < edge_count {
            ("edge", options.timeout)
        } else if index < long_from {
            ("random", options.timeout)
        } else {
            ("long", options.timeout.max(LONG_TIMEOUT))
        };
        let outcome = harness.run(&f.ret, &case, timeout).map_err(|e| {
            format!(
                "{e}\non {kind} input #{index} ({}), seed {}",
                shape(f, &case),
                options.seed
            )
        })?;
        match outcome {
            Outcome::Same => compared += 1,
            Outcome::OriginalPanicked(message) => {
                skipped += 1;
                example.get_or_insert_with(|| (message, show_input(f, &case)));
            }
            Outcome::Failed(failure) => {
                let limits = Options {
                    timeout,
                    ..*options
                };
                let (case, failure) = shrink(&mut harness, f, case, failure, &limits)?;
                return Err(format!(
                    "{}\nfound on {kind} input #{index}, seed {}; shrunk to:\n{}rerun: blood-anything check {} --seed {} --cases {}",
                    describe(&f.ret, &failure, &limits),
                    options.seed,
                    show_input(f, &case),
                    project.name,
                    options.seed,
                    options.cases,
                ));
            }
        }
    }
    if let Some((message, input)) = example {
        println!(
            "original panicked on {skipped} inputs, skipped: the port is NOT tested there.\nfirst: {message}\n{input}"
        );
    }
    if compared == 0 {
        return Err("nothing was compared: the original panicked on every input".into());
    }
    Ok(Passed {
        compared,
        skipped,
        harness,
    })
}

fn describe(ret: &Param, failure: &Failure, options: &Options) -> String {
    match failure {
        Failure::Differs { rust, blood } => format!(
            "MISMATCH: Rust returned {}, Blood returned {}",
            show(ret, rust),
            show(ret, blood)
        ),
        Failure::Trap {
            rust,
            code,
            message,
        } if *code == i64::from(glue::WRONG_LENGTH) => {
            format!(
                "WRONG LENGTH: Rust returned {}, Blood {message}",
                show(ret, rust)
            )
        }
        Failure::Trap {
            rust,
            code,
            message,
        } => format!(
            "TRAP: Rust returned {}, Blood trapped (code {code}: {message})",
            show(ret, rust)
        ),
        Failure::Crash(status) => format!("CRASH: the process died inside Blood ({status})"),
        Failure::Hang => format!(
            "HANG: Blood did not return within {} ms",
            options.timeout.as_millis()
        ),
    }
}

/// Keeps taking the first smaller input that fails the same way.
fn shrink(
    harness: &mut Harness,
    f: &Function,
    mut case: Vec<Arg>,
    mut failure: Failure,
    options: &Options,
) -> Result<(Vec<Arg>, Failure), String> {
    let values: usize = case
        .iter()
        .map(|a| match a {
            Arg::Many(v) => v.len(),
            Arg::One(_) => 1,
        })
        .sum();
    // Every hang costs a full timeout, and every run of a long input costs a lot too.
    let mut attempts = if matches!(failure, Failure::Hang) {
        20
    } else if values > 10_000 {
        100
    } else {
        1000
    };
    loop {
        let mut smaller = None;
        for candidate in cases::simpler(&f.params, &case) {
            if attempts == 0 {
                break;
            }
            attempts -= 1;
            if let Outcome::Failed(next) = harness.run(&f.ret, &candidate, options.timeout)?
                && next.same_kind(&failure)
            {
                smaller = Some((candidate, next));
                break;
            }
        }
        let Some(found) = smaller else { break };
        (case, failure) = found;
    }
    Ok((case, failure))
}

pub struct Times {
    pub median: f64,
    pub low: f64,
    pub high: f64,
}

impl Times {
    fn of(mut v: Vec<f64>) -> Times {
        v.sort_by(f64::total_cmp);
        Times {
            median: v[v.len() / 2],
            low: v[v.len() / 10],
            high: v[v.len() * 9 / 10],
        }
    }
}

/// Nanoseconds per call.
pub struct Bench {
    pub rust: Times,
    pub blood: Times,
    pub inputs: usize,
}

impl Bench {
    /// Blood counts as faster only when the spreads do not overlap and it wins by 5% or more.
    pub fn verdict(&self) -> &'static str {
        if self.blood.high < self.rust.low && self.blood.median < self.rust.median * 0.95 {
            "Blood is faster"
        } else {
            "keep Rust"
        }
    }
}

const SAMPLES: usize = 31;

/// Sampling stops after this long, with at least `MIN_SAMPLES` of each side.
const TIMING_BUDGET: Duration = Duration::from_secs(30);
const MIN_SAMPLES: usize = 5;

/// A pass so slow that even `MIN_SAMPLES` take longer than this is not worth waiting for.
const TIMING_LIMIT: Duration = Duration::from_secs(600);

/// The least time one long input gets: it is far more work than a random one.
const LONG_TIMEOUT: Duration = Duration::from_secs(30);

/// Larger, ordinary inputs: long slices, and scalars that do some work with them.
fn bench_inputs(f: &Function, seed: u64) -> Vec<Vec<Arg>> {
    if f.params.is_empty() {
        return vec![Vec::new()];
    }
    let mut rng = Rng(seed);
    let slices = f.params.iter().any(|p| p.slice);
    (0..if slices { 4 } else { 256 })
        .map(|i| {
            let len: u64 = if i % 2 == 0 { 4096 } else { 65536 };
            f.params
                .iter()
                .map(|p| {
                    let mut value = || {
                        let r = rng.next() % 2001;
                        if p.ty.is_float() {
                            cases::from_f64(p.ty, r as f64 / 1000.0 - 1.0)
                        } else if p.ty == Ty::Bool {
                            r & 1
                        } else {
                            let max = u64::MAX >> (64 - p.ty.bits() + p.ty.is_signed() as u32);
                            let v = (r % 201).min(max);
                            if p.ty.is_signed() {
                                (v as i64 - 100).max(-(max as i64)) as u64
                            } else {
                                v
                            }
                        }
                    };
                    if p.text {
                        cases::prose(len as usize)
                    } else if p.slice {
                        Arg::Many((0..len).map(|_| value()).collect())
                    } else if slices && !p.ty.is_float() && p.ty != Ty::Bool {
                        let max = u64::MAX >> (64 - p.ty.bits() + p.ty.is_signed() as u32);
                        Arg::One((len / 16).min(max))
                    } else {
                        Arg::One(value())
                    }
                })
                .collect()
        })
        .collect()
}

/// Times both sides of a port that has just passed `check`.
pub fn bench(project: &Project, passed: &mut Passed, options: &Options) -> Result<Bench, String> {
    let f = &project.function;
    let harness = &mut passed.harness;
    let mut kept = Vec::new();
    for case in bench_inputs(f, options.seed) {
        let outcome = harness
            .run(&f.ret, &case, options.timeout.max(LONG_TIMEOUT))
            .map_err(|e| {
                format!(
                    "{e}\non a benchmark input ({}), seed {}",
                    shape(f, &case),
                    options.seed
                )
            })?;
        match outcome {
            Outcome::Same => kept.push(case),
            Outcome::OriginalPanicked(_) => {}
            Outcome::Failed(failure) => {
                return Err(format!(
                    "{}\nfound on a benchmark input, seed {}:\n{}",
                    describe(&f.ret, &failure, options),
                    options.seed,
                    show_input(f, &case)
                ));
            }
        }
    }
    if kept.is_empty() {
        return Err("no benchmark input the original accepts: nothing to time".into());
    }
    for case in &kept {
        harness.send('L', case)?;
    }
    println!(
        "timing both sides on {} inputs: up to {SAMPLES} samples each, fewer after {} s",
        kept.len(),
        TIMING_BUDGET.as_secs()
    );
    harness.write(&format!(
        "T {SAMPLES},{MIN_SAMPLES},{}",
        TIMING_BUDGET.as_millis()
    ))?;
    let reply = harness.receive(TIMING_LIMIT).map_err(|e| match e {
        None => format!(
            "the timing did not finish within {} s: these inputs are too slow to time",
            TIMING_LIMIT.as_secs()
        ),
        Some(status) => format!("the process died while timing ({status})"),
    })?;
    let mut parts = reply.split(' ').skip(1);
    let mut calls = || {
        parts
            .next()
            .and_then(|v| v.parse::<f64>().ok())
            .map(|reps| reps * kept.len() as f64)
            .ok_or_else(|| format!("unexpected harness reply: {reply}"))
    };
    let (rust_calls, blood_calls) = (calls()?, calls()?);
    let mut times = |calls: f64| {
        Times::of(
            parts
                .next()
                .unwrap_or("0")
                .split(',')
                .map(|v| v.parse::<f64>().unwrap_or(0.0) / calls)
                .collect(),
        )
    };
    let (rust, blood) = (times(rust_calls), times(blood_calls));
    Ok(Bench {
        rust,
        blood,
        inputs: kept.len(),
    })
}

/// Compiles the harness with the release defaults Rust users ship: no overflow checks.
pub fn rustc(source: &Path, program: &Path) -> Result<(), String> {
    let mut command = Command::new("rustc");
    command
        .args(["--edition", "2024", "--crate-name", "harness"])
        .args(["-C", "opt-level=3", "-C", "overflow-checks=off"])
        .args(["-C", "debug-assertions=off"]);
    // Blood targets x86-64-v3 by default, so Rust gets the same CPU level.
    if cfg!(target_arch = "x86_64") {
        command.args(["-C", "target-cpu=x86-64-v3"]);
    }
    command.arg("-o").arg(program).arg(source);
    tool_output(&mut command).map(drop).map_err(|e| {
        format!("rustc refused the original. It may use only `std` and items at the top level of its own file.\n{e}")
    })
}
