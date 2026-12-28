- **`co run add -- cargo test --workspace` runs only the tests that the change in the folder can affect,** in every repository of
  which `co` keeps an index, committed and pushed or not. It prints how many of how many. Where the change affects none, it
  says so and starts nothing. `--all "<why>"` runs every test, with those in the comments of the code. A folder whose main has
  no index yet runs every one too, and so does a command with a `--`: the line says why.
