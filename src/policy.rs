//! What a port may not do: touch files, the network, the clock or anything else outside
//! its arguments. Three layers, because none is enough alone:
//!
//! 1. `caps: []` in `package.blood`: Blood refuses host services. It lets `std.os.Libc` through.
//! 2. [`refused_text`]: an allow list over the source, before anything is built.
//! 3. [`refused_import`]: what the built DLL asks Windows for, before it is ever loaded.

/// The only service a port may `provide` or `need`.
const SERVICE: &str = "std.mem.Arena";

/// The parts of `std` a port may name. Time, the OS, randomness, threads and global state
/// are left out: some of them need no service, so `provide` and `needs` do not show them.
const STD: [&str; 30] = [
    "Clone",
    "Copy",
    "Default",
    "Eq",
    "Hash",
    "Malformed",
    "Map",
    "Option",
    "Ord",
    "Ordering",
    "Overflow",
    "Result",
    "Set",
    "Show",
    "Vec",
    "buf",
    "bytes",
    "f32",
    "f64",
    "i16",
    "i32",
    "i64",
    "i8",
    "mem",
    "num",
    "slice",
    "u16",
    "u32",
    "u64",
    "u8",
];

/// `@intrinsic`, `@indirect`, `@c_fn` and the rest are not for ports.
const ATTRIBUTES: [&str; 3] = ["derive", "export", "overflow"];

