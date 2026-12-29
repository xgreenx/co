- **A failed run names its failed tests in Python, TypeScript, JavaScript, Go and Solidity too,** as pytest, unittest, vitest,
  jest, `node --test`, `go test` and forge print them. A row of `tests.toml` says it for another program: `failed`, a pattern
  whose first group is the test's name. Of vitest, jest and `node --test` it names the
  test's file, never the test. The tests that `node --test` ran are counted too.
