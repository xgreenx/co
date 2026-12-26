- **The index of calls reads each Rust workspace of a repository,** wherever its folder lies: one for each `Cargo.toml`
  with a `Cargo.lock` beside it. It names a workspace below the top that does not compile, and reads the others.
