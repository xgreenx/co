- **`co cargo`, `co forge` and their stand-ins start the same light commands at once, and refuse the rest that the queue
  does not start:** a stand-in no longer starts `cargo install` or `cargo package`. The refusal names the way on. cargo's
  `add`, `remove`, `update`, `generate-lockfile`, `fetch`, `clean`, `info` and `search` and `forge fmt` are light now.
- **A light command starts a copy of the program that the daemon keeps,** with the toolchain of the folder and a
  `CARGO_HOME` of the sessions' own. A `+toolchain` word is refused: leave it out.
- **`~/.cargo/bin` and `~/.foundry/bin` leave the PATH of a session.** A folder of links reaches their programs, but not
  cargo, forge, rustup and foundryup.
