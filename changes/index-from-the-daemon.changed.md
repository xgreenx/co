- **The daemon makes the index of who calls whom by itself,** for each repository of a project in `projects.toml` that has an
  open request: it compiles the newest commit of the main branch from its own copy, at the lowest priority, behind the
  queue's runs, and in a sandbox that macOS alone has: a daemon on Linux makes none. The commit holds a
  `Cargo.lock` beside its `Cargo.toml`, and its packages are such as everybody may fetch, from a registry or by git. A branch is answered by that index and its changed files.
  A commit whose code does not compile is tried once by each version of `co`; any other failure is tried again after an hour. The workflow `callers.yml` is no longer read,
  and may go. Where there is no index, one line says why: `no call paths: …`; of a repository without Rust code
  only `co callers of` says so.
