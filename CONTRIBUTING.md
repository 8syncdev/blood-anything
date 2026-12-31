# Contributing

Bug reports, ideas and code are welcome, from people and from people working with coding agents.
Vietnamese and English are both fine.

## No code needed

- **Tell us what stops your code.** `blood-anything scan src --report` prints how many functions
  each obstacle blocks. It hides the names of your files, functions and types, and sends nothing.
  Read it, then paste it into an
  [obstacles issue](https://github.com/8syncdev/blood-anything/issues/new?template=obstacles.yml).
  Larger numbers get worked on first.
- **Tell us what broke with a new Blood.** Set `BLOOD_BIN` to the new release and run
  `blood-anything recheck` in the directory that holds `blood/`.
- **Report a wrong pass.** A port that passes the gate and still behaves differently is the most
  serious bug here. Send a small Rust function, the port and the input. No private code, please.

## Code

1. Pick an issue, or open one first if the change is large. Say in the issue that you are on it.
2. Write the failing test first: a unit test beside the code, or an end-to-end test in
   `tests/gate.rs`.
3. Make the smallest change that passes it.
4. Run all of these on Windows x64 with Blood 0.0.27:

   ```sh
   cargo fmt --check
   cargo clippy --all-targets -- -D warnings
   BLOOD_BIN=/c/path/to/blood.exe cargo test
   ```

5. Add a line to `CHANGELOG.md` and open a pull request.

GitHub runs the first two and the unit tests. It does not have Blood, so the end-to-end tests run
on your machine and again on the maintainer's before a merge.

## With a coding agent

`skills/improve-blood-anything/` gives an agent the same loop: measure, choose the largest
obstacle, write the failing test, fix it, prove it, open a pull request. Say in the pull request
that an agent wrote it. You are the author: read the diff before you send it. A person decides
every merge.

## What will not be merged

- A gate that accepts more by checking less: fewer inputs, a longer timeout to hide a hang, a
  weaker comparison, or a test changed to match a wrong result.
- A wider allow list in `src/policy.rs` without a test showing that files, network and clock stay
  out of reach.
- Speed claims without the command, machine and versions that produced them.
- New dependencies, unless the issue agreed on one.

## Bugs in Blood itself

blood-anything is not made by Anomaly, the authors of Blood. If a few lines of Blood alone show
the problem, without this tool, search the [Blood repository](https://github.com/anomalyco/blood)
and follow its own rules for reports. Reproduce it by hand first. Do not send unread agent output.
