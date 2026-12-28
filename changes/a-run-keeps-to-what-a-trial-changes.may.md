- **`co run add --trial` shows which test notices a line that you take out:** it runs only the tests that the trial can
  affect, held against the commit of the folder, and ends at the first that fails. Where there are none, it says so and
  starts nothing.
- **A run of whole test files keeps to the tests that the change can affect,** as a run of every test does:
  `cargo test --workspace --test <file>`. `--all "<why>"` runs all of them.
