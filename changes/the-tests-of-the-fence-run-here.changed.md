- **The tests that start a fence run on the company's own Mac, for each commit of `co`'s main whose checks passed:** macOS
  starts no sandbox inside another, so a session cannot run them. The daemon starts them where `version.toml` has the
  machine build the versions (`here = true`). Their programs are built in a fence and started outside of it, with an empty
  home and none of the daemon's variables. A team lead hears when other tests fail than before, or
  when others are left out since the machine has no program for them. Nothing waits for them.
- **A module `sandbox` of a test program holds such tests.** No other test runs there, and a list is not kept.
