- **Install the toolchain that reads your code of Rust** on the machine of the daemon before the update,
  `rustup toolchain install 1.100.1 --profile minimal`. Without it no request gets the lints of Rust or call paths, and a
  request from outside that was tried without it gets them only with its next commit.
