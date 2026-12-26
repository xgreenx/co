- **Three lints ask the author of a change:** `copied-block`, at a block of ten lines or more that the change adds and that
  stands somewhere else in the repository too, in Rust, TypeScript, JavaScript and Solidity; `growing-function`, at a
  function of TypeScript or JavaScript over 200 lines that the change makes ten or more lines longer; `untested-solidity`,
  at an error or a contract that the change adds and that no test names. Each starts as `told`.
- **A lint can compare a change with the whole repository.** Its files are read where such a lint is not `off`.
