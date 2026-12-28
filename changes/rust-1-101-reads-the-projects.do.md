- **Every project of Rust is compiled by version 1.101.0,** whatever toolchain it names. Each main branch and each open request is read anew once.
- **On a machine that is no Mac with Apple's chip, install it** before the update, where the daemon runs:
  `rustup toolchain install 1.101.0 --profile minimal`. Without it no request gets the lints of Rust.