fn is_word(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

/// The identifier `text` starts with.
fn leading_word(text: &str) -> &str {
    &text[..text.find(|c| !is_word(c)).unwrap_or(text.len())]
}

/// `{ std.mem.Arena }` and nothing else in the braces.
fn only_the_arena(rest: &str) -> bool {
    rest.trim_start()
        .strip_prefix('{')
        .and_then(|r| r.trim_start().strip_prefix(SERVICE))
        .is_some_and(|r| r.trim_start().starts_with('}'))
}

/// `namespace <package>`: in `namespace std.perf`, bare names would reach into `std`.
fn own_namespace(rest: &str, package: &str) -> bool {
    let name = rest.trim_start();
    name.strip_prefix(package)
        .is_some_and(|after| !after.starts_with(is_word) && !after.trim_start().starts_with('.'))
}

/// The first thing in a `.blood` source that a port may not contain: its line and why.
///
/// Comments and strings count too. Blood runs code inside `"${..}"`, and a partial
/// reading of its syntax is what would let a use slip through.
pub fn refused_text(text: &str, package: &str) -> Option<(usize, String)> {
    let mut at = 0;
    while at < text.len() {
        let rest = &text[at..];
        let first = rest.chars().next()?;
        let why = if first == '@' {
            let name = leading_word(&rest[1..]);
            at += 1 + name.len();
            (!ATTRIBUTES.contains(&name)).then(|| format!("the attribute `@{name}`"))
        } else if is_word(first) {
            let word = leading_word(rest);
            // `r#needs` is a variable that happens to have a keyword's name.
            let escaped = text[..at].ends_with("r#");
            at += word.len();
            let after = &text[at..];
            match word {
                "unsafe" | "Unsafe" | "extern" => Some(format!("`{word}`")),
                "needs" | "provide" if !escaped && !only_the_arena(after) => {
                    Some(format!("`{word}` with anything but `{{ {SERVICE} }}`"))
                }
                "namespace" if !escaped && !own_namespace(after, package) => {
                    Some(format!("a namespace other than `{package}`"))
                }
                "std" => {
                    let part = after.strip_prefix('.').map_or("", leading_word);
                    (!STD.contains(&part)).then(|| format!("`std.{part}`"))
                }
                _ => None,
            }
        } else {
            at += first.len_utf8();
            None
        };
        if let Some(why) = why {
            let line = 1 + text[..at].matches('\n').count();
            return Some((line, why));
        }
    }
    None
}

/// What a port DLL built by Blood 0.0.27 imports: the runtime's own needs, plus what
/// arithmetic on slices and floats pulls in. The math library is allowed as a whole.
const IMPORTS: [(&str, &str); 7] = [
    (
        "api-ms-win-core-synch-l1-2-0.dll",
        "WaitOnAddress WakeByAddressAll",
    ),
    ("api-ms-win-crt-environment-l1-1-0.dll", "__p__environ"),
    (
        "api-ms-win-crt-heap-l1-1-0.dll",
        "_aligned_free _aligned_malloc free malloc",
    ),
    (
        "api-ms-win-crt-runtime-l1-1-0.dll",
        "_cexit _configure_narrow_argv _execute_onexit_table _exit _initialize_narrow_environment \
         _initialize_onexit_table _initterm _initterm_e _seh_filter_dll",
    ),
    ("api-ms-win-crt-stdio-l1-1-0.dll", "__stdio_common_vsprintf"),
    ("api-ms-win-crt-string-l1-1-0.dll", "strlen"),
    (
        "vcruntime140.dll",
        "__C_specific_handler __intrinsic_setjmp __std_type_info_destroy_list longjmp memcmp \
         memcpy memmove memset",
    ),
];

const KERNEL: &str = "DisableThreadLibraryCalls FlsAlloc FlsSetValue GetCurrentProcessId \
     GetCurrentThreadId GetCurrentThreadStackLimits GetLastError GetModuleFileNameA \
     GetModuleHandleExA GetStdHandle GetSystemInfo GetSystemTimeAsFileTime InitializeSListHead \
     IsDebuggerPresent IsProcessorFeaturePresent QueryPerformanceCounter RtlCaptureContext \
     RtlCaptureStackBackTrace RtlLookupFunctionEntry RtlVirtualUnwind SetLastError \
     SetThreadStackGuarantee SetUnhandledExceptionFilter UnhandledExceptionFilter VirtualAlloc \
     VirtualFree WriteFile";

fn allowed_import(dll: &str, name: &str) -> bool {
    let listed = |names: &str| names.split_ascii_whitespace().any(|n| n == name);
    dll == "api-ms-win-crt-math-l1-1-0.dll"
        || dll == "kernel32.dll" && listed(KERNEL)
        || IMPORTS.iter().any(|(d, names)| *d == dll && listed(names))
}

/// The first import of a PE32+ image that a port has no business with, as `dll!name`.
/// `Err` means the image could not be read, which is a refusal as well.
pub fn refused_import(image: &[u8]) -> Result<Option<String>, String> {
    walk_imports(image).ok_or_else(|| "cannot read the import table of the DLL".into())
}

fn walk_imports(image: &[u8]) -> Option<Option<String>> {
    let number = |at: usize, size: usize| {
        let mut le = [0; 8];
        le[..size].copy_from_slice(image.get(at..at.checked_add(size)?)?);
        Some(u64::from_le_bytes(le))
    };
    let u16_at = |at| number(at, 2).map(|n| n as usize);
    let u32_at = |at| number(at, 4).map(|n| n as usize);
    let pe = u32_at(0x3c)?;
    let optional = pe + 24;
    if image.get(pe..pe + 4)? != b"PE\0\0" || u16_at(optional)? != 0x20b {
        return None;
    }
    let sections = optional + u16_at(pe + 20)?;
    let count = u16_at(pe + 6)?;
    // Where an address of the loaded image lies in the file.
    let offset = |address: usize| {
        (0..count).find_map(|i| {
            let section = sections + 40 * i;
            let (size, start) = (u32_at(section + 8)?, u32_at(section + 12)?);
            let raw = u32_at(section + 20)?;
            (start..start + size)
                .contains(&address)
                .then(|| address - start + raw)
        })
    };
    let text = |address: usize| {
        let bytes = image.get(offset(address)?..)?;
        let end = bytes.iter().position(|&b| b == 0)?;
        std::str::from_utf8(&bytes[..end]).ok()
    };
    // Data directory 1 is the import table, 13 the delayed one, which Blood does not use.
    let directory = |i: usize| u32_at(optional + 112 + 8 * i);
    if directory(13)? != 0 {
        return None;
    }
    let table = directory(1)?;
    if table == 0 {
        return Some(None);
    }
    let mut entry = offset(table)?;
    loop {
        let name = u32_at(entry + 12)?;
        if name == 0 {
            return Some(None);
        }
        let dll = text(name)?.to_ascii_lowercase();
        let lookup = match u32_at(entry)? {
            0 => u32_at(entry + 16)?,
            lookup => lookup,
        };
        let mut thunk = offset(lookup)?;
        loop {
            let value = number(thunk, 8)?;
            if value == 0 {
                break;
            }
            if value >> 63 != 0 {
                return Some(Some(format!("{dll}!#{}", value & 0xffff)));
            }
            // Two bytes of hint come before the name.
            let symbol = text(value as usize + 2)?;
            if !allowed_import(&dll, symbol) {
                return Some(Some(format!("{dll}!{symbol}")));
            }
            thunk += 8;
        }
        entry += 20;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn allows_the_arena_and_the_pure_parts_of_std() {
        let port = "/// Port.\nnamespace f\n\n@overflow(wrap)\n@export(\"ba_f\")\npub fn port(r#needs: u32) -> u32 needs {\n    std.mem.Arena\n} {\n    provide { std.mem.Arena } { std.num.max(r#needs, std.u32.MAX) }\n}\n";
        assert_eq!(refused_text(port, "f"), None);
    }

    #[test]
    fn names_the_line_of_what_it_refuses() {
        for source in [
            "provide { std.sys.Host } {}",
            "provide { std.mem.Arena, std.os.Libc } {}",
            "provide\n{\n std.os.Libc } {}",
            "fn f() needs { std.os.Libc }",
            "fn f() needs // { std.mem.Arena }\n { X }",
            "std . perf.now_ns()",
            "std.\nperf.now_ns()",
            "std.sys.write_text(a, b)",
            "r#std.perf.now_ns()",
            "namespace std.perf",
            "namespace f .g",
            "namespace fx",
            "@intrinsic(\"now_ns\")",
            "@ indirect fn f()",
            "\"${provide { X } {}}\"",
        ] {
            let text = format!("namespace f\n{source}\n");
            let line = refused_text(&text, "f").unwrap_or_else(|| panic!("allowed: {source}"));
            assert!(line.0 >= 2, "{source}: {line:?}");
        }
    }

    /// The test binary itself opens files, so the check of a DLL's imports must see that.
    #[cfg(windows)]
    #[test]
    fn a_program_that_reaches_the_system_is_refused() {
        let image = std::fs::read(std::env::current_exe().unwrap()).unwrap();
        assert!(refused_import(&image).unwrap().is_some());
        assert!(refused_import(b"MZ").is_err());
    }
}
