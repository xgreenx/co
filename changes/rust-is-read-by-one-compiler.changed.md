- **The lints of Rust and the call paths come from one build of a request's head:** the daemon compiles each open request
  with a clippy of its own, in a folder kept for that request, so a new commit compiles only what it changed. The lints
  read what the compiler knows, and no longer the text of the changed files. Until the build is there, both say that
  they wait for it.
- **Every project of Rust is compiled by version 1.100.1,** whatever toolchain it names.
- **The author of a request hears once of each head that does not compile,** with the first error. A draft is passed over,
  and so is every request while the main branch does not compile.
- **A request from outside the company is compiled too, in a sandbox:** `co pr diff` ends with what the lints of Rust find
  in it, or that it does not compile, for its reviewer to post.
