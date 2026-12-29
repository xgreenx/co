- **A run of whole test files or crates keeps to the tests that the change can affect,** as a run of every test does:
  `cargo test --workspace --test <file>` and `cargo test -p <crate>`. The tests in the comments of a crate's code don't run
  then. `--all "<why>"` runs all of them.
