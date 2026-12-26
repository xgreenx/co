- **`co pr link` asks about each new check of a contract that no test misses:** a `revert` below an `if`, a `require`, or a
  modifier that only checks, such as `onlyOwner`. The lint is `untested-guard` in `lints.toml` and starts as `told`.
- **One run on the other machine finds them.** It builds the contracts once, with a switch at each new guard, and runs
  `forge test` with each switched off in turn. The first `co pr link` adds the run, and the next one after its end asks. It
  needs the repository in `repositories` of `[leaves]`, and what the lints for contracts need. After 25 minutes it tries no
  further guard, and `co pr link` says how many are left.
- **It does not know:** a guard that only a test on a fork holds is told as missed, since a fork brings its own block. A
  function that gives back a storage or calldata pointer gets no switch.
