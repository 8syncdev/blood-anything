# blood-anything

Port one Rust function at a time to [Blood](https://github.com/anomalyco/blood), and refuse ports
that behave differently on the inputs tried.

Blood is **pre-alpha** and changes without backward compatibility. This tool is an early local
version, tried only on Windows 11 x64 with Blood 0.0.27.

## Start

You need Rust (with the Visual Studio C++ build tools), Blood, and Clang as Blood requires.
In Git Bash, from a checkout of this repository:

```sh
export BLOOD_BIN=/c/path/to/blood.exe        # or put blood on PATH
cargo build --release
export PATH="$PWD/target/release:$PATH"
blood-anything doctor
cd examples/loudest
blood-anything gate loudest
blood-anything wrap loudest
```

For your own function:

```sh
blood-anything new loudest --from src/audio.rs --fn loudest
# write the port in blood/loudest/port.blood
blood-anything gate loudest
blood-anything wrap loudest   # writes blood/loudest/loudest_blood.rs
```

## Agent skill

`skills/blood-anything/` tells a coding agent when to use the tool, how to run the loop and when to
stop. To install it, copy that folder into your agent's skills directory, for example
`.claude/skills/` in your project for Claude Code.

## Commands

| Command | What it does |
|---|---|
| `doctor` | Finds Blood (`BLOOD_BIN`, then `PATH`), rustc and Clang, and builds a tiny program and DLL. Exits 1 if something required is missing |
| `new` | Creates `blood/<name>/` with a copy of your file and a stub with the matching `@export`. The stub traps, so it fails |
| `check` | Runs both on edge inputs and seeded random inputs, compares bit for bit (any NaN equals any NaN), and shrinks the first failure |
| `bench` | Runs `check`, then times both. Says `keep Rust` unless Blood is clearly faster |
| `gate` | `check` and `bench`, refuses `unsafe` in the port, writes `report.json` with source hashes. Exits 0 only when the check passes. A slower port passes and is reported as slower |
| `wrap` | After a gate that passed and is still current, writes a Rust module that calls the DLL |

Options for `check`, `bench` and `gate`: `--seed` (1), `--cases` random inputs (2000),
`--timeout-ms` per input (2000).

The port runs in a child process, so a trap, a crash or a hang is reported with the input that
caused it.

## What a refusal looks like

The example port with `at = i + 1 - window` changed to `at = i + 2 - window`:

```text
$ blood-anything check loudest
MISMATCH: Rust returned 0, Blood returned 1
found on edge input #43, seed 1; shrunk to:
  sound = [1] (length 1)
  window = 1
rerun: blood-anything check loudest --seed 1 --cases 2000
```

## The generated wrapper

`loudest_blood.rs` is one module with a `loudest` function of the same signature. It uses the Rust
original when `BLOOD_ANYTHING_OFF=1`, when the DLL cannot be loaded, and when Blood traps. A
trapped Blood export returns zero and sets a trap code, so the wrapper reads
`blood_last_trap_code()` right after every call, on the same thread.

The DLL path is written into the file as an absolute path. Generate the wrapper on the machine
that builds and runs it, and change the `DLL` constant if you move the DLL.

## The example

`examples/loudest` finds the loudest window of a recording. The port matched the original on the
2492 inputs of seed 1. It was not faster, so the advice is `keep Rust`.

Three `bench` runs on an AMD Ryzen 9 9950X3D, Windows 11, Blood 0.0.27 (#7bcb4607), rustc 1.97.1,
while the machine was doing other work (nanoseconds per call, median):

| Run | Rust | Blood | Blood/Rust |
|---|---|---|---|
| 1 | 54148 | 53888 | 1.00 |
| 2 | 58148 | 61065 | 1.05 |
| 3 | 70324 | 81248 | 1.16 |

The spread inside each run was wide, so read these as "no gain", not as an exact ratio.

Both sides are built for x86-64-v3. Blood checks integer overflow; Rust is built as in a default
release build, without overflow checks.

## Is it worth it?

Not as a way to save money on writing code. In
[a study by devtune.ai](https://devtune.ai/blog/blood-coding-agents-study) on Blood 0.0.25, with
the two strongest models tested, building a program in Blood cost about 1.7 times the average of
Go, Rust and TypeScript (1.3 to 1.9 times across all five models). We have not reproduced it. What
this tool offers is a way to move one piece at a time and compare it with what you had.

## Supported

Parameters: `i8` to `i64`, `u8` to `u64`, `isize`, `usize`, `f32`, `f64`, `bool`, and `&[T]` of
those. Return: one of those scalars. The function must be at the top level of its file and use
nothing else from it.

Refused: generics and lifetimes, `self`, `&str`, `String`, `Vec`, structs, enums, tuples, `char`,
`u128`/`i128`, `&mut`, no return value, no parameters, `async`, `unsafe`, `where` clauses. Ports
cannot use `unsafe`, `std.Unsafe`, `extern`, other packages or C code.

## What it can't catch

- **Inputs it did not try.** A passing gate says both sides agreed on those inputs, nothing more.
  Slices tried by `check` are at most 1000 elements (`bench` adds 4096 and 65536).
- **Inputs where the original panics.** They are skipped. There the wrapper returns Blood's answer
  if Blood does not trap, where your Rust would have panicked.
- **Debug builds.** The comparison uses release behaviour. Arithmetic that wraps in release
  panics in a Rust debug build, and the port will not do that.
- **Crashes and hangs in your process.** `check` catches them in the child process. In the
  wrapper, a stack overflow or access violation ends your program, and a hang never returns. Only
  traps that Blood reports fall back to Rust, and a trapped call leaks the heap memory it held.
- **Other CPUs, compilers and floating-point libraries** than the ones the gate ran with.
- **Edits outside the function.** `check` compares the copied function with the one in your file.
  It does not rebuild anything when Blood or rustc is upgraded, so run `gate` again then.
- **Tampering.** The hashes in `report.json` detect edits; they are not signatures.

## Tests

```sh
BLOOD_BIN=/c/path/to/blood.exe cargo test
```

They use the real compiler and check that wrong ports are refused: off by one, wrong overflow, a
trap on the empty slice, an endless loop and the unedited stub.

## Credit

The record-and-compare idea comes from
[rust-anything](https://github.com/erkamyaman/rust-anything). No code was copied from it or from
other projects with a similar name.

## How this was built

Most of the code was written by AI agents, with a person choosing the direction, and it is reviewed
in a separate session before release.

## Sponsor

You can [sponsor the maintainer on GitHub](https://github.com/sponsors/8syncdev). Sponsorship pays
for time spent maintaining this tool and trying more platforms.

MIT licensed.
