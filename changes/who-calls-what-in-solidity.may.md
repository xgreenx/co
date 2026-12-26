- **`co-callers solidity <folder> <commit> <index>` tells who calls what in the contracts of a Foundry project:** each
  function, modifier and variable, up to the functions that somebody outside can call. It reads the tree that solc prints
  and starts nothing of the project. The folder has the commit's files with its submodules. A step whose code is chosen as a
  contract is deployed or called is marked unsure.
- **`[solc]` in `lints.toml` is needed only for a build of solc that is not an official one:** `co` knows the sums of
  those from 0.8.0 to 0.8.39, for Linux and macOS.
