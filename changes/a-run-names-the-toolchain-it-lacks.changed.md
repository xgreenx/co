- **A run whose Rust toolchain is missing says so, and which command installs it.** Where `[lock]` of `shell.toml` keeps rustup's
  toolchains from a member's commands, `co run add` reads the repository's `rust-toolchain.toml` and refuses a cargo run on this
  machine that lacks the toolchain, a component or a target. A run that waited is looked at again at its turn. Where the lock
  closes nothing, rustup fetches the toolchain as before.
