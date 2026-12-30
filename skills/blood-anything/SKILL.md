---
name: blood-anything
description: Port a single Rust function to Blood behind a C ABI and compare it with the original using the blood-anything CLI. Use when asked to port, rewrite or try a Rust function in Blood, or to check that a Blood port behaves like its Rust original. Not for cryptography, TLS or money calculations.
---

# Port a Rust function to Blood

## Use it when

- One self-contained, top-level Rust function takes scalars or `&[T]` of scalars and returns a
  scalar. `new` refuses anything else; do not reshape the user's code to get past it.
- Windows x64, with the `blood-anything` binary built.

## Do not use it for

Cryptographic code, TLS, or anything that computes, moves or stores money. Blood is pre-alpha and
a passing gate only covers the inputs it tried. Say so and keep Rust.

## Loop

1. `blood-anything doctor`. Fix what it reports as `MISSING` before going on.
2. `blood-anything new <name> --from <file.rs> --fn <fn>`, from the directory that will hold
   `blood/`.
3. Learn Blood before writing it: run `blood guide` (then `blood guide language`,
   `blood guide ownership`, `blood guide traps` as needed), and read Blood's own skill at
   `share/blood/skill/SKILL.md` in the Blood install directory. Do not guess syntax from Rust.
4. Write the port in `blood/<name>/port.blood`. Keep the `@export` line and the signature.
   Blood traps on integer overflow where a Rust release build wraps: use `@overflow(wrap)` only
   where the original relies on wrapping.
5. `blood-anything gate <name>`.
6. On failure, read the shrunk input it prints, explain why the two sides differ, then fix the
   port. To repeat the run: `blood-anything check <name> --seed <n> --cases <n>`.
7. When the gate passes, read its verdict, then `blood-anything wrap <name>`.

`check` and `bench` run the comparison and the timing on their own. `check`, `bench` and `gate`
accept `--seed`, `--cases` and `--timeout-ms`.

## Stop rules

- `keep Rust` means keep Rust. Tell the user plainly; do not present the port as a speed-up, and
  do not rerun until a lucky timing appears.
- Never weaken a test to get a pass: no fewer `--cases`, no changed seed to dodge an input, no
  longer timeout to hide a hang, no edit to `report.json`.
- Never change the Rust original, or the copy in `original.rs`, to match the port.
- After 5 failed fix rounds, stop and report the last failing input and what you tried.
- `port.blood` may not use `unsafe`, `std.Unsafe`, `extern` or other packages.

## Report to the user

State the inputs compared and skipped, the seed, the verdict with both timings, and the machine.
If inputs were skipped because the original panicked, say the port is not tested there. A passing
gate is evidence about the inputs tried, not about all inputs.
