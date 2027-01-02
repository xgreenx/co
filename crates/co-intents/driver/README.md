# co-intents-driver

The Rust 1.101.0 compiler, which also writes down the code of each function for `co-intents`. Cargo starts it in the
compiler's place for each crate of a workspace:

```sh
rustup toolchain install 1.101.0 --profile minimal --component rustc-dev,llvm-tools
cargo build --release
```

```toml
# A cargo settings file, given by `cargo check --workspace --config <file>`.
[build]
# A cache of compiled crates answers in the driver's place, and no facts are written.
rustc-wrapper = ""
rustc-workspace-wrapper = "<this folder>/target/release/co-intents-driver"
target-dir = "<a folder of its own>"
[env]
CO_INTENTS_FACTS = "<the folder for the facts>"
```

- **One file for each crate,** `<package>.<crate>.<library, program or test>.facts`. Cargo compiles a crate again where
  it or one that it uses has changed, and its file is written anew then.
- **Take the folder of the facts and the build's folder away together:** cargo makes no crate again whose file alone is
  gone.
- **Tests** are read by `cargo check --workspace --all-targets`.

`../tests/intents/cases.hex` holds the facts of `../tests/intents/cases.rs` in hexadecimal digits. In that folder:

```sh
CARGO_PKG_NAME=cases CO_INTENTS_FACTS=<folder> co-intents-driver rustc --crate-name cases --crate-type lib --edition 2024 \
  --emit metadata --out-dir <folder> cases.rs
xxd -p -c 60 <folder>/*.facts > cases.hex
```
