- **A repository's row of `lanes.toml` may name runs that go beside others:** `beside = [{ with = "cargo clippy", run = "cargo
  test --workspace --test lints layers::" }]` adds that test with each lint, on the same files. Without it nothing changes.
