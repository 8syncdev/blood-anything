//! Finds one function in a Rust file and reads its signature.

use std::ops::Range;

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
    /// `&str`: a slice of `u8` that always holds UTF-8.
    pub text: bool,
}

impl Param {
    /// The type that owns the value: what a function returns.
    pub fn owned(&self) -> String {
        match (self.text, self.slice) {
            (true, _) => "String".into(),
            (false, true) => format!("Vec<{}>", self.ty.rust()),
            (false, false) => self.ty.rust().into(),
        }
    }

    /// The type as the Rust original declares it.
    pub fn rust(&self) -> String {
        match (self.text, self.slice) {
            (true, _) => "&str".into(),
            (false, true) => format!("&[{}]", self.ty.rust()),
            (false, false) => self.ty.rust().into(),
        }
    }
}

#[derive(Debug)]
pub struct Function {
    pub name: String,
    pub params: Vec<Param>,
    /// What it returns. A `String` or `Vec` leaves the port through one more parameter,
    /// and this is its name there.
    pub ret: Param,
    /// The function from its `fn` keyword, and the items of the file it needs, in file order.
    pub text: String,
    /// How many items it needs, imports not counted.
    pub helpers: usize,
    /// Length of the function alone.
    pub lines: usize,
}

impl Function {
    /// `name(a: u8, b: &[i16]) -> u32`
    pub fn signature(&self) -> String {
        let params: Vec<String> = self
            .params
            .iter()
            .map(|p| format!("{}: {}", p.name, p.rust()))
            .collect();
        format!(
            "{}({}) -> {}",
            self.name,
            params.join(", "),
            self.ret.owned()
        )
    }
}

/// Blanks comments and string/char contents, keeping every byte offset.
pub fn mask(src: &str) -> Vec<u8> {
    let mut out = src.as_bytes().to_vec();
    for span in opaque(src) {
        for b in &mut out[span] {
            if *b != b'\n' {
                *b = b' ';
            }
        }
    }
    out
}

/// Where the comments, strings and char literals are, without the `b` or `c` before a quote.
fn opaque(src: &str) -> Vec<Range<usize>> {
    let s = src.as_bytes();
    let mut out = Vec::new();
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
        out.push(start..i.min(s.len()));
    }
    out
}

/// What a function compares its input with: the literals in its text.
#[derive(Debug, Default, PartialEq)]
pub struct Literals {
    /// Strings and chars, as the bytes they stand for.
    pub words: Vec<Vec<u8>>,
    /// Numbers, and the code points of chars, as an integer (0 for a fraction) and as a float.
    pub numbers: Vec<(u64, f64)>,
}

pub fn literals(src: &str) -> Literals {
    let mut out = Literals::default();
    for span in opaque(src) {
        let literal = &src[span];
        if literal.starts_with('/') {
            continue;
        }
        let word = match literal.strip_prefix('r') {
            Some(raw) => {
                let quote = raw.bytes().take_while(|&c| c == b'#').count() + 1;
                raw.as_bytes()[quote..raw.len() - quote].into()
            }
            None => unescape(&literal[1..literal.len() - 1]),
        };
        if literal.starts_with('\'') {
            let code = match (std::str::from_utf8(&word), word.first()) {
                (Ok(c), _) => c.chars().next().map(u32::from),
                (Err(_), byte) => byte.map(|&b| b.into()),
            };
            let code = code.unwrap_or(0);
            out.numbers.push((code.into(), code.into()));
        }
        if !word.is_empty() && !out.words.contains(&word) {
            out.words.push(word);
        }
    }
    let masked = mask(src);
    for word in byte_arrays(src, &masked) {
        if !out.words.contains(&word) {
            out.words.push(word);
        }
    }
    let mut from = 0;
    for (start, token) in tokens(&masked) {
        if start < from || !token[0].is_ascii_digit() {
            continue;
        }
        let word_end = |mut at: usize| {
            while masked
                .get(at)
                .is_some_and(|&c| c == b'_' || c.is_ascii_alphanumeric())
            {
                at += 1;
            }
            at
        };
        let radix = matches!(token.get(1), Some(b'x' | b'o' | b'b'));
        let mut end = start + token.len();
        if !radix {
            let digit = |at: usize| masked.get(at).is_some_and(u8::is_ascii_digit);
            if masked.get(end) == Some(&b'.') && digit(end + 1) {
                end = word_end(end + 1);
            }
            if matches!(masked[end - 1], b'e' | b'E')
                && matches!(masked.get(end), Some(b'+' | b'-'))
            {
                end = word_end(end + 1);
            }
        }
        from = end;
        if let Some(n) = number(&src[start..end])
            && !out.numbers.contains(&n)
        {
            out.numbers.push(n);
        }
    }
    out
}

