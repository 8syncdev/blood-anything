//! `blood/<name>/` on disk and the tools that build it.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use crate::sig::{self, Function, Param, Ty};
use crate::{glue, policy, run};

/// Runs a command; `Err` carries everything it printed.
pub fn tool_output(command: &mut Command) -> Result<String, String> {
    let name = command.get_program().to_string_lossy().into_owned();
    let out = command
        .output()
        .map_err(|e| format!("cannot run {name}: {e}"))?;
    let mut text = String::from_utf8_lossy(&out.stdout).into_owned();
    text.push_str(&String::from_utf8_lossy(&out.stderr));
    match out.status.success() {
        true => Ok(text),
        false => Err(format!("{name} failed ({}):\n{text}", out.status)),
    }
}

/// `BLOOD_BIN`, then `blood` on `PATH`.
pub fn find_blood() -> Result<PathBuf, String> {
    if let Some(bin) = std::env::var_os("BLOOD_BIN") {
        let path = PathBuf::from(bin);
        return match path.is_file() {
            true => Ok(path),
            false => Err(format!(
                "BLOOD_BIN points to {}, which is not a file",
                path.display()
            )),
        };
    }
    let exe = format!("blood{}", std::env::consts::EXE_SUFFIX);
    std::env::var_os("PATH")
        .and_then(|path| {
            std::env::split_paths(&path)
                .map(|d| d.join(&exe))
                .find(|p| p.is_file())
        })
        .ok_or_else(|| {
            "Blood compiler not found. Set BLOOD_BIN to blood.exe, or install a release from https://github.com/anomalyco/blood/releases and add it to PATH".into()
        })
}

pub fn package_text(name: &str) -> String {
    format!(
        "Package {{\n    name: \"{name}\"\n    caps: []\n    ffi: Ffi {{ symbols: [\"ba_*\"] }}\n}}\n"
    )
}

/// Builds the Blood package in `dir` into a DLL and its C header.
pub fn blood_dll(dir: &Path, name: &str, dll: &Path, header: &Path) -> Result<(), String> {
    let mut command = Command::new(find_blood()?);
    command
        .current_dir(dir)
        .args(["build", name, "--release", "--emit", "cdylib"])
        .arg("--emit-header")
        .arg(header)
        .arg("-o")
        .arg(dll);
    tool_output(&mut command).map(drop)
}

/// An absolute path without the `\\?\` prefix, which other tools do not accept.
pub fn absolute(path: &Path) -> Result<PathBuf, String> {
    std::path::absolute(path).map_err(|e| format!("{}: {e}", path.display()))
}

fn read(path: &Path) -> Result<String, String> {
    fs::read_to_string(path).map_err(|e| format!("cannot read {}: {e}", path.display()))
}

pub fn write(path: &Path, text: &str) -> Result<(), String> {
    fs::write(path, text).map_err(|e| format!("cannot write {}: {e}", path.display()))
}

/// FNV-1a, 64 bit. It detects edits; it is not a signature.
pub fn hash(bytes: &[u8]) -> String {
    let h = bytes.iter().fold(0xcbf2_9ce4_8422_2325u64, |h, &b| {
        (h ^ b as u64).wrapping_mul(0x100_0000_01b3)
    });
    format!("{h:016x}")
}

fn valid_name(name: &str) -> Result<(), String> {
    const DEVICES: [&str; 6] = ["con", "prn", "aux", "nul", "std", "core"];
    let ok = name.starts_with(|c: char| c.is_ascii_lowercase())
        && name.len() <= 64
        && name
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_')
        && !DEVICES.contains(&name);
    match ok {
        true => Ok(()),
        false => Err(format!(
            "`{name}` is not a usable name: use lowercase letters, digits and `_`, starting with a letter"
        )),
    }
}

pub fn export_name(name: &str) -> String {
    format!("ba_{name}")
}

