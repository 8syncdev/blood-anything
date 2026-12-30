//! Inputs: edge values, seeded random values, and smaller versions of a failing input.

use crate::sig::{Literals, Param, Ty};
use std::collections::BTreeSet;

#[derive(Clone, Debug, PartialEq)]
pub enum Arg {
    /// Raw bits of one value, sign extended for signed integers.
    One(u64),
    Many(Vec<u64>),
}

/// SplitMix64.
pub struct Rng(pub u64);

impl Rng {
    pub fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    fn below(&mut self, n: u64) -> u64 {
        self.next() % n
    }

    fn pick<'a, T>(&mut self, from: &'a [T]) -> &'a T {
        &from[self.below(from.len() as u64) as usize]
    }
}

/// Keeps the low bits of the type, sign extended for signed integers.
fn fit(ty: Ty, value: u64) -> u64 {
    let shift = 64 - ty.bits();
    if ty.is_signed() {
        (((value << shift) as i64) >> shift) as u64
    } else {
        (value << shift) >> shift
    }
}

pub fn from_f64(ty: Ty, v: f64) -> u64 {
    if ty == Ty::F32 {
        (v as f32).to_bits() as u64
    } else {
        v.to_bits()
    }
}

fn edges(ty: Ty) -> Vec<u64> {
    if ty == Ty::Bool {
        return vec![0, 1];
    }
    if ty.is_float() {
        let mut v: Vec<u64> = [
            0.0,
            -0.0,
            1.0,
            -1.0,
            0.5,
            f64::NAN,
            f64::INFINITY,
            f64::NEG_INFINITY,
        ]
        .into_iter()
        .map(|x| from_f64(ty, x))
        .collect();
        if ty == Ty::F32 {
            v.extend(
                [f32::MIN, f32::MAX, f32::MIN_POSITIVE, f32::EPSILON]
                    .map(|x| x.to_bits() as u64)
                    .into_iter()
                    .chain([1]),
            );
        } else {
            v.extend(
                [f64::MIN, f64::MAX, f64::MIN_POSITIVE, f64::EPSILON]
                    .map(f64::to_bits)
                    .into_iter()
                    .chain([1]),
            );
        }
        return v;
    }
    let max = u64::MAX >> (64 - ty.bits() + ty.is_signed() as u32);
    let mut v = vec![0, 1, 2, max, max - 1];
    if ty.is_signed() {
        let min = !max; // two's complement minimum, already sign extended
        v.extend([u64::MAX, min, min + 1]);
    } else {
        v.push(max / 2 + 1);
    }
    v
}

/// A number from the Rust original as `ty`, with its neighbours: where `<` and `<=` differ.
fn around(ty: Ty, (int, float): (u64, f64)) -> [u64; 4] {
    if ty.is_float() {
        let v = from_f64(ty, float);
        [v, v.wrapping_sub(1), v + 1, from_f64(ty, -float)]
    } else {
        [
            int,
            int.wrapping_sub(1),
            int.wrapping_add(1),
            int.wrapping_neg(),
        ]
        .map(|v| fit(ty, v))
    }
}

fn random_value(ty: Ty, literals: &Literals, rng: &mut Rng) -> u64 {
    if ty == Ty::Bool {
        return rng.below(2);
    }
    if !literals.numbers.is_empty() && rng.below(8) == 0 {
        return around(ty, *rng.pick(&literals.numbers))[rng.below(4) as usize];
    }
    match rng.below(8) {
        0 => {
            let e = edges(ty);
            e[rng.below(e.len() as u64) as usize]
        }
        1..=4 => {
            let small = rng.below(17) as i64
                - if ty.is_signed() || ty.is_float() {
                    8
                } else {
                    0
                };
            if ty.is_float() {
                from_f64(ty, small as f64 / 4.0)
            } else {
                fit(ty, small as u64)
            }
        }
        _ => {
            let r = rng.next();
            if ty.is_float() && rng.below(2) == 0 {
                from_f64(ty, (r as i32) as f64 / 1024.0)
            } else {
                fit(ty, r)
            }
        }
    }
}

/// Lengths around small windows and vector widths.
const LENGTHS: [usize; 16] = [2, 3, 4, 5, 7, 8, 9, 15, 16, 17, 31, 32, 33, 63, 64, 65];

/// How many values all slices of literal lengths hold together. A lookup table can have
/// thousands of numbers; the first ones in the text count.
const LITERAL_VALUES: usize = 400_000;

