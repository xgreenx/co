- **solc starts only where `lints.toml` names the sum of its file:** `[solc]` holds, for each version, the sha256 of every
  file that may be it, one for each kind of machine: `"0.8.33" = ["<64 hex digits>"]`. Without a match the lints for
  contracts read nothing, and `co pr link` says which sum the file has. The key is for this version of `co` and later ones.
