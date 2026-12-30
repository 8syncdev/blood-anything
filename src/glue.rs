//! The Rust source this tool writes: the DLL loader, the test harness and the wrapper.

use crate::sig::{Function, Ty};

/// Parameters as the Rust original declares them, and the names of the arguments.
fn rust_params(f: &Function) -> (String, String) {
    let decls: Vec<String> = f
        .params
        .iter()
        .enumerate()
        .map(|(i, p)| format!("p{i}: {}", p.rust()))
        .collect();
    let names: Vec<String> = (0..f.params.len()).map(|i| format!("p{i}")).collect();
    (decls.join(", "), names.join(", "))
}

/// The original function in its own module, so nothing outside it is in scope.
fn original(f: &Function) -> String {
    let (decls, names) = rust_params(f);
    format!(
        "#[allow(warnings)]\nmod original {{\n{}\n\npub fn ba_call({decls}) -> {} {{\n    {}({names})\n}}\n}}\n",
        f.text,
        f.ret.rust(),
        f.name
    )
}

/// `port::load`, shared by the harness and the wrapper so the tested path is the shipped path.
fn loader(f: &Function, export: &str) -> String {
    let abi: Vec<String> = f
        .params
        .iter()
        .map(|p| match p.slice {
            true => format!("*const {}, usize", p.ty.abi()),
            false => p.ty.abi().to_string(),
        })
        .collect();
    format!(
        r#"#[allow(dead_code)]
mod port {{
    use std::ffi::c_char;
    use std::path::Path;

    #[derive(Clone, Copy)]
    pub struct Port {{
        pub call: unsafe extern "C" fn({abi}) -> {ret},
        pub trap_code: unsafe extern "C" fn() -> i32,
        pub trap_msg: unsafe extern "C" fn() -> *const c_char,
    }}

    #[cfg(windows)]
    pub fn load(path: &Path) -> Option<Port> {{
        use std::ffi::c_void;
        use std::os::windows::ffi::OsStrExt;
        #[link(name = "kernel32")]
        unsafe extern "system" {{
            fn LoadLibraryW(name: *const u16) -> *mut c_void;
            fn GetProcAddress(module: *mut c_void, name: *const u8) -> *mut c_void;
        }}
        let wide: Vec<u16> = path.as_os_str().encode_wide().chain([0]).collect();
        // SAFETY: the names are NUL terminated, null results are rejected, and the
        // signatures were checked against the header Blood wrote for this DLL.
        unsafe {{
            let module = LoadLibraryW(wide.as_ptr());
            if module.is_null() {{
                return None;
            }}
            let call = GetProcAddress(module, c"{export}".as_ptr().cast());
            let code = GetProcAddress(module, c"blood_last_trap_code".as_ptr().cast());
            let msg = GetProcAddress(module, c"blood_last_trap_msg".as_ptr().cast());
            if call.is_null() || code.is_null() || msg.is_null() {{
                return None;
            }}
            Some(Port {{
                call: std::mem::transmute(call),
                trap_code: std::mem::transmute(code),
                trap_msg: std::mem::transmute(msg),
            }})
        }}
    }}

    #[cfg(not(windows))]
    pub fn load(_: &Path) -> Option<Port> {{
        None
    }}
}}
"#,
        abi = abi.join(", "),
        ret = f.ret.abi(),
    )
}

/// Arguments for the C ABI, from the Rust values `p0, p1, ..`.
fn abi_args(f: &Function) -> String {
    let args: Vec<String> = f
        .params
        .iter()
        .enumerate()
        .map(|(i, p)| match (p.slice, p.ty) {
            (true, Ty::Isize | Ty::Usize) => {
                format!("p{i}.as_ptr().cast::<{}>(), p{i}.len()", p.ty.abi())
            }
            (true, _) => format!("p{i}.as_ptr(), p{i}.len()"),
            (false, Ty::Isize | Ty::Usize) => format!("p{i} as {}", p.ty.abi()),
            (false, _) => format!("p{i}"),
        })
        .collect();
    args.join(", ")
}

/// The Rust value of what the call returned: `isize` and `usize` cross as 64-bit integers.
fn result(f: &Function) -> String {
    match f.ret {
        Ty::Isize | Ty::Usize => format!("value as {}", f.ret.rust()),
        _ => "value".to_string(),
    }
}

fn decode(ty: Ty, bits: &str) -> String {
    match ty {
        Ty::F32 => format!("f32::from_bits({bits} as u32)"),
        Ty::F64 => format!("f64::from_bits({bits})"),
        Ty::Bool => format!("({bits} != 0)"),
        _ => format!("({bits} as {})", ty.rust()),
    }
}

