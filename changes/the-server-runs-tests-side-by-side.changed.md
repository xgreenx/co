- **The build server runs a `cargo test` as `cargo nextest run`** in a project that has a `.config/nextest.toml`, so the tests
  of all test programs run side by side: a whole run of this repository took 239 s in place of 332 s. The tests in the
  code's texts run after them. A command with a word that nextest reads otherwise, such as `--nocapture`, goes as it is.
