- **The lints of Rust and the call paths come from one build of a request's head:** the daemon compiles each open
  request with a clippy that `co` carries, in a folder kept for that request, so a new commit compiles only what it
  changed. The lints read what the compiler knows, and no longer the text of the changed files. Until the build is
  there, both say that they wait for it, and `gh pr ready` leaves the request a draft; one that no open task links has no
  build, so it goes through.
- **Tests, entry points and the names of commands, options and fields come from the compiler too:** `co callers uses`
  says "not built yet" until the change has its build, names each changed file that the compiler never saw, and tells a
  route named by a constant by its path.
- **Every project of Rust is compiled by version 1.100.1,** whatever toolchain it names.
- **The author of a request hears once of each head that does not compile,** or whose tests alone do not, with the first
  error and the compiler's version. A draft is passed over, and so is what the commit that the branch began from does not
  compile either.
- **A build that failed for now,** by a full disk for one, is tried again after an hour; the lints of Rust wait for it and
  say why. They name each changed file that the compiler did not read.
- **A request from outside the company, one from a fork too, is compiled in a sandbox** while no build of ours is due: a
  build of ours stops it, and it goes on later. Each new commit begins from a copy of main's build, and a draft waits until
  it is ready. A build is tried again only after such a stop, or where this machine has no network either. `co pr diff` ends
  with what the lints of Rust find in it, or why it was not compiled, for its reviewer to post.