fn encode(ty: Ty, value: &str) -> String {
    match ty {
        Ty::F32 | Ty::F64 => format!("({value}.to_bits() as u64)"),
        _ => format!("({value} as u64)"),
    }
}

/// A program that reads inputs on stdin and answers for both sides.
pub fn harness(f: &Function, export: &str) -> String {
    let parse: String = f
        .params
        .iter()
        .enumerate()
        .map(|(i, p)| {
            if p.text {
                format!(
                    "    let p{i} = String::from_utf8(list(it.next().unwrap()).map(|x| x as u8).collect()).unwrap();\n"
                )
            } else if p.slice {
                format!(
                    "    let p{i}: Vec<{}> = list(it.next().unwrap()).map(|x| {}).collect();\n",
                    p.ty.rust(),
                    decode(p.ty, "x")
                )
            } else {
                format!(
                    "    let p{i} = {};\n",
                    decode(p.ty, "hex(it.next().unwrap())")
                )
            }
        })
        .collect();
    let types: Vec<String> = f
        .params
        .iter()
        .map(|p| match (p.text, p.slice) {
            (true, _) => "String".to_string(),
            (false, true) => format!("Vec<{}>", p.ty.rust()),
            (false, false) => p.ty.rust().to_string(),
        })
        .collect();
    let names: Vec<String> = (0..f.params.len()).map(|i| format!("p{i}")).collect();
    let borrowed: Vec<String> = f
        .params
        .iter()
        .enumerate()
        .map(|(i, p)| match p.slice {
            true => format!("black_box(&p{i}[..])"),
            false => format!("black_box(*p{i})"),
        })
        .collect();
    let (decls, _) = rust_params(f);
    format!(
        r#"#![allow(unused_parens, clippy::all)]
use std::hint::black_box;
use std::io::{{BufRead, Write}};
use std::time::Instant;

{original}
{loader}
type Case = ({types},);

fn hex(text: &str) -> u64 {{
    u64::from_str_radix(text, 16).unwrap()
}}

fn list(text: &str) -> impl Iterator<Item = u64> + '_ {{
    text.trim_matches(['[', ']']).split(',').filter(|x| !x.is_empty()).map(hex)
}}

fn parse(line: &str) -> Case {{
    let mut it = line.split(' ');
{parse}    ({names},)
}}

fn say(line: String) {{
    let mut out = std::io::stdout().lock();
    let _ = writeln!(out, "\n@ba {{line}}");
    let _ = out.flush();
}}

fn blood(port: port::Port, {decls}) -> {ret} {{
    // SAFETY: the pointers come from live slices and Blood only reads them.
    let value = unsafe {{ (port.call)({abi_args}) }};
    {result}
}}

fn main() {{
    let path = std::env::args_os().nth(1).unwrap();
    let Some(port) = port::load(path.as_ref()) else {{
        return say("E the DLL cannot be loaded".into());
    }};
    std::panic::set_hook(Box::new(|_| {{}}));
    let mut loaded: Vec<Case> = Vec::new();
    for line in std::io::stdin().lock().lines() {{
        let line = line.unwrap();
        let (command, rest) = line.split_once(' ').unwrap();
        match command {{
            "C" => {{
                let ({names},) = parse(rest);
                let result = std::panic::catch_unwind(|| original::ba_call({refs}));
                match result {{
                    Err(panic) => {{
                        let text = panic
                            .downcast_ref::<&str>()
                            .map(|s| s.to_string())
                            .or_else(|| panic.downcast_ref::<String>().cloned())
                            .unwrap_or_default();
                        say(format!("P {{}}", text.replace('\n', " ")));
                    }}
                    Ok(value) => {{
                        say(format!("R {{:x}}", {enc_rust}));
                        let value = blood(port, {refs});
                        // SAFETY: read on the thread that made the call, before the next one.
                        let code = unsafe {{ (port.trap_code)() }};
                        let message = if code == 0 {{
                            String::new()
                        }} else {{
                            // SAFETY: Blood returns a NUL terminated message for this thread.
                            unsafe {{ std::ffi::CStr::from_ptr((port.trap_msg)()) }}
                                .to_string_lossy()
                                .replace('\n', " ")
                        }};
                        say(format!("B {{:x}} {{code}} {{message}}", {enc_rust}));
                    }}
                }}
            }}
            "L" => loaded.push(parse(rest)),
            "T" => {{
                let mut limits = rest.split(',').map(|n| n.parse().unwrap());
                let mut next = || limits.next().unwrap();
                bench(port, &loaded, next(), next(), next());
            }}
            _ => unreachable!(),
        }}
    }}
}}