/// Arrays of byte literals, such as `[0x89, b'P', b'N', b'G']`. Longer ones are lookup tables.
fn byte_arrays(src: &str, masked: &[u8]) -> Vec<Vec<u8>> {
    let mut code = src.as_bytes().to_vec();
    for span in opaque(src)
        .into_iter()
        .filter(|s| src.as_bytes()[s.start] == b'/')
    {
        code[span].fill(b' ');
    }
    let mut out = Vec::new();
    let mut open = None;
    for (at, &c) in masked.iter().enumerate() {
        match c {
            b'[' => open = Some(at + 1),
            b']' => {
                let Some(start) = open.take() else { continue };
                let mut from = start;
                let bytes: Option<Vec<u8>> = masked[start..at]
                    .split(|&c| c == b',')
                    .map(|part| {
                        let item = code[from..from + part.len()].trim_ascii();
                        from += part.len() + 1;
                        item
                    })
                    .filter(|item| !item.is_empty())
                    // A slice pattern ends where the rest may be anything.
                    .take_while(|item| !item.ends_with(b".."))
                    .map(|item| byte(std::str::from_utf8(item).ok()?))
                    .collect();
                out.extend(bytes.filter(|b| (2..=64).contains(&b.len())));
            }
            _ => {}
        }
    }
    out
}

fn byte(item: &str) -> Option<u8> {
    match item.strip_prefix("b'") {
        Some(quoted) => unescape(quoted.strip_suffix('\'')?).first().copied(),
        None if item.starts_with(|c: char| c.is_ascii_digit()) => number(item)
            .filter(|&(n, float)| n as f64 == float)
            .and_then(|(n, _)| n.try_into().ok()),
        None => None,
    }
}

fn number(literal: &str) -> Option<(u64, f64)> {
    let plain = literal.replace('_', "");
    let radix = match plain.get(..2) {
        Some("0x") => 16,
        Some("0o") => 8,
        Some("0b") => 2,
        _ => 10,
    };
    // `0x1f32` is a number, not `0x1` with a type.
    let digits = Ty::ALL
        .iter()
        .filter(|t| radix == 10 || !t.is_float())
        .find_map(|t| plain.strip_suffix(t.rust()))
        .unwrap_or(&plain);
    if radix != 10 {
        let n = u64::from_str_radix(&digits[2..], radix).ok()?;
        return Some((n, n as f64));
    }
    let n = digits.parse().ok()?;
    Some((digits.parse().unwrap_or(0), n))
}

/// The bytes that the inside of a quoted literal stands for.
fn unescape(inside: &str) -> Vec<u8> {
    let mut out = Vec::with_capacity(inside.len());
    let mut rest = inside;
    while let Some(at) = rest.find('\\') {
        out.extend_from_slice(&rest.as_bytes()[..at]);
        rest = &rest[at + 1..];
        let Some(kind) = rest.chars().next() else {
            break;
        };
        rest = &rest[kind.len_utf8()..];
        match kind {
            'n' => out.push(b'\n'),
            'r' => out.push(b'\r'),
            't' => out.push(b'\t'),
            '0' => out.push(0),
            'x' => {
                if let Some((hex, tail)) = rest.split_at_checked(2) {
                    out.extend(u8::from_str_radix(hex, 16).ok());
                    rest = tail;
                }
            }
            'u' => {
                if let Some((hex, tail)) = rest[1..].split_once('}') {
                    let code = u32::from_str_radix(&hex.replace('_', ""), 16).ok();
                    if let Some(c) = code.and_then(char::from_u32) {
                        out.extend_from_slice(c.encode_utf8(&mut [0; 4]).as_bytes());
                    }
                    rest = tail;
                }
            }
            // A backslash at the end of a line joins it with the next one.
            '\n' | '\r' => rest = rest.trim_start(),
            c => out.extend_from_slice(c.encode_utf8(&mut [0; 4]).as_bytes()),
        }
    }
    out.extend_from_slice(rest.as_bytes());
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

/// Why a function cannot be ported: `kind` is the same for every function with that obstacle.
#[derive(Debug)]
pub struct Refusal {
    pub kind: String,
    pub text: String,
}

fn refusal(kind: impl Into<String>, text: impl Into<String>) -> Refusal {
    Refusal {
        kind: kind.into(),
        text: text.into(),
    }
}

impl From<&str> for Refusal {
    fn from(text: &str) -> Self {
        refusal(text, text)
    }
}

impl From<Refusal> for String {
    fn from(refusal: Refusal) -> Self {
        refusal.text
    }
}

/// One item at the top level of a file. The indexes point into the tokens.
struct Item<'a> {
    /// `fn`, `struct`, `use`, ...; whatever comes first for a macro call.
    kind: &'a [u8],
    /// Empty when the item has no name. For an `impl`, the type it is for.
    name: &'a [u8],
    /// The trait of an `impl Trait for Type`.
    of_trait: &'a [u8],
    /// The first attribute, the keyword and the last token.
    first: usize,
    key: usize,
    last: usize,
    test_only: bool,
}

