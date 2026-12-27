- **`co-callers compile --fenced <folder> <commit> <index>` compiles in a sandbox of macOS:** the packages come by https alone,
  and the build has no network. It reads the compiler, the code and the packages, writes into its own folder, and ends past
  30 minutes, 8 GB of memory, 256 processes or 12 GB of disk. `.cargo` is left out but for the variables of its `[env]`, and
  of `rust-toolchain.toml` all but the version it names. `--others` is for code that other people write: names are cut, and
  none of the compiler's words is told.
