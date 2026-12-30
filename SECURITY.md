# Security

Report a vulnerability privately through
[GitHub](https://github.com/8syncdev/blood-anything/security/advisories/new), not in a public issue.
Say which commit you used and how to reproduce it.

blood-anything builds and runs the Rust and Blood code you give it, with your rights. Its checks on
ports are not a sandbox, so read a port you did not write before you run it. The README lists what
the checks cannot catch. A way around a check that the README says it makes is worth a report.

Only the latest commit on `main` gets fixes.