/// The bracket that closes the one at `open`, or the last token.
fn closing(toks: &[(usize, &[u8])], open: usize) -> usize {
    let mut depth = 0;
    for (i, (_, t)) in toks.iter().enumerate().skip(open) {
        match *t {
            b"(" | b"[" | b"{" => depth += 1,
            b")" | b"]" | b"}" => {
                depth -= 1;
                if depth <= 0 {
                    return i;
                }
            }
            _ => {}
        }
    }
    toks.len().saturating_sub(1)
}

fn is_name(token: &[u8]) -> bool {
    token
        .first()
        .is_some_and(|&c| c == b'_' || c.is_ascii_alphabetic() || c >= 0x80)
}

/// The last name of the path in an `impl` header that starts at `i`: `Bar` in `&'a foo::Bar<T>`.
fn path_name<'a>(toks: &[(usize, &'a [u8])], mut i: usize) -> &'a [u8] {
    let mut name: &[u8] = b"";
    while let Some((_, t)) = toks.get(i) {
        match *t {
            b"\'" => i += 1,
            b"&" | b"mut" | b"dyn" | b":" | b"[" | b"(" => {}
            b"for" | b"where" => break,
            t if is_name(t) => name = t,
            _ => break,
        }
        i += 1;
    }
    name
}

fn items<'a>(toks: &[(usize, &'a [u8])]) -> Vec<Item<'a>> {
    let at = |i: usize| toks.get(i).map_or(&b""[..], |t| t.1);
    let mut out = Vec::new();
    let mut i = 0;
    while i < toks.len() {
        let mut first = i;
        let mut test_only = false;
        while at(i) == b"#" {
            let inner = at(i + 1) == b"!";
            let open = i + 1 + usize::from(inner);
            let close = closing(toks, open);
            let words = toks[open..=close].iter().map(|t| t.1);
            test_only |= words.eq([&b"["[..], b"cfg", b"(", b"test", b")", b"]"]);
            i = close + 1;
            // `#![..]` belongs to the file, not to the next item.
            if inner {
                first = i;
            }
        }
        // Skip what may stand before the keyword.
        loop {
            match at(i) {
                b"pub" if at(i + 1) == b"(" => i = closing(toks, i + 1) + 1,
                b"pub" | b"unsafe" | b"async" => i += 1,
                b"const" | b"extern"
                    if matches!(at(i + 1), b"fn" | b"unsafe" | b"async" | b"extern") =>
                {
                    i += 1
                }
                _ => break,
            }
        }
        if i >= toks.len() {
            break;
        }
        let (key, kind) = (i, at(i));
        let to_semicolon = matches!(kind, b"const" | b"static" | b"use" | b"type");
        let mut last = key;
        loop {
            match at(last) {
                b"(" | b"[" | b"{" => {
                    let block = at(last) == b"{";
                    last = closing(toks, last);
                    if block && !to_semicolon {
                        break;
                    }
                }
                b";" => break,
                _ => {}
            }
            if last + 1 >= toks.len() {
                break;
            }
            last += 1;
        }
        let (mut name, mut of_trait): (&[u8], &[u8]) = (b"", b"");
        match kind {
            b"fn" | b"struct" | b"enum" | b"union" | b"trait" | b"mod" | b"type" | b"const" => {
                name = at(key + 1)
            }
            b"static" => name = at(key + 1 + usize::from(at(key + 1) == b"mut")),
            b"macro_rules" => name = at(key + 2),
            b"impl" => {
                let mut head = key + 1;
                if at(head) == b"<" {
                    let mut depth = 0;
                    while head < last {
                        match at(head) {
                            b"<" => depth += 1,
                            // The arrow in `F: Fn() -> T` closes nothing.
                            b">" if at(head - 1) != b"-" => depth -= 1,
                            _ => {}
                        }
                        head += 1;
                        if depth == 0 {
                            break;
                        }
                    }
                }
                let body = (head..last).find(|&i| at(i) == b"{").unwrap_or(last);
                match (head..body).find(|&i| at(i) == b"for" && at(i + 1) != b"<") {
                    Some(i) => (of_trait, name) = (path_name(toks, head), path_name(toks, i + 1)),
                    None => name = path_name(toks, head),
                }
            }
            _ => {}
        }
        out.push(Item {
            kind,
            name,
            of_trait,
            first,
            key,
            last,
            test_only,
        });
        i = last + 1;
    }
    out
}

