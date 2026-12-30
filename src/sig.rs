//! Finds one function in a Rust file and reads its signature.

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Ty {
    I8,
    I16,
    I32,
    I64,
    Isize,
    U8,
    U16,
    U32,
    U64,
    Usize,
    F32,
    F64,
    Bool,
}

impl Ty {
    const ALL: [Ty; 13] = [
        Ty::I8,
        Ty::I16,
        Ty::I32,
        Ty::I64,
        Ty::Isize,
        Ty::U8,
        Ty::U16,
        Ty::U32,
        Ty::U64,
        Ty::Usize,
        Ty::F32,
        Ty::F64,
        Ty::Bool,
    ];

    /// (Rust name, Blood name, C header name)
    const fn names(self) -> (&'static str, &'static str, &'static str) {
        match self {
            Ty::I8 => ("i8", "i8", "int8_t"),
            Ty::I16 => ("i16", "i16", "int16_t"),
            Ty::I32 => ("i32", "i32", "int32_t"),
            Ty::I64 => ("i64", "i64", "int64_t"),
            Ty::Isize => ("isize", "i64", "int64_t"),
            Ty::U8 => ("u8", "u8", "uint8_t"),
            Ty::U16 => ("u16", "u16", "uint16_t"),
            Ty::U32 => ("u32", "u32", "uint32_t"),
            Ty::U64 => ("u64", "u64", "uint64_t"),
            Ty::Usize => ("usize", "u64", "uint64_t"),
            Ty::F32 => ("f32", "f32", "float"),
            Ty::F64 => ("f64", "f64", "double"),
            Ty::Bool => ("bool", "bool", "bool"),
        }
    }

    pub fn rust(self) -> &'static str {
        self.names().0
    }

    pub fn blood(self) -> &'static str {
        self.names().1
    }

    pub fn c(self) -> &'static str {
        self.names().2
    }

    /// The type that crosses the C ABI.
    pub fn abi(self) -> &'static str {
        match self {
            Ty::Isize => "i64",
            Ty::Usize => "u64",
            other => other.rust(),
        }
    }

    pub fn is_float(self) -> bool {
        matches!(self, Ty::F32 | Ty::F64)
    }

    pub fn is_signed(self) -> bool {
        matches!(self, Ty::I8 | Ty::I16 | Ty::I32 | Ty::I64 | Ty::Isize)
    }

    pub fn bits(self) -> u32 {
        match self {
            Ty::Bool => 1,
            Ty::I8 | Ty::U8 => 8,
            Ty::I16 | Ty::U16 => 16,
            Ty::I32 | Ty::U32 | Ty::F32 => 32,
            _ => 64,
        }
    }

    fn parse(text: &str) -> Option<Ty> {
        Ty::ALL.into_iter().find(|t| t.rust() == text)
    }
}

#[derive(Debug, PartialEq)]
pub struct Param {
    pub name: String,
    pub ty: Ty,
    pub slice: bool,
}

#[derive(Debug)]
pub struct Function {
    pub name: String,
    pub params: Vec<Param>,
    pub ret: Ty,
    /// From the `fn` keyword to the closing brace.
    pub text: String,
}

