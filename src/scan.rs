//! Which functions of a project can be ported, and what stands in the way of the others.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use crate::sig::{self, Function, Source};

#[derive(Default)]
pub struct Scan {
    files: usize,
    unreadable: usize,
    nested: usize,
    /// The place and signature of each function that can be ported.
    ready: Vec<(String, Function)>,
    /// How many functions have each obstacle. Only the first one of a function counts.
    refused: BTreeMap<String, usize>,
}

fn rust_files(path: &Path, out: &mut Vec<PathBuf>) -> Result<(), String> {
    let fail = |e| format!("cannot read {}: {e}", path.display());
    for entry in fs::read_dir(path).map_err(fail)? {
        let entry = entry.map_err(fail)?;
        let name = entry.file_name();
        let name = name.to_string_lossy();
        // Not followed: a link can lead back up.
        let kind = entry.file_type().map_err(fail)?;
        if kind.is_dir() {
            // `blood/` holds copies of functions that are already being ported.
            if !name.starts_with('.') && !matches!(&*name, "target" | "blood" | "node_modules") {
                rust_files(&entry.path(), out)?;
            }
        } else if kind.is_file() && name.ends_with(".rs") {
            out.push(entry.path());
        }
    }
    Ok(())
}

impl Scan {
    pub fn of(path: &Path) -> Result<Scan, String> {
        let mut files = Vec::new();
        if path.is_file() {
            files.push(path.to_path_buf());
        } else {
            rust_files(path, &mut files)?;
        }
        files.sort();
        let mut scan = Scan::default();
        for file in &files {
            match fs::read_to_string(file) {
                Ok(text) => scan.add(&file.to_string_lossy().replace('\\', "/"), &text),
                Err(_) => scan.unreadable += 1,
            }
        }
        // Loops over slices are where a port can pay off, then the longer function first.
        scan.ready.sort_by_key(|(_, f)| {
            let slices = f.params.iter().any(|p| p.slice);
            (!slices, std::cmp::Reverse(f.lines))
        });
        Ok(scan)
    }

    fn add(&mut self, file: &str, text: &str) {
        self.files += 1;
        let masked = sig::mask(text);
        let source = Source::new(text, &masked);
        self.nested += source.nested_functions();
        for (name, line) in source.functions() {
            match source.function(name) {
                Ok(f) => self.ready.push((format!("{file}:{line}"), f)),
                Err(refusal) => *self.refused.entry(refusal.kind).or_default() += 1,
            }
        }
    }

    pub fn print(&self, all: bool) {
        let limit = if all { usize::MAX } else { 20 };
        let more = |total: usize| {
            if total > limit {
                println!("  .. and {} more, shown with --all", total - limit);
            }
        };
        let refused: usize = self.refused.values().sum();
        println!(
            "{} top-level functions in {} files: {} have a signature and helpers this tool can port",
            self.ready.len() + refused,
            self.files,
            self.ready.len()
        );
        if !self.ready.is_empty() {
            println!("\ncandidates, functions over slices first:");
        }
        for (place, f) in self.ready.iter().take(limit) {
            let helpers = match f.helpers {
                0 => String::new(),
                1 => ", 1 helper".into(),
                n => format!(", {n} helpers"),
            };
            println!("  {place}  {}  {} lines{helpers}", f.signature(), f.lines);
        }
        more(self.ready.len());
        if refused > 0 {
            println!("\nnot yet, by the first obstacle in each:");
        }
        let mut reasons: Vec<_> = self.refused.iter().collect();
        reasons.sort_by_key(|(_, n)| std::cmp::Reverse(**n));
        for (reason, n) in reasons.iter().take(limit) {
            println!("  {n:>5}  {reason}");
        }
        more(reasons.len());
        if self.nested > 0 {
            println!(
                "\nnot looked at: {} functions inside `impl`, `trait` and `mod` blocks",
                self.nested
            );
        }
        if self.unreadable > 0 {
            println!("skipped: {} files that are not UTF-8", self.unreadable);
        }
        if let Some((place, f)) = self.ready.first() {
            let file = place.rsplit_once(':').map_or(&**place, |p| p.0);
            println!(
                "\nnext: blood-anything new <name> --from {file} --fn {}",
                f.name
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn counts_candidates_obstacles_and_what_it_did_not_look_at() {
        let mut scan = Scan::default();
        scan.add(
            "a.rs",
            "const K: u8 = 1;
fn a(x: u8) -> u8 { x + K }
fn b(x: &Path) -> u8 { 0 }
fn c(y: &Path, z: String) -> u8 { 0 }
impl S { fn d(&self) {} fn e(f: fn(u8) -> u8) {} }
#[cfg(test)] mod t { fn g() {} }
",
        );
        assert_eq!(scan.ready.len(), 1);
        let (place, f) = &scan.ready[0];
        assert_eq!((place.as_str(), f.helpers), ("a.rs:2", 1));
        assert_eq!(f.signature(), "a(x: u8) -> u8");
        assert_eq!(
            scan.refused,
            BTreeMap::from([("parameter type `&Path`".into(), 2)])
        );
        assert_eq!(scan.nested, 2);
    }
}
