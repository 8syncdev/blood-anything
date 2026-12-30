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
| `check` | Runs both on edge inputs, seeded random inputs and long slices, compares bit for bit (any NaN equals any NaN), and shrinks a failure |
| `bench` | Runs `check`, then times both. Says `keep Rust` unless Blood is clearly faster |
| `gate` | `check` and `bench`, writes `report.json` with the function name and hashes of the function and sources. Exits 0 only when the check passes. A slower port passes and is reported as slower |
| `wrap` | Writes a Rust module that calls a copy of the DLL the last gate passed. Refuses if that gate failed, or if the chosen function, `original.rs`, a `.blood` file or the DLL changed since |

Options for `check`, `bench` and `gate`: `--seed` (1), `--cases` random inputs (2000),
`--timeout-ms` per input (2000).

The port runs in a child process, so a trap, a crash or a hang is reported with the input that
caused it. On Windows, killing the tool also kills that process.

`check`, `bench`, `gate` and `wrap` refuse the words `unsafe`, `Unsafe` and `extern` in any
`.blood` file of the package, comments and strings included, also under `build/`.

## What `check` tries

- **Edge inputs:** the limits of each type, and slices of up to 1000 elements.
- **Random inputs** (`--cases`): slices of up to 80 elements, and 1000 now and then. Values come
  from the whole range of the type, with small values and limits more often.
- **Long slices:** 65536 and 131072 elements, filled with the largest value of the type, then the
  smallest (`false`, `0` or the most negative), then random bits over the whole range. Integer
  scalars are 1/16 of the length, then the length. Each of these gets at least 30 seconds.

`bench` times 4096 and 65536 element slices with ordinary values only: integers from -100 to 100
(0 to 200 if unsigned), floats from -1 to 1.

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

`wrap` copies the passed DLL to `build/passed/<name>-<hash>.dll`, and no later build writes over
it. A program you already built keeps running the port it was built with, also after a later gate
fails. To move it to a new port, gate, wrap and build again. Deleting `build/` makes it fall back
to Rust.

The DLL path is written into the file as an absolute path. Generate the wrapper on the machine
that builds and runs it, and change the `DLL` constant if you move the DLL.

## The example

`examples/loudest` finds the loudest window of a recording. The port matched the original on the
2504 inputs of seed 1. It was not faster, so the advice is `keep Rust`.

Three `bench` runs on an AMD Ryzen 9 9950X3D, Windows 11, Blood 0.0.27 (#7bcb4607), rustc 1.97.1
(nanoseconds per call, median):

| Run | Rust | Blood | Blood/Rust |
|---|---|---|---|
| 1 | 38623 | 38003 | 0.98 |
| 2 | 38982 | 38484 | 0.99 |
| 3 | 38690 | 38338 | 0.99 |

A difference this small is below the 5% the tool asks for before it says Blood is faster.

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
  Long slices are only one repeated limit or random bits, at two lengths. No slice is longer than
  131072, and two long slice parameters always have the same length.
- **Inputs where the original panics.** They are skipped. There the wrapper returns Blood's answer
  if Blood does not trap, where your Rust would have panicked.
- **Debug builds.** The comparison uses release behaviour. Arithmetic that wraps in release
  panics in a Rust debug build, and the port will not do that.
- **Crashes and hangs in your process.** `check` catches them in the child process. In the
  wrapper, a stack overflow or access violation ends your program, and a hang never returns. Only
  traps that Blood reports fall back to Rust, and a trapped call leaks the heap memory it held.
- **Other CPUs, compilers and floating-point libraries** than the ones the gate ran with.
- **Changes after `wrap`.** An existing wrapper and its DLL are not checked again. If you change
  your function, the port, Blood or rustc, run `gate` and `wrap` again. A refused `wrap` deletes
  the generated `.rs` file, but not a program already built from it.
- **Tampering.** The hashes in `report.json` and in the DLL name detect edits; they are not
  signatures.

## Tests

```sh
BLOOD_BIN=/c/path/to/blood.exe cargo test
```

They use the real compiler and check that wrong ports are refused: off by one, wrong overflow, a
narrow accumulator, a trap on the empty slice, an endless loop and the unedited stub.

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