/// Slice lengths next to the numbers of the original.
fn literal_lengths(literals: &Literals) -> Vec<usize> {
    let mut out = BTreeSet::new();
    let mut values = 0;
    for &(n, _) in &literals.numbers {
        if !(1..=4096).contains(&n) {
            continue;
        }
        for len in n as usize - 1..=n as usize + 1 {
            if out.insert(len) {
                values += len;
            }
        }
        if values > LITERAL_VALUES {
            break;
        }
    }
    out.into_iter().collect()
}

fn slice_edges(ty: Ty, literals: &Literals, rng: &mut Rng) -> Vec<Vec<u64>> {
    let e = edges(ty);
    let mut out = vec![Vec::new()];
    out.extend(e.iter().map(|&x| vec![x]));
    for n in LENGTHS.into_iter().chain(literal_lengths(literals)) {
        out.push((0..n).map(|_| random_value(ty, literals, rng)).collect());
    }
    if ty == Ty::U8 {
        let word = |w: &Vec<u8>| w.iter().map(|&b| b.into()).collect();
        out.extend(literals.words.iter().map(word));
    }
    for &x in &e {
        out.push(vec![x; 17]);
        out.push(vec![x; 1000]);
    }
    out
}

/// The bytes of a string, one per value.
fn bytes(text: &str) -> Vec<u64> {
    text.bytes().map(u64::from).collect()
}

/// The string back from its bytes. The inputs made here are always UTF-8.
pub fn text(bytes: &[u64]) -> String {
    bytes
        .iter()
        .map(|&b| b as u8)
        .collect::<Vec<_>>()
        .try_into()
        .expect("UTF-8")
}

/// Characters that text code gets wrong: 1 to 4 bytes long, white space outside ASCII, marks that
/// join the letter before them, letters whose upper or lower case has another length, digits and
/// signs, and the limits around the surrogate gap.
const CHARS: [char; 45] = [
    'a',
    'z',
    'A',
    'Z',
    '0',
    '9',
    ' ',
    ' ',
    '\t',
    '\n',
    '\r',
    '\0',
    '\x0b',
    '\x1b',
    '\x7f',
    '"',
    '\'',
    '\\',
    '/',
    '.',
    ',',
    '-',
    '+',
    '_',
    '%',
    '<',
    '&',
    '\u{85}',
    '\u{a0}',
    '\u{2028}',
    '\u{3000}',
    '\u{200b}',
    '\u{feff}',
    '\u{301}',
    'é',
    'ß',
    'İ',
    'ế',
    'đ',
    // Its lower case depends on whether a word ends there.
    'Σ',
    '٣',
    '日',
    '\u{d7ff}',
    '\u{1f600}',
    '\u{10ffff}',
];

fn random_char(rng: &mut Rng) -> char {
    match rng.below(16) {
        0..=7 => char::from(b' ' + rng.below(95) as u8),
        8..=12 => CHARS[rng.below(CHARS.len() as u64) as usize],
        // Most alphabets are down here; the whole range is mostly unassigned.
        13..=14 => char::from_u32(rng.below(0x3000) as u32).unwrap_or('\u{fffd}'),
        _ => char::from_u32(rng.below(0x11_0000) as u32).unwrap_or('\u{fffd}'),
    }
}

/// Random characters up to `len` bytes. Every second text also holds words and numbers of the
/// original: a branch behind `ends_with("-day")` is out of reach for characters alone.
fn random_text(len: usize, literals: &Literals, rng: &mut Rng) -> Vec<u64> {
    let mut out = String::with_capacity(len);
    let words = !literals.words.is_empty() && rng.below(2) == 0;
    let numbers = !literals.numbers.is_empty() && rng.below(2) == 0;
    loop {
        let before = out.len();
        let kind = rng.below(8);
        match kind {
            0 | 1 if words => {
                if let Ok(word) = std::str::from_utf8(rng.pick(&literals.words)) {
                    out.push_str(word);
                }
            }
            2 if numbers => {
                let n = rng.pick(&literals.numbers).0;
                out.push_str(&n.saturating_add(rng.below(2)).to_string());
            }
            _ => out.push(random_char(rng)),
        }
        if out.len() > len {
            out.truncate(before);
            // A literal that does not fit leaves room for characters.
            if kind > 2 || before == len {
                return bytes(&out);
            }
        }
    }
}