fn stub(name: &str, f: &Function) -> String {
    const KEYWORDS: [&str; 12] = [
        "region",
        "recur",
        "test",
        "linear",
        "priv",
        "view",
        "needs",
        "fails",
        "provide",
        "service",
        "layer",
        "namespace",
    ];
    let declare = |p: &Param| {
        let escape = if KEYWORDS.contains(&p.name.as_str()) {
            "r#"
        } else {
            ""
        };
        match p.slice {
            true => format!("{escape}{}: [{}]", p.name, p.ty.blood()),
            false => format!("{escape}{}: {}", p.name, p.ty.blood()),
        }
    };
    let mut params: Vec<String> = f.params.iter().map(declare).collect();
    let mut notes: String = f
        .params
        .iter()
        .filter(|p| p.text)
        .map(|p| {
            format!(
                "/// `{}` holds the bytes of a `&str`: always valid UTF-8.\n",
                p.name
            )
        })
        .collect();
    let zero = match f.ret.ty {
        _ if f.ret.slice => "0",
        Ty::Bool => "false",
        t if t.is_float() => "0.0",
        _ => "0",
    };
    let mut returns = f.ret.ty.blood();
    if f.ret.slice {
        returns = "u64";
        params.push(format!("mut {}", declare(&f.ret)));
        let out = &f.ret.name;
        notes.push_str(&format!(
            "///\n/// Write the result to `{out}` and return its length. When `{out}` is too short, return the length\n/// of the whole result without writing past its end: the caller comes back once with exactly that much room.\n"
        ));
        if f.ret.text {
            notes.push_str(&format!("/// `{out}` takes UTF-8 bytes.\n"));
        }
    }
    format!(
        "/// Port of `{}` from original.rs.\n{notes}namespace {name}\n\n@export(\"{}\")\npub fn port({}) -> {returns} {{\n    // Write the port here. It traps until you do, so `check` fails.\n    assert false\n    {zero}\n}}\n",
        f.name,
        export_name(name),
        params.join(", "),
    )
}

/// Scaffolds `blood/<name>/`.
pub fn create(name: &str, from: &str, function: &str) -> Result<PathBuf, String> {
    valid_name(name)?;
    let source = read(Path::new(from))?;
    let f = sig::find(&source, function)?;
    let dir = Path::new("blood").join(name);
    if dir.exists() {
        return Err(format!("{} already exists", dir.display()));
    }
    fs::create_dir_all(&dir).map_err(|e| format!("cannot create {}: {e}", dir.display()))?;
    write(&dir.join("original.rs"), &source)?;
    write(&dir.join("package.blood"), &package_text(name))?;
    write(&dir.join("port.blood"), &stub(name, &f))?;
    write(
        &dir.join("meta.txt"),
        &format!("fn={function}\nfrom={}\n", from.replace('\\', "/")),
    )?;
    write(&dir.join(".gitignore"), "build/\nreport.json\n*_blood.rs\n")?;

    // Fail now, not at `check`, when the function leans on the rest of its file.
    let project = Project::open(name)?;
    let build = dir.join("build");
    fs::create_dir_all(&build).map_err(|e| e.to_string())?;
    if let Err(e) = project.build_harness(&build, &build.join("harness.exe")) {
        let _ = fs::remove_dir_all(&dir);
        return Err(e);
    }
    Ok(dir)
}

fn blood_files(dir: &Path, out: &mut Vec<PathBuf>) -> Result<(), String> {
    for entry in fs::read_dir(dir).map_err(|e| format!("cannot read {}: {e}", dir.display()))? {
        let path = entry.map_err(|e| e.to_string())?.path();
        // Blood compiles every source under the package, `build/` included.
        if path.is_dir() {
            blood_files(&path, out)?;
        } else if path
            .extension()
            .is_some_and(|e| e.eq_ignore_ascii_case("blood"))
        {
            out.push(path);
        }
    }
    Ok(())
}

pub struct Project {
    pub name: String,
    pub dir: PathBuf,
    pub function: Function,
}

pub struct Hashes {
    pub original: String,
    pub port: String,
}

impl Project {
    pub fn open(name: &str) -> Result<Project, String> {
        valid_name(name)?;
        let dir = Path::new("blood").join(name);
        if !dir.is_dir() {
            return Err(format!(
                "{} not found. Run from the directory that holds `blood/`, or use `blood-anything new`",
                dir.display()
            ));
        }
        let meta = read(&dir.join("meta.txt"))?;
        let field = |key: &str| {
            meta.lines()
                .find_map(|l| l.strip_prefix(key))
                .ok_or_else(|| format!("meta.txt has no `{key}` line"))
        };
        let (fn_name, from) = (field("fn=")?, field("from=")?);
        let function = sig::find(&read(&dir.join("original.rs"))?, fn_name)?;
        // The copy is what gets tested and wrapped, so it must still be what you run.
        let current = sig::find(&read(Path::new(from))?, fn_name)?;
        if current.text.replace("\r\n", "\n") != function.text.replace("\r\n", "\n") {
            return Err(format!(
                "`{fn_name}` in {from} differs from the copy in {}. Copy the new file over original.rs and update the port",
                dir.join("original.rs").display()
            ));
        }
        Ok(Project {
            name: name.to_string(),
            dir,
            function,
        })
    }

