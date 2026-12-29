- **`co run add` picks the right tests in a repository with several cargo workspaces, or with one below its top.** Before,
  a new `Cargo.lock` or toolchain file there picked nothing, and tests were named by the folders that cargo looks in, not
  by what the manifest says.
  - A `Cargo.lock`, a workspace's `Cargo.toml` and `.config/nextest.toml` run the tests of their own workspace and of
    the packages elsewhere that use it. `.cargo/config.toml` and `rust-toolchain.toml` count for all workspaces below.
  - A run keeps to the workspace that its folder lies in, and says how many tests lie in another one.
  - Two packages of one name in a repository run every test, and `co` says so.
- **`co callers` names a program as cargo does,** also where the manifest gives it a `path` of its own. A command whose code
  gives its program no name goes by the manifest too, no longer by the folder of its package.