fn text_edges(literals: &Literals, rng: &mut Rng) -> Vec<Vec<u64>> {
    let mut out: Vec<String> = [
        "",
        "  ",
        " a ",
        "a b",
        "a  b",
        "\r\n",
        "a\nb\n",
        "0",
        "-1",
        "+1",
        "007",
        "1.5",
        "1e9",
        "4294967296",
        "9223372036854775808",
        "true",
        "a,b,,c",
        "a=b",
        "/a/../b",
        "e\u{301}",
        "Tiếng Việt",
        "ΑΣ Σ",
        "\u{1f468}\u{200d}\u{1f469}",
    ]
    .map(String::from)
    .into();
    out.extend(CHARS.iter().map(char::to_string));
    out.extend(["a", " ", "\u{a0}", "\u{10ffff}"].map(|c| c.repeat(1000)));
    for word in literals.words.iter().flat_map(|w| std::str::from_utf8(w)) {
        out.extend([word.into(), format!("a{word}"), format!("{word}a")]);
    }
    let mut out: Vec<Vec<u64>> = out.iter().map(|t| bytes(t)).collect();
    let lengths = LENGTHS.into_iter().chain(literal_lengths(literals));
    out.extend(lengths.map(|n| random_text(n, literals, rng)));
    out
}

/// Ordinary text of about `len` bytes, for timing.
pub fn prose(len: usize) -> Arg {
    const LINE: &str =
        "The quick brown fox, 42 years old, jumps over the lazy dog.\nMột dòng tiếng Việt.\n";
    let mut end = len % LINE.len();
    while !LINE.is_char_boundary(end) {
        end -= 1;
    }
    Arg::Many(bytes(&(LINE.repeat(len / LINE.len()) + &LINE[..end])))
}

/// Deterministic edge inputs: the full product when it is small, a sample of it when it is not.
pub fn edge_inputs(params: &[Param], literals: &Literals, rng: &mut Rng) -> Vec<Vec<Arg>> {
    const LIMIT: usize = 2000;
    let pools: Vec<Vec<Arg>> = params
        .iter()
        .map(|p| {
            if p.text {
                text_edges(literals, rng)
                    .into_iter()
                    .map(Arg::Many)
                    .collect()
            } else if p.slice {
                slice_edges(p.ty, literals, rng)
                    .into_iter()
                    .map(Arg::Many)
                    .collect()
            } else {
                let mut v = edges(p.ty);
                if !p.ty.is_float() && p.ty != Ty::Bool {
                    v.extend([3, 4, 8, 16, 17, 64]);
                }
                if p.ty != Ty::Bool {
                    v.extend(literals.numbers.iter().flat_map(|&n| around(p.ty, n)));
                }
                v.into_iter().map(Arg::One).collect()
            }
        })
        .collect();
    let product = pools.iter().fold(1usize, |n, p| n.saturating_mul(p.len()));
    if product <= LIMIT {
        return (0..product)
            .map(|mut n| {
                pools
                    .iter()
                    .map(|p| {
                        let a = p[n % p.len()].clone();
                        n /= p.len();
                        a
                    })
                    .collect()
            })
            .collect();
    }
    let mut out = Vec::new();
    // Every edge of every parameter at least once.
    for (i, pool) in pools.iter().enumerate() {
        for a in pool {
            let mut case: Vec<Arg> = pools.iter().map(|p| rng.pick(p).clone()).collect();
            case[i] = a.clone();
            out.push(case);
        }
    }
    while out.len() < LIMIT {
        out.push(pools.iter().map(|p| rng.pick(p).clone()).collect());
    }
    out
}

/// Slice lengths far past the random ones, where narrow accumulators overflow.
const LONG_LENGTHS: [usize; 2] = [65536, 131072];

