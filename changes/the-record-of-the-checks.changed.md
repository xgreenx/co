- **The daemon keeps what its checks told in `watch-told/company-checks.json`:** `checks.json` stays as 0.3.0 left it, so
  that version still reads it on a way back. After the update each row of `checks.toml` runs once, whenever it last ran.
