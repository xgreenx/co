- **The report of pinned versions works for any two places:** `places = ["staging", "production"]` under `[versions]` in
  `page.toml` names them. Without it they stay `testnet` and `mainnet`, and `versions.read` answers with their names.