/// Blanks comments and string/char contents, keeping every byte offset.
fn mask(src: &str) -> Vec<u8> {
    let s = src.as_bytes();
    let mut out = s.to_vec();
    let ident = |c: u8| c == b'_' || c.is_ascii_alphanumeric();
    let mut i = 0;
    while i < s.len() {
        let start = i;
        let rest = &s[i..];
        if rest.starts_with(b"//") {
            while i < s.len() && s[i] != b'\n' {
                i += 1;
            }
        } else if rest.starts_with(b"/*") {
            let mut depth = 0;
            while i < s.len() {
                if s[i..].starts_with(b"/*") {
                    depth += 1;
                    i += 2;
                } else if s[i..].starts_with(b"*/") {
                    depth -= 1;
                    i += 2;
                    if depth == 0 {
                        break;
                    }
                } else {
                    i += 1;
                }
            }
        } else if s[i] == b'r'
            && (i == 0 || !ident(s[i - 1]) || s[i - 1] == b'b' || s[i - 1] == b'c')
            && rest[1..]
                .iter()
                .find(|&&c| c != b'#')
                .is_some_and(|&c| c == b'"')
        {
            let hashes = rest[1..].iter().take_while(|&&c| c == b'#').count();
            let mut close = vec![b'"'];
            close.resize(1 + hashes, b'#');
            i += 2 + hashes;
            while i < s.len() && !s[i..].starts_with(&close) {
                i += 1;
            }
            i = (i + close.len()).min(s.len());
        } else if s[i] == b'"' {
            i += 1;
            while i < s.len() && s[i] != b'"' {
                i += if s[i] == b'\\' { 2 } else { 1 };
            }
            i = (i + 1).min(s.len());
        } else if s[i] == b'\'' {
            // A char literal closes with a quote; a lifetime does not.
            let len = if rest.get(1) == Some(&b'\\') {
                rest.iter().skip(3).position(|&c| c == b'\'').map(|p| p + 4)
            } else {
                src.get(i + 1..)
                    .and_then(|t| t.chars().next())
                    .map(char::len_utf8)
                    .filter(|&n| rest.get(1 + n) == Some(&b'\''))
                    .map(|n| n + 2)
            };
            i += len.unwrap_or(1);
            if len.is_none() {
                continue;
            }
        } else {
            i += 1;
            continue;
        }
        for b in &mut out[start..i.min(s.len())] {
            if *b != b'\n' {
                *b = b' ';
            }
        }
    }
    out
}

/// Words and single punctuation marks with their byte offsets.
fn tokens(masked: &[u8]) -> Vec<(usize, &[u8])> {
    let ident = |c: u8| c == b'_' || c.is_ascii_alphanumeric() || c >= 0x80;
    let mut out = Vec::new();
    let mut i = 0;
    while i < masked.len() {
        let start = i;
        if ident(masked[i]) {
            while i < masked.len() && ident(masked[i]) {
                i += 1;
            }
        } else if masked[i].is_ascii_whitespace() {
            i += 1;
            continue;
        } else {
            i += 1;
        }
        out.push((start, &masked[start..i]));
    }
    out
}

