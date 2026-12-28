- **A guard of a contract is tried without its check also where only its condition changed,** that of an `if`
  around it, or that of a modifier.
  Before, only a guard with other words counted as new.
- **A refusal through a helper is a guard too:** the call below an `if` of a function that never comes back, by what the
  compiler tells of that function.
