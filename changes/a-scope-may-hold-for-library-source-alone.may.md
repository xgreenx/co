- **A scope of `scopes.toml` may hold for the source of a published Rust library alone:** `library = true` reads the
  nearest `Cargo.toml` with a `[package]` above each changed file, at the head. The file counts where that package has a
  library, does not say `publish = false` or `publish = []` (`publish.workspace = true` reads the workspace's), and holds
  the file in its `src` but for `src/main.rs` and `src/bin/`. The sample's `public-item` scope now reads so: a `pub` item
  in a program asks nothing. An older `co` does not read settings with `library`.
