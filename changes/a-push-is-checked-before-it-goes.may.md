- **`push` in a repository's row of `lanes.toml` says what checks a push:** a list of steps, `push = [["cargo clippy --workspace
  --all-targets"], ["cargo test --workspace --no-fail-fast"]]`. The commands of one step run side by side,
  and the next step starts once each of them is over, passed or not. What a step found is printed before the next one ends.
  Without the line the manifest at the top decides: Clippy and the tests for `Cargo.toml`,
  `forge test` for `foundry.toml`, and a push names each of them that `programs` does not. An empty list checks nothing.
- **`git push -o unchecked="<why>"` sends a commit without its checks,** and its reviewers read the reason.
- **Clippy starts by hand for the manager alone where a push runs it:** `co run add` refuses it to every other member and says
  to commit and push.
- **`by_hand = "named"` in the same row leaves a member the tests that they name:** `co run add` then refuses the tests of a
  whole file, crate or repository where a push runs them, `cargo llvm-cov` too, and any command that the push has word for
  word. The manager starts any, and so does a run in front that goes `alone`; tests with `--mac` start too.