/// Long slices filled with the largest value, the smallest, then the whole range.
/// Integer scalars are a sixteenth of the length, then the length, like window sizes.
/// Built one at a time: each case holds up to 131072 values per slice.
pub fn long_inputs<'a>(
    params: &'a [Param],
    literals: &'a Literals,
    seed: u64,
) -> impl Iterator<Item = Vec<Arg>> + 'a {
    let integer = |p: &Param| !p.ty.is_float() && p.ty != Ty::Bool;
    let has_slice = params.iter().any(|p| p.slice);
    let divisors: &[usize] = if params.iter().any(|p| !p.slice && integer(p)) {
        &[16, 1]
    } else {
        &[1]
    };
    let mut rng = Rng(seed);
    LONG_LENGTHS
        .into_iter()
        .filter(move |_| has_slice)
        .flat_map(move |len| {
            divisors
                .iter()
                .flat_map(move |&d| (0..3).map(move |fill| (len, d, fill)))
        })
        .map(move |(len, divisor, fill)| {
            params
                .iter()
                .map(|p| {
                    if p.text {
                        return Arg::Many(match fill {
                            0 => bytes(&"\u{10ffff}".repeat(len / 4)),
                            1 => bytes(&"\0".repeat(len)),
                            _ => random_text(len, literals, &mut rng),
                        });
                    }
                    let mut value = || match fill {
                        0 => largest(p.ty),
                        1 => smallest(p.ty),
                        _ => fit(p.ty, rng.next()),
                    };
                    if p.slice {
                        Arg::Many((0..len).map(|_| value()).collect())
                    } else if integer(p) {
                        Arg::One(((len / divisor) as u64).min(largest(p.ty)))
                    } else {
                        Arg::One(value())
                    }
                })
                .collect()
        })
}

fn largest(ty: Ty) -> u64 {
    match ty {
        Ty::Bool => 1,
        Ty::F32 => f32::MAX.to_bits() as u64,
        Ty::F64 => f64::MAX.to_bits(),
        _ => u64::MAX >> (64 - ty.bits() + ty.is_signed() as u32),
    }
}

fn smallest(ty: Ty) -> u64 {
    match ty {
        Ty::F32 => f32::MIN.to_bits() as u64,
        Ty::F64 => f64::MIN.to_bits(),
        // Two's complement minimum, already sign extended.
        t if t.is_signed() => !largest(t),
        _ => 0,
    }
}

pub fn random_input(params: &[Param], literals: &Literals, rng: &mut Rng) -> Vec<Arg> {
    let mut case: Vec<Arg> = params
        .iter()
        .map(|p| {
            if !p.slice {
                return Arg::One(random_value(p.ty, literals, rng));
            }
            let n = match rng.below(20) {
                0 => 1000,
                1..=8 => rng.below(9),
                _ => rng.below(81),
            };
            if p.text {
                return Arg::Many(random_text(n as usize, literals, rng));
            }
            let constant = random_value(p.ty, literals, rng);
            let mode = rng.below(4);
            Arg::Many(
                (0..n)
                    .map(|_| match mode {
                        0 => constant,
                        _ => random_value(p.ty, literals, rng),
                    })
                    .collect(),
            )
        })
        .collect();
    // Window-like scalars: often near the length of a slice.
    let lengths: Vec<u64> = case
        .iter()
        .filter_map(|a| match a {
            Arg::Many(v) => Some(v.len() as u64),
            Arg::One(_) => None,
        })
        .collect();
    if !lengths.is_empty() {
        for (p, a) in params.iter().zip(&mut case) {
            if !p.slice && !p.ty.is_float() && p.ty != Ty::Bool && rng.below(2) == 0 {
                let len = lengths[rng.below(lengths.len() as u64) as usize];
                let near = match rng.below(4) {
                    0 => len.wrapping_sub(1),
                    1 => len,
                    2 => len + 1,
                    _ => rng.below(len + 1),
                };
                *a = Arg::One(fit(p.ty, near));
            }
        }
    }
    case
}

/// Simpler values than `v`. Never returns a value that could lead back to `v`.
fn simpler_values(ty: Ty, v: u64) -> Vec<u64> {
    if ty.is_float() {
        let (zero, one) = (from_f64(ty, 0.0), from_f64(ty, 1.0));
        return if v == zero {
            vec![]
        } else if v == one {
            vec![zero]
        } else {
            vec![zero, one]
        };
    }
    let magnitude = |x: u64| {
        if ty.is_signed() {
            (x as i64).unsigned_abs()
        } else {
            x
        }
    };
    let toward_zero = if ty.is_signed() && (v as i64) < 0 {
        v.wrapping_add(1)
    } else {
        v.wrapping_sub(1)
    };
    let half = if ty.is_signed() {
        ((v as i64) / 2) as u64
    } else {
        v / 2
    };
    let mut out = vec![0, 1, half, toward_zero];
    out.retain(|&c| magnitude(c) < magnitude(v));
    out.dedup();
    out
}