/// The path a `use` starts with, and the names it brings into scope. A glob brings none.
fn imports<'a>(toks: &[(usize, &'a [u8])], item: &Item) -> (&'a [u8], Vec<&'a [u8]>) {
    let path = &toks[item.key + 1..=item.last];
    let root = path.iter().find(|t| is_name(t.1)).map_or(&b""[..], |t| t.1);
    let mut names = Vec::new();
    // The segment before each open brace: what `self` inside it means.
    let mut parents: Vec<&[u8]> = Vec::new();
    for (i, (_, t)) in path.iter().enumerate() {
        match *t {
            b"{" => parents.push(if i >= 3 { path[i - 3].1 } else { b"" }),
            b"}" => {
                parents.pop();
            }
            t if is_name(t)
                && path
                    .get(i + 1)
                    .is_none_or(|n| matches!(n.1, b"," | b"}" | b";")) =>
            {
                names.push(match t {
                    b"self" => parents.last().copied().unwrap_or(b""),
                    t => t,
                })
            }
            _ => {}
        }
    }
    (root, names)
}

/// The words a type may be made of when a `static` of it cannot change between calls.
fn is_plain(word: &[u8]) -> bool {
    matches!(
        word,
        b"char" | b"str" | b"u128" | b"i128" | b"Option" | b"static"
    ) || Ty::ALL.iter().any(|t| t.rust().as_bytes() == word)
}

/// Names with a capital that every Rust file has, and those that attributes use.
const PRELUDE: &str = "Self Some None Ok Err Option Result String Vec Box ToString ToOwned Into From \
    TryFrom TryInto AsRef AsMut Default Iterator IntoIterator DoubleEndedIterator ExactSizeIterator \
    FromIterator Extend Fn FnMut FnOnce Drop Send Sync Sized Unpin Copy Clone Eq PartialEq Ord \
    PartialOrd Debug Hash C";

/// Macros whose value depends on how or where the file is compiled.
const BUILD_MACROS: [&[u8]; 8] = [
    b"cfg",
    b"cfg_select",
    b"env",
    b"option_env",
    b"line",
    b"column",
    b"file",
    b"module_path",
];

/// A Rust file split into its top-level items.
pub struct Source<'a> {
    src: &'a str,
    masked: &'a [u8],
    toks: Vec<(usize, &'a [u8])>,
    items: Vec<Item<'a>>,
}

impl<'a> Source<'a> {
    /// `masked` is what [`mask`] made of `src`.
    pub fn new(src: &'a str, masked: &'a [u8]) -> Self {
        let toks = tokens(masked);
        let items = items(&toks);
        Source {
            src,
            masked,
            toks,
            items,
        }
    }