/// Reads the top-level function `name`. Anything outside the supported shapes is an error.
pub fn find(src: &str, name: &str) -> Result<Function, String> {
    let masked = mask(src);
    let toks = tokens(&masked);
    let mut depth = 0i32;
    let mut found = Vec::new();
    for (k, (_, t)) in toks.iter().enumerate() {
        match *t {
            b"{" => depth += 1,
            b"}" => depth -= 1,
            b"fn" if depth == 0 && toks.get(k + 1).is_some_and(|n| n.1 == name.as_bytes()) => {
                found.push(k)
            }
            _ => {}
        }
    }
    let k = match found[..] {
        [k] => k,
        [] => {
            return Err(format!(
                "no top-level `fn {name}` found (methods and functions inside `mod` or `impl` are not supported)"
            ));
        }
        _ => return Err(format!("more than one top-level `fn {name}`")),
    };
    for (_, t) in toks[..k].iter().rev().take(4) {
        match *t {
            b"async" | b"unsafe" => {
                return Err(format!(
                    "`{}` functions are not supported",
                    String::from_utf8_lossy(t)
                ));
            }
            b";" | b"}" | b"]" => break,
            _ => {}
        }
    }
    let punct = |i: usize, p: &[u8]| toks.get(i).is_some_and(|t| t.1 == p);
    if punct(k + 2, b"<") {
        return Err("generic functions and lifetime parameters are not supported".into());
    }
    if !punct(k + 2, b"(") {
        return Err("cannot read the parameter list".into());
    }
    let mut parens = 0;
    let mut close = None;
    for (i, (_, t)) in toks.iter().enumerate().skip(k + 2) {
        match *t {
            b"(" => parens += 1,
            b")" => {
                parens -= 1;
                if parens == 0 {
                    close = Some(i);
                    break;
                }
            }
            _ => {}
        }
    }
    let close = close.ok_or("unclosed parameter list")?;
    let open_body = (close..toks.len())
        .find(|&i| toks[i].1 == b"{")
        .ok_or("the function has no body")?;
    let text_of = |from: usize, to: usize| {
        String::from_utf8_lossy(&masked[from..to])
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ")
    };

    let mut params = Vec::new();
    for raw in text_of(toks[k + 2].0 + 1, toks[close].0).split(',') {
        let raw = raw.trim();
        if raw.is_empty() {
            continue;
        }
        let Some((pattern, ty)) = raw.split_once(':') else {
            return Err(format!(
                "parameter `{raw}` is not supported (`self` and patterns are refused)"
            ));
        };
        let pattern = pattern.trim();
        let pname = pattern.strip_prefix("mut ").unwrap_or(pattern);
        if pname.is_empty()
            || pname == "_"
            || !pname
                .bytes()
                .all(|c| c == b'_' || c.is_ascii_alphanumeric())
        {
            return Err(format!(
                "parameter pattern `{pattern}` is not supported, use a plain name"
            ));
        }
        let compact: String = ty.split_whitespace().collect();
        let (inner, slice) = match compact.strip_prefix("&[").and_then(|t| t.strip_suffix(']')) {
            Some(inner) => (inner, true),
            None => (compact.as_str(), false),
        };
        let ty = Ty::parse(inner).ok_or_else(|| {
            format!(
                "parameter `{pname}` has unsupported type `{}` (supported: integers, floats, bool, `&[T]` of those)",
                ty.trim()
            )
        })?;
        params.push(Param {
            name: pname.to_string(),
            ty,
            slice,
        });
    }
    if params.is_empty() {
        return Err("a function with no parameters has no inputs to compare".into());
    }

    let tail = text_of(toks[close].0 + 1, toks[open_body].0);
    let Some(ret) = tail.strip_prefix("->") else {
        return Err("the function must return a scalar, and `where` clauses are refused".into());
    };
    let ret = Ty::parse(ret.trim()).ok_or_else(|| {
        format!(
            "unsupported return type `{}` (only integer, float and bool scalars)",
            ret.trim()
        )
    })?;

    let mut braces = 0;
    let end = toks[open_body..]
        .iter()
        .find(|(_, t)| {
            match *t {
                b"{" => braces += 1,
                b"}" => braces -= 1,
                _ => {}
            }
            braces == 0
        })
        .ok_or("unclosed function body")?
        .0;
    Ok(Function {
        name: name.to_string(),
        params,
        ret,
        text: src[toks[k].0..=end].to_string(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_signature_past_comments_strings_and_lifetimes() {
        let src = r####"
            // fn pick(x: String) {}
            const S: &str = r#"fn pick() { "#;
            mod other { fn pick() {} }
            fn f<'a>(s: &'a str) -> char { '{' }
            pub(crate) fn pick(mut xs: & [ i16 ], /* n: */ n: usize,) -> u64 {
                let _ = ('}', '\'', "}"); 0
            }
        "####;
        let f = find(src, "pick").unwrap();
        assert_eq!(f.params.len(), 2);
        assert!(f.params[0].slice && f.params[0].ty == Ty::I16);
        assert_eq!((f.params[1].ty, f.ret), (Ty::Usize, Ty::U64));
        assert!(f.text.starts_with("fn pick(") && f.text.ends_with("0\n            }"));
    }

    #[test]
    fn refuses_what_it_does_not_support() {
        for src in [
            "fn f<T>(x: T) -> u8 {0}",
            "fn f(x: &str) -> u8 {0}",
            "fn f(x: &mut [u8]) -> u8 {0}",
            "fn f(x: Vec<u8>) -> u8 {0}",
            "fn f(x: u128) -> u8 {0}",
            "fn f(x: u8) -> (u8, u8) {(0,0)}",
            "fn f(x: u8) {}",
            "fn f() -> u8 {0}",
            "unsafe fn f(x: u8) -> u8 {0}",
            "async fn f(x: u8) -> u8 {0}",
            "impl A { fn f(self) -> u8 {0} }",
            "fn f((a, b): (u8, u8)) -> u8 {0}",
        ] {
            assert!(find(src, "f").is_err(), "accepted: {src}");
        }
    }
}
