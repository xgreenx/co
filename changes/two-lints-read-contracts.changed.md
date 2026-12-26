- **`co pr link` asks about a contract's setter that loosens a check:** one that changes a value which another function
  checked before it stored something, and doesn't look at that itself. The lint is `loosened-check` in `lints.toml`.
- **It asks about nine classic holes of a contract:** a call or a token transfer whose failure nobody sees, a
  `delegatecall` to an address of the caller's choice, `selfdestruct`, `tx.origin` in a condition, `msg.value` in a loop,
  tokens taken from an address the caller names, chance taken from the block, and several texts hashed side by side.
  The lint is `contract-hole`.
- **Both read what solc prints of the syntax of both sides,** in a few seconds, and build nothing. They need the solc that
  `foundry.toml` names, as forge keeps it, and the libraries in the working folder, a clone that holds the change.
  Without them `co pr link` says what did not read. Both start as `told`.
- **No compiler starts where a commit of somebody outside the company is in the change, or in what it goes into,** and
  the repository's default branch lacks it: `co pr link` says so. The clone's `origin` has to be that repository. A commit is ours by its address: the clone's own, or the one GitHub gave the owner or the App.