    fn at(&self, i: usize) -> &'a [u8] {
        self.toks.get(i).map_or(b"", |t| t.1)
    }

    /// Every top-level function that is not test code: its name and line.
    pub fn functions(&self) -> impl Iterator<Item = (&'a str, usize)> {
        self.items
            .iter()
            .filter(|i| i.kind == b"fn" && !i.test_only)
            .filter_map(|item| {
                let line = 1 + self.src[..self.toks[item.key].0].matches('\n').count();
                Some((std::str::from_utf8(item.name).ok()?, line))
            })
    }

    /// Functions inside `impl`, `trait` and `mod` blocks, which this tool does not port.
    pub fn nested_functions(&self) -> usize {
        self.items
            .iter()
            .filter(|i| matches!(i.kind, b"impl" | b"trait" | b"mod") && !i.test_only)
            .flat_map(|i| i.key..i.last)
            .filter(|&i| self.at(i) == b"fn" && is_name(self.at(i + 1)))
            .count()
    }

    /// The source of an item with its attributes.
    fn text(&self, from: usize, last: usize) -> &'a str {
        let (start, token) = self.toks[last];
        &self.src[self.toks[from].0..start + token.len()]
    }

    /// Indexes of `target` and of every item in this file that it needs, in file order.
    fn needed(&self, target: usize) -> Result<Vec<usize>, Refusal> {
        let mut wanted = vec![false; self.items.len()];
        wanted[target] = true;
        let mut open = vec![target];
        let mut words: Vec<&[u8]> = Vec::new();
        while let Some(index) = open.pop() {
            let item = &self.items[index];
            let shown = String::from_utf8_lossy(item.name);
            if item.kind == b"mod" && self.at(item.last) != b"}" {
                return Err(refusal(
                    "uses code from another file",
                    format!("it needs `mod {shown}`, which is in another file"),
                ));
            }
            self.same_everywhere(item)?;
            // Only the function itself loses its attributes and visibility.
            let start = if index == target {
                item.key
            } else {
                item.first
            };
            for i in start..=item.last {
                let word = self.at(i);
                if !is_name(word) {
                    continue;
                }
                let before = |n: usize| i.checked_sub(n).map_or(&b""[..], |i| self.at(i));
                let visibility = before(1) == b"(" && self.at(i + 1) == b")";
                if (word == b"crate" || word == b"super" && item.kind != b"mod") && !visibility {
                    let path = String::from_utf8_lossy(word);
                    return Err(refusal(
                        "uses code from another file",
                        format!("it uses `{path}::`, which is outside this file"),
                    ));
                }
                // `x.name` is a field or method and `T::name` belongs to `T`; `..name` is a range.
                let member = before(1) == b"." && before(2) != b"."
                    || before(1) == b":" && before(2) == b":" && before(3) != b"self";
                if member {
                    continue;
                }
                words.push(word);
                for (n, other) in self.items.iter().enumerate() {
                    if !wanted[n]
                        && !other.test_only
                        && other.kind != b"use"
                        && (other.name == word || other.of_trait == word)
                    {
                        wanted[n] = true;
                        open.push(n);
                    }
                }
            }
        }
        for (n, item) in self.items.iter().enumerate() {
            if item.kind != b"use" || item.test_only {
                continue;
            }
            let (root, names) = imports(&self.toks, item);
            match root {
                // All of them: a trait is needed for its methods without being named.
                b"std" | b"core" | b"alloc" => {
                    if names.iter().any(|n| words.contains(n)) {
                        self.same_everywhere(item)?;
                    }
                    wanted[n] = true
                }
                _ => {
                    if let Some(name) = names.iter().find(|n| words.contains(n)) {
                        let (name, root) =
                            (String::from_utf8_lossy(name), String::from_utf8_lossy(root));
                        return Err(refusal(
                            "uses code from another file",
                            format!("it uses `{name}` from `{root}`, which is outside this file"),
                        ));
                    }
                }
            }
        }
        let needed: Vec<usize> = (0..wanted.len()).filter(|&n| wanted[n]).collect();
        self.nothing_hidden(&needed)?;
        Ok(needed)
    }

    /// Refuses an item that the copy could compile to something else than the app does, or that
    /// remembers something between calls.
    fn same_everywhere(&self, item: &Item) -> Result<(), Refusal> {
        for i in item.first..=item.last {
            let word = self.at(i);
            let before = i.checked_sub(1).map_or(&b""[..], |i| self.at(i));
            let shown = String::from_utf8_lossy(word);
            let called = self.at(i + 1) == b"!";
            let test_only = [b"(", &b"test"[..], b")"]
                .iter()
                .enumerate()
                .all(|(n, t)| self.at(i + 1 + n) == *t);
            if called && BUILD_MACROS.contains(&word)
                || before == b"[" && self.at(i + 1) == b"(" && word == b"cfg" && !test_only
                || before == b"[" && word == b"cfg_attr"
            {
                return Err(refusal(
                    "depends on how it is built",
                    format!(
                        "it uses `{shown}`, so the copy could differ from the function in your app"
                    ),
                ));
            }
            if called && word == b"thread_local" {
                return Err(refusal(
                    "uses a `static` that can change",
                    "it uses `thread_local!`, which can change between calls",
                ));
            }
            if word != b"static" || before == b"\'" {
                continue;
            }
            let mut plain = self.at(i + 1) != b"mut";
            let name = self.at(i + 1 + usize::from(!plain));
            let mut k = i + 2;
            while plain && k <= item.last && self.at(k) != b"=" {
                if self.at(k) == b";" {
                    // The length of an array can be any expression.
                    while k < item.last && self.at(k) != b"]" {
                        k += 1;
                    }
                }
                plain = !is_name(self.at(k)) || is_plain(self.at(k));
                k += 1;
            }
            if !plain {
                let name = String::from_utf8_lossy(name);
                return Err(refusal(
                    "uses a `static` that can change",
                    format!(
                        "it needs `static {name}`, which can change between calls (allowed: numbers, bool, char, `&str`, and arrays, slices, tuples and `Option` of them)"
                    ),
                ));
            }
        }
        Ok(())
    }

    /// Refuses a name that only a glob import or a macro call can have declared. The copy has
    /// neither, and in a `match` Rust would read a missing constant as a new variable that takes
    /// every value.
    fn nothing_hidden(&self, needed: &[usize]) -> Result<(), Refusal> {
        let std_path = |root: &[u8]| matches!(root, b"std" | b"core" | b"alloc");
        let mut known: Vec<&[u8]> = PRELUDE.split_whitespace().map(str::as_bytes).collect();
        let mut hides = false;
        for item in self.items.iter().filter(|i| !i.test_only) {
            match item.kind {
                b"use" => {
                    let (root, names) = imports(&self.toks, item);
                    if std_path(root) {
                        known.extend(names);
                    } else {
                        hides |= (item.key..item.last).any(|i| self.at(i) == b"*");
                    }
                }
                b"impl" | b"macro_rules" => {}
                _ if self.at(item.key + 1) == b"!" => hides = true,
                _ => known.push(item.name),
            }
        }
        if !hides {
            return Ok(());
        }
        let items = || needed.iter().map(|&n| &self.items[n]);
        for i in items().flat_map(|item| item.key..item.last) {
            let generics = match self.at(i) {
                b"impl" => i + 1,
                b"fn" | b"struct" | b"enum" | b"union" | b"trait" | b"type" | b"const"
                | b"static" => {
                    known.push(self.at(i + 1));
                    i + 2
                }
                _ => continue,
            };
            if self.at(generics) == b"<" {
                let end = (generics..self.toks.len())
                    .find(|&k| matches!(self.at(k), b"(" | b"{" | b";"))
                    .unwrap_or(self.toks.len());
                known.extend((generics..end).map(|k| self.at(k)).filter(|w| is_name(w)));
            }
        }
        // What an enum declares are its own variants.
        for i in items()
            .filter(|i| !matches!(i.kind, b"use" | b"enum"))
            .flat_map(|item| item.key..item.last)
        {
            let word = self.at(i);
            let member = self.at(i - usize::from(i > 0)) == b"."
                || i > 1 && self.at(i - 1) == b":" && self.at(i - 2) == b":";
            if word.first().is_some_and(u8::is_ascii_uppercase) && !member && !known.contains(&word)
            {
                let word = String::from_utf8_lossy(word);
                return Err(refusal(
                    "uses code from another file",
                    format!(
                        "it uses `{word}`, which this file does not declare: it comes from a `use ..::*` or a macro"
                    ),
                ));
            }
        }
        Ok(())
    }

    /// Reads the top-level function `name`. Anything outside the supported shapes is refused.
    pub fn function(&self, name: &str) -> Result<Function, Refusal> {
        let mut found = (0..self.items.len()).filter(|&n| {
            let item = &self.items[n];
            item.kind == b"fn" && !item.test_only && item.name == name.as_bytes()
        });
        let target = found.next().ok_or_else(|| {
            refusal(
                "not at the top level",
                format!("no top-level `fn {name}` found (methods and functions inside `mod` or `impl` are not supported)"),
            )
        })?;
        if found.next().is_some() {
            return Err(refusal(
                "defined more than once",
                format!("more than one top-level `fn {name}`"),
            ));
        }
        let Item {
            first, key, last, ..
        } = self.items[target];
        for i in first..key {
            if let word @ (b"async" | b"unsafe") = self.at(i) {
                let text = format!(
                    "`{}` functions are not supported",
                    String::from_utf8_lossy(word)
                );
                return Err(refusal(text.clone(), text));
            }
        }
        let (params, ret) = self.signature(key)?;
        let mut text = String::new();
        let mut helpers = 0;
        for n in self.needed(target)? {
            let item = &self.items[n];
            if !text.is_empty() {
                text.push_str("\n\n");
            }
            if n == target {
                text.push_str(self.text(key, last));
            } else {
                helpers += usize::from(item.kind != b"use");
                text.push_str(self.text(item.first, item.last));
            }
        }
        Ok(Function {
            name: name.to_string(),
            params,
            ret,
            text,
            helpers,
            lines: self.text(key, last).lines().count(),
        })
    }

    /// Parameters and return type of the `fn` at token `k`.
    fn signature(&self, k: usize) -> Result<(Vec<Param>, Param), Refusal> {
        let (toks, masked) = (&self.toks, self.masked);
        let punct = |i: usize, p: &[u8]| toks.get(i).is_some_and(|t| t.1 == p);
        if punct(k + 2, b"<") {
            return Err("generic functions and lifetime parameters are not supported".into());
        }
        if !punct(k + 2, b"(") {
            return Err("cannot read the parameter list".into());
        }
        let close = closing(toks, k + 2);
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
                return Err(refusal(
                    "a parameter without a type",
                    format!("parameter `{raw}` is not supported (`self` and patterns are refused)"),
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
                return Err(refusal(
                    "a pattern as parameter",
                    format!("parameter pattern `{pattern}` is not supported, use a plain name"),
                ));
            }
            let compact: String = ty.split_whitespace().collect();
            let text = compact == "&str";
            let (inner, slice) = match compact.strip_prefix("&[").and_then(|t| t.strip_suffix(']'))
            {
                Some(inner) => (inner, true),
                None if text => ("u8", true),
                None => (compact.as_str(), false),
            };
            let ty = Ty::parse(inner).ok_or_else(|| {
                refusal(
                    format!("parameter type `{}`", ty.trim()),
                    format!(
                        "parameter `{pname}` has unsupported type `{}` (supported: integers, floats, bool, `&[T]` of those, `&str`)",
                        ty.trim()
                    ),
                )
            })?;
            params.push(Param {
                name: pname.to_string(),
                ty,
                slice,
                text,
            });
        }

        let tail = text_of(toks[close].0 + 1, toks[open_body].0);
        let Some(ret) = tail.strip_prefix("->") else {
            return Err("the function must return a value, and `where` clauses are refused".into());
        };
        let compact: String = ret.split_whitespace().collect();
        let text = compact == "String";
        let (inner, slice) = match compact
            .strip_prefix("Vec<")
            .and_then(|t| t.strip_suffix('>'))
        {
            Some(inner) => (inner, true),
            None if text => ("u8", true),
            None => (compact.as_str(), false),
        };
        let ty = Ty::parse(inner).ok_or_else(|| {
            refusal(
                format!("return type `{}`", ret.trim()),
                format!(
                    "unsupported return type `{}` (supported: integers, floats, bool, `Vec<T>` of those, `String`)",
                    ret.trim()
                ),
            )
        })?;
        let free = |name: &&str| params.iter().all(|p| p.name != *name);
        let name = ["out", "result", "blood_out"].into_iter().find(free);
        let ret = Param {
            name: name
                .ok_or("parameters named `out`, `result` and `blood_out`")?
                .into(),
            ty,
            slice,
            text,
        };
        Ok((params, ret))
    }
}