    pub fn hashes(&self) -> Result<Hashes, String> {
        let original = hash(read(&self.dir.join("original.rs"))?.as_bytes());
        let mut files = Vec::new();
        blood_files(&self.dir, &mut files)?;
        files.sort();
        let mut all = String::new();
        for file in files {
            all.push_str(&file.to_string_lossy().replace('\\', "/"));
            all.push('\0');
            all.push_str(&read(&file)?);
            all.push('\0');
        }
        Ok(Hashes {
            original,
            port: hash(all.as_bytes()),
        })
    }

    /// Identifies the function `meta.txt` picks.
    pub fn function_hash(&self) -> String {
        hash(self.function.text.replace("\r\n", "\n").as_bytes())
    }

    pub fn refuse_forbidden(&self) -> Result<(), String> {
        let mut files = Vec::new();
        blood_files(&self.dir, &mut files)?;
        // The manifest of the package is compared as a whole below.
        let manifest = self.dir.join("package.blood");
        for file in files.iter().filter(|f| **f != manifest) {
            let text = read(file)?;
            if let Some((line, what)) = policy::refused_text(&text, &self.name) {
                return Err(format!(
                    "{}:{line}: {what} is not allowed in a port, not even in a comment or string",
                    file.display()
                ));
            }
        }
        // A changed manifest could pull in C code or packages nobody checked.
        if read(&manifest)?.replace("\r\n", "\n") != package_text(&self.name) {
            return Err("package.blood differs from the generated one: dependencies and C code are not supported".into());
        }
        Ok(())
    }

    /// Builds the DLL into `out` and checks the export has exactly the original's signature.
    pub fn build_dll(&self, out: &Path) -> Result<PathBuf, String> {
        self.refuse_forbidden()?;
        fs::create_dir_all(out).map_err(|e| format!("cannot create {}: {e}", out.display()))?;
        let out = absolute(out)?;
        let dll = out.join(format!("{}.dll", self.name));
        let header = out.join(format!("{}.h", self.name));
        // A stale DLL must never stand in for a failed build.
        let _ = fs::remove_file(&dll);
        let _ = fs::remove_file(&header);
        blood_dll(&self.dir, &self.name, &dll, &header)?;
        // Before anything loads it: what the compiler linked, however the source was written.
        let image = fs::read(&dll).map_err(|e| format!("cannot read {}: {e}", dll.display()))?;
        if let Some(import) = policy::refused_import(&image)? {
            let _ = fs::remove_file(&dll);
            return Err(format!(
                "the built DLL imports `{import}`: a port may not reach outside its arguments"
            ));
        }
        self.check_header(&read(&header)?)?;
        Ok(dll)
    }

    fn check_header(&self, header: &str) -> Result<(), String> {
        let export = export_name(&self.name);
        let mut wanted = Vec::new();
        for p in &self.function.params {
            match p.slice {
                true => wanted.extend([format!("const {} *", p.ty.c()), "size_t".into()]),
                false => wanted.push(p.ty.c().to_string()),
            }
        }
        let ret = &self.function.ret;
        let mut returns = ret.ty.c();
        if ret.slice {
            returns = "uint64_t";
            wanted.extend([format!("{} *", ret.ty.c()), "size_t".into()]);
        }
        let wanted = format!("{returns} {export}({})", wanted.join(", "));
        let found = header
            .lines()
            .find(|l| l.starts_with("extern ") && l.contains(&format!(" {export}(")))
            .ok_or_else(|| format!("port.blood does not export `{export}`"))?;
        let inner = found
            .trim_start_matches("extern ")
            .trim_end_matches(");")
            .split_once('(')
            .ok_or_else(|| format!("cannot read the header line: {found}"))?;
        let types: Vec<&str> = inner
            .1
            .split(',')
            .map(|p| {
                p.trim()
                    .trim_end_matches(|c: char| c.is_alphanumeric() || c == '_')
                    .trim_end()
            })
            .collect();
        let actual = format!("{}({})", inner.0, types.join(", "));
        match actual == wanted {
            true => Ok(()),
            false => Err(format!(
                "the export does not match the original's signature\n  expected: {wanted}\n  found:    {actual}"
            )),
        }
    }

    pub fn build_harness(&self, out: &Path, program: &Path) -> Result<(), String> {
        let source = out.join("harness.rs");
        write(
            &source,
            &glue::harness(&self.function, &export_name(&self.name)),
        )?;
        run::rustc(&source, program)
    }
}
