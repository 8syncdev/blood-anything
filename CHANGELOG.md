# Changelog

## 0.1.0 (unreleased)

- `doctor`, `new`, `check`, `bench`, `gate` and `wrap` for scalar and slice functions.
- `examples/loudest`.
- `--help`, `-h`, `<command> --help` and `--version`.
- Agent skill in `skills/blood-anything/`.
- Sponsor button and notes on how the project was built.
- `wrap` points at a copy of the passed DLL named after its hash, so a later gate cannot change an
  app that is already built.
- `wrap` refuses when `meta.txt` or the chosen function changed after the gate.
- The `unsafe` refusal reads whole files, including `.blood` files under `build/`.
- Killing the tool on Windows also kills the processes it started.
- `check` also compares on slices of 65536 and 131072 elements.
- A port may not touch files, the network or the clock: `caps: []`, an allow list of what a port
  may name, `provide` and `need`, and a check of what the built DLL imports.
- `new` accepts functions that return `usize` or `isize`.
- Timing no longer takes minutes when one side is far slower than the other. It prints a line
  before it starts and stops sampling after 30 seconds.
- A Rust original that is too slow is reported with the input and the time waited.
- Project page in `site/`, written in Blood with blood-web, and pictures in the README.
- New logo, dark project page with motion that respects reduced-motion settings, and a policy that
  blocks every script on it.
- `new` takes along the helpers, constants and types of the same file that the function uses, and
  notices when one of them changes.
- `new` refuses a function whose copy could behave differently: names hidden behind `use ..::*` or a
  macro, `cfg` and other build-time macros, and every `static` that can change between calls.
- `scan` lists the functions of a project that can be ported, and counts why the others cannot.
- `&str` parameters. The port gets the UTF-8 bytes, and the inputs include white space outside ASCII,
  joining marks and characters of every length.
- Functions that return a `String` or a `Vec` of numbers or bools. The port writes to a buffer and says
  how much room the result takes.
- `check` also tries the strings, chars and numbers written in the original.
- `SECURITY.md` and private vulnerability reports.
- `scan --report` prints the obstacles as counts for an issue, without the names of your files,
  functions and types.
- `recheck` checks every port under `blood/` again, for example after a new Blood release.
- `CONTRIBUTING.md`, issue forms, and a skill with which an agent improves the tool itself.
