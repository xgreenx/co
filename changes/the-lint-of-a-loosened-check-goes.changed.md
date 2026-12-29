- **The lint `loosened-check` is gone:** `co pr link` asks no more about a contract's setter that changes what another function
  checked. A `[lint.loosened-check]` in `lints.toml` still reads and does nothing; take it out.