/// The text without some of its characters, then with one of them replaced by `a`.
fn simpler_texts(v: &[u64]) -> impl Iterator<Item = String> + use<> {
    let text: Vec<char> = text(v).chars().collect();
    let n = text.len();
    let all = text.clone();
    let cuts = std::iter::successors(Some(n), |cut| Some(cut / 2))
        .take_while(|&cut| cut > 0)
        .flat_map(move |cut| (0..n).step_by(cut).take(40).map(move |from| (from, cut)))
        .map(move |(from, cut)| {
            let to = (from + cut).min(n);
            all[..from].iter().chain(&all[to..]).collect()
        });
    let plain = (0..n.min(40))
        .filter(|&at| text[at] != 'a')
        .collect::<Vec<_>>();
    cuts.chain(plain.into_iter().map(move |at| {
        let mut t = text.clone();
        t[at] = 'a';
        t.into_iter().collect()
    }))
}

/// Candidates that are smaller than `case`, biggest cuts first. Built on demand,
/// because a long case has hundreds of them.
pub fn simpler<'a>(params: &'a [Param], case: &'a [Arg]) -> impl Iterator<Item = Vec<Arg>> + 'a {
    let with = move |i: usize, a: Arg| {
        let mut c: Vec<Arg> = Vec::with_capacity(case.len());
        c.extend_from_slice(&case[..i]);
        c.push(a);
        c.extend_from_slice(&case[i + 1..]);
        c
    };
    params.iter().zip(case).enumerate().flat_map(
        move |(i, (p, a))| -> Box<dyn Iterator<Item = Vec<Arg>> + 'a> {
            match a {
                Arg::One(v) => Box::new(
                    simpler_values(p.ty, *v)
                        .into_iter()
                        .map(move |c| with(i, Arg::One(c))),
                ),
                Arg::Many(v) if p.text => {
                    Box::new(simpler_texts(v).map(move |t| with(i, Arg::Many(bytes(&t)))))
                }
                Arg::Many(v) => {
                    let cuts = std::iter::successors(Some(v.len()), |cut| Some(cut / 2))
                        .take_while(|&cut| cut > 0)
                        .flat_map(move |cut| {
                            (0..v.len()).step_by(cut).take(40).map(move |from| {
                                let to = (from + cut).min(v.len());
                                with(i, Arg::Many([&v[..from], &v[to..]].concat()))
                            })
                        });
                    let values = (0..v.len().min(40)).flat_map(move |at| {
                        simpler_values(p.ty, v[at]).into_iter().map(move |c| {
                            let mut s = v.clone();
                            s[at] = c;
                            with(i, Arg::Many(s))
                        })
                    });
                    Box::new(cuts.chain(values))
                }
            }
        },
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn edges_hold_the_limits_of_the_type() {
        let e = edges(Ty::I16);
        for v in [0i64, 1, -1, i16::MIN as i64, i16::MAX as i64] {
            assert!(e.contains(&(v as u64)), "missing {v}");
        }
        assert!(edges(Ty::U64).contains(&u64::MAX));
        assert!(edges(Ty::I64).contains(&(i64::MIN as u64)));
        assert!(edges(Ty::F64).contains(&(-0.0f64).to_bits()));
    }

    #[test]
    fn a_word_that_does_not_fit_leaves_room_for_characters() {
        let long = Literals {
            words: vec![vec![b'x'; 100]],
            numbers: Vec::new(),
        };
        let mut rng = Rng(1);
        for _ in 0..200 {
            assert!(random_text(80, &long, &mut rng).len() > 76);
        }
    }

    #[test]
    fn random_text_reaches_other_alphabets_whatever_the_seed() {
        let params = [Param {
            name: "t".into(),
            ty: Ty::U8,
            slice: true,
            text: true,
        }];
        for seed in 1..=8 {
            let mut rng = Rng(seed);
            let mut seen = String::new();
            for _ in 0..2000 {
                if let Arg::Many(v) = &random_input(&params, &Literals::default(), &mut rng)[0] {
                    seen.push_str(&text(v));
                }
            }
            for alphabet in ['а'..='я', 'α'..='ω', 'ا'..='ي', 'א'..='ת', 'ก'..='ฮ'] {
                let hit = seen.chars().any(|c| alphabet.contains(&c));
                assert!(hit, "seed {seed} never tried {alphabet:?}");
            }
        }
    }
}