/// Reads the top-level function `name` of `src` with everything in the file that it needs.
pub fn find(src: &str, name: &str) -> Result<Function, String> {
    Ok(Source::new(src, &mask(src)).function(name)?)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_parameterless_functions() {
        for src in ["fn f() -> u8 {0}", "fn f() -> Vec<u32> { vec![42] }"] {
            assert!(find(src, "f").unwrap().params.is_empty());
        }
    }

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
        assert_eq!((f.params[1].ty, f.ret.ty), (Ty::Usize, Ty::U64));
        assert!(f.text.starts_with("fn pick(") && f.text.ends_with("0\n            }"));
    }

    #[test]
    fn literals_are_read_as_rust_reads_them() {
        let src = r####"
            // "comment" 77
            const A: &str = "-ng\u{e0}y\n\x41\"";
            fn f<'a>(s: &'a str, t: (u8, u8)) -> u32 {
                s.contains(r#"\d "q""#); b"\xff"; "";  '\''; b'-'; "one \
                    line";
                1_000u32 + 0x1f32 + 0b101u8 + t.1; 1.5e-3_f64; 2.0; 0..16
            }
        "####;
        let l = literals(src);
        let words: Vec<&[u8]> = l.words.iter().map(Vec::as_slice).collect();
        assert_eq!(
            words,
            [
                "-ngày\nA\"".as_bytes(),
                b"\\d \"q\"",
                b"\xff",
                b"'",
                b"-",
                b"one line"
            ]
        );
        let numbers = [
            (39, 39.0),
            (45, 45.0),
            (1000, 1000.0),
            (0x1f32, 7986.0),
            (5, 5.0),
            (1, 1.0),
            (0, 0.0015),
            (0, 2.0),
            (0, 0.0),
            (16, 16.0),
        ];
        assert_eq!(l.numbers, numbers);
    }

    #[test]
    fn refuses_what_it_does_not_support() {
        for src in [
            "fn f<T>(x: T) -> u8 {0}",
            "fn f(x: &mut str) -> u8 {0}",
            "fn f(x: &mut [u8]) -> u8 {0}",
            "fn f(x: Vec<u8>) -> u8 {0}",
            "fn f(x: u128) -> u8 {0}",
            "fn f(x: u8) -> (u8, u8) {(0,0)}",
            "fn f(x: u8) {}",
            "unsafe fn f(x: u8) -> u8 {0}",
            "async fn f(x: u8) -> u8 {0}",
            "impl A { fn f(self) -> u8 {0} }",
            "fn f((a, b): (u8, u8)) -> u8 {0}",
        ] {
            assert!(find(src, "f").is_err(), "accepted: {src}");
        }
    }

    #[test]
    fn takes_along_what_the_function_uses_and_nothing_else() {
        let src = "#![allow(dead_code)]
use std::ops::Add;
use serde::{Serialize, de::Visitor as Walk};
const N: usize = { 4 };
const UNUSED: u8 = 1;
/// Doc.
#[derive(Clone, Copy)]
struct P { x: u32 }
impl P { fn new(x: u32) -> Self { P { x: twice(x) } } }
impl<'a, F: Fn() -> u8> Other<F> for P { }
trait Energy { fn energy(self) -> u32; }
impl Energy for u8 { fn energy(self) -> u32 { self as u32 } }
fn twice(x: u32) -> u32 { x * 2 }
fn unused(x: u32) -> u32 { UNUSED as u32 + x }
fn sum<E: Energy>(e: E) -> u32 { e.energy() }
pub fn f(x: u32) -> u32 { let mut s = 0; for i in 0..N { s += P::new(i as u32).x } s + sum(3u8) + x.unused() }
#[cfg(test)] mod tests { fn twice(x: String) {} }
";
        let f = find(src, "f").unwrap();
        for part in [
            "use std::ops::Add;",
            "const N",
            "#[derive(Clone, Copy)]\nstruct P",
            "impl P",
            "for P",
            "trait Energy",
            "impl Energy for u8",
            "fn twice(x: u32)",
            "fn sum",
        ] {
            assert!(f.text.contains(part), "no `{part}` in:\n{}", f.text);
        }
        for part in ["serde", "UNUSED", "fn unused", "mod tests", "#!["] {
            assert!(!f.text.contains(part), "`{part}` in:\n{}", f.text);
        }
        assert_eq!((f.helpers, f.lines), (8, 1));
    }

    #[test]
    fn refuses_helpers_it_cannot_take_along() {
        for (src, why) in [
            (
                "use crate::a::{self, b}; fn f(x: u8) -> u8 { a::c(x) }",
                "`a` from `crate`",
            ),
            (
                "use rand::random as r; fn f(x: u8) -> u8 { g(x) } fn g(x: u8) -> u8 { r() }",
                "`r` from `rand`",
            ),
            ("fn f(x: u8) -> u8 { crate::g(x) }", "`crate::`"),
            ("mod g; fn f(x: u8) -> u8 { g::h(x) }", "`mod g`"),
            (
                "static mut N: u8 = 0; fn f(x: u8) -> u8 { N }",
                "`static N`",
            ),
            (
                "static N: AtomicU8 = AtomicU8::new(0); fn f(x: u8) -> u8 { g(N) } fn g(x: u8) -> u8 {x}",
                "`static N`",
            ),
        ] {
            let refused = find(src, "f").unwrap_err();
            assert!(refused.contains(why), "{refused}");
        }
        for (src, why) in [
            // The copy would read `LF` as a variable that takes every value.
            (
                "use crate::codes::*; fn f(x: u8) -> u8 { match x { LF => 1, _ => 0 } }",
                "`LF`",
            ),
            (
                "consts! { LF = 10; } fn f(x: u8) -> u8 { match x { 1 | LF => 1, _ => 0 } }",
                "`LF`",
            ),
            (
                "mod c { pub const LF: u8 = 1; } use c::*; fn f(x: u8) -> u8 { match x { LF => 1, _ => 0 } }",
                "`LF`",
            ),
            (
                "#[cfg(feature = \"a\")] const N: u8 = 1; #[cfg(not(feature = \"a\"))] const N: u8 = 2; fn f(x: u8) -> u8 { N }",
                "`cfg`",
            ),
            ("#[cfg(windows)] fn f(x: u8) -> u8 { x }", "`cfg`"),
            (
                "fn f(x: u8) -> u8 { if cfg!(feature = \"a\") { 1 } else { x } }",
                "`cfg`",
            ),
            (
                "#[cfg_attr(windows, repr(u8))] enum E { A } fn f(x: u8) -> u8 { E::A as u8 }",
                "`cfg_attr`",
            ),
            (
                "fn f(x: u8) -> u8 { cfg_select! { windows => { x } _ => { 0 } } }",
                "`cfg_select`",
            ),
            (
                "fn f(x: u8) -> u8 { option_env!(\"A\").is_some() as u8 }",
                "`option_env`",
            ),
            ("fn f(x: u32) -> u32 { line!() }", "`line`"),
            (
                "fn f(x: u8) -> u8 { static N: AtomicU64 = AtomicU64::new(0); x }",
                "`static N`",
            ),
            (
                "fn f(x: u8) -> u8 { g() } fn g() -> u8 { static mut N: u8 = 0; 1 }",
                "`static N`",
            ),
            (
                "struct H(AtomicU8); static N: [H; 1] = [H(AtomicU8::new(0))]; fn f(x: u8) -> u8 { N[0].0 }",
                "`static N`",
            ),
            (
                "use std::sync::atomic::AtomicU8 as C; static N: C = C::new(0); fn f(x: u8) -> u8 { N }",
                "`static N`",
            ),
            (
                "fn f(x: u8) -> u8 { thread_local! { static N: u8 = 0; } x }",
                "`thread_local!`",
            ),
        ] {
            let refused = find(src, "f").unwrap_err();
            assert!(refused.contains(why), "{refused}");
        }
        // The same files are fine for functions that touch none of it.
        for src in [
            "use crate::codes::*; const TOP: u8 = 9; #[derive(Clone, Copy)] enum E { A, B } struct P<K, V> { k: K, v: V } fn g<T: Into<u8>, U>(t: T, u: U) -> Option<u8> { Some(t.into()) } fn f(x: u8) -> u8 { const LOW: u8 = 1; match x { TOP | LOW => E::B as u8, _ => g(x, 1).unwrap_or(u8::MAX) } }",
            "consts! { LF = 10; } use std::cmp::Ordering; fn f(cfg: u8) -> u8 { match cfg.cmp(&1) { Ordering::Less => 1, _ => cfg } }",
            "#[cfg(test)] const N: u8 = 1; #[cfg(windows)] fn g() {} fn f(x: u8) -> u8 { static T: &[(&'static str, Option<char>)] = &[(\"a\", None)]; static U: [u8; N * 2] = [0; 2]; T.len() as u8 }",
        ] {
            find(src, "f").unwrap();
        }
        // A visibility is not a path, and a table does not change.
        find("static T: [u8; 2] = [1, 2]; pub(crate) const fn g() -> u8 { 1 } pub(in crate::a) fn f(x: u8) -> u8 { T[0] + g() }", "f").unwrap();
    }
}
