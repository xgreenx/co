- **What each test runs is recorded for a repository whose Rust code stands in a folder of its own too,** such as `rust/`. The
  recording failed there. Of two such folders none is taken, and it says so.
- **It is recorded with the compilers of Rust that build on LLVM 22 too,** such as 1.97. Their counters stood in a form that the recording did not read.
- **In a repository without `.config/nextest.toml` the tests are recorded one at a time.** Side by side those made for one
  process got into each other's way, and one that hung kept the recording from its end.
