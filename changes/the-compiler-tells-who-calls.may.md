- **The index of who calls whom can come from the compiler:** `co-callers compile <folder> <commit> <index>` builds a Rust
  repository and has the compiler write down each function's calls, constants and types. Tests are built too, so that an
  entry point is told as tested by real calls. The folder keeps the build, and the next commit builds again what it
  reaches.
- **`co callers of` and `co callers traces` tell what is missing:** a file that does not parse, tests that do not compile,
  and code for another system, whose callers are not known.
