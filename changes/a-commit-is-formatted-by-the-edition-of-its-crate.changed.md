- **`co git commit` formats a file by the edition of its crate,** as `cargo fmt` does. It went by the `edition` of
  `rustfmt.toml`, so where the two differ the commit held imports in an order that `cargo fmt --check` refuses.