/// Times one pass over `cases` for each side, alternating which goes first.
fn bench(port: port::Port, cases: &[Case], samples: u64, at_least: u64, budget_ms: u64) {{
    let original: fn({sig}) -> {ret} = black_box(original::ba_call);
    let rust_pass = || {{
        for ({names},) in cases {{
            black_box(original({borrowed}));
        }}
    }};
    let blood_pass = || {{
        for ({names},) in cases {{
            black_box(blood(port, {borrowed}));
            // The wrapper reads this after every call, so it is part of the cost.
            // SAFETY: same thread as the call.
            black_box(unsafe {{ (port.trap_code)() }});
        }}
    }};
    let time = |pass: &dyn Fn(), reps: u32| {{
        let start = Instant::now();
        for _ in 0..reps {{
            pass();
        }}
        start.elapsed().as_nanos() as u64
    }};
    // Each side is repeated on its own until one sample takes 5 ms. A shared count would
    // make the slow side of a lopsided pair run thousands of times too long.
    let calibrate = |pass: &dyn Fn()| {{
        let mut reps = 1;
        while time(pass, reps) < 5_000_000 && reps < 1 << 24 {{
            reps *= 2;
        }}
        reps
    }};
    let (rust_reps, blood_reps) = (calibrate(&rust_pass), calibrate(&blood_pass));
    let (mut rust, mut blood_times) = (Vec::new(), Vec::new());
    let started = Instant::now();
    for i in 0..samples {{
        if i >= at_least && started.elapsed().as_millis() >= u128::from(budget_ms) {{
            break;
        }}
        if i % 2 == 0 {{
            rust.push(time(&rust_pass, rust_reps));
            blood_times.push(time(&blood_pass, blood_reps));
        }} else {{
            blood_times.push(time(&blood_pass, blood_reps));
            rust.push(time(&rust_pass, rust_reps));
        }}
    }}
    let join = |v: &[u64]| v.iter().map(u64::to_string).collect::<Vec<_>>().join(",");
    say(format!(
        "T {{rust_reps}} {{blood_reps}} {{}} {{}}",
        join(&rust),
        join(&blood_times)
    ));
}}
"#,
        original = original(f),
        loader = loader(f, export),
        types = types.join(", "),
        names = names.join(", "),
        ret = f.ret.rust(),
        abi_args = abi_args(f),
        result = result(f),
        refs = f
            .params
            .iter()
            .enumerate()
            .map(|(i, p)| match p.slice {
                true => format!("&p{i}"),
                false => format!("p{i}"),
            })
            .collect::<Vec<_>>()
            .join(", "),
        enc_rust = encode(f.ret, "value"),
        sig = f
            .params
            .iter()
            .map(|p| p.rust())
            .collect::<Vec<_>>()
            .join(", "),
        borrowed = borrowed.join(", "),
    )
}

/// The module `wrap` writes. `dll` is the DLL that passed the gate.
pub fn wrapper(f: &Function, export: &str, dll: &str) -> String {
    let (decls, names) = rust_params(f);
    let name = &f.name;
    let ret = f.ret.rust();
    let result = result(f);
    format!(
        r#"//! Generated by blood-anything from a port that passed its gate. Do not edit.
//!
//! `{name}` calls the Blood DLL and uses the Rust original instead when:
//! - `BLOOD_ANYTHING_OFF=1` is set when the first call is made,
//! - the DLL cannot be loaded (the DLL is found by the absolute path below),
//! - Blood traps inside the call (overflow, bounds check, failed assert): the export
//!   returns zero with a trap code, which is checked after every call. Heap memory the
//!   trapped call still held is leaked.
//!
//! What cannot be caught, because Blood runs in your process: a crash such as a stack
//! overflow or an access violation ends the program, and a hang never returns.
//! A wrong answer is not detected either: the gate only compared the inputs it tried.

{original}
{loader}
const DLL: &str = r"{dll}";

static PORT: std::sync::LazyLock<Option<port::Port>> = std::sync::LazyLock::new(|| {{
    if std::env::var_os("BLOOD_ANYTHING_OFF").is_some_and(|v| v == "1") {{
        return None;
    }}
    port::load(std::path::Path::new(DLL))
}});

/// True when calls go to Blood.
#[allow(dead_code)]
pub fn blood_loaded() -> bool {{
    PORT.is_some()
}}

pub fn {name}({decls}) -> {ret} {{
    if let Some(port) = *PORT {{
        // SAFETY: the pointers come from live slices, Blood only reads them, and the
        // trap code is read on the same thread before any other call.
        let (value, code) = unsafe {{ ((port.call)({abi_args}), (port.trap_code)()) }};
        if code == 0 {{
            return {result};
        }}
    }}
    original::ba_call({names})
}}
"#,
        original = original(f),
        loader = loader(f, export),
        abi_args = abi_args(f),
    )
}
