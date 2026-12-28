- **`co run add -- cargo test --workspace` runs only the tests that the change in the folder can affect,** in every repository of
  which `co` keeps an index, committed and pushed or not. It prints how many of how many. Where the change affects none, it
  says so and starts nothing. `--all "<why>"` runs every test. So does a folder whose main has no index yet: the line says why.
