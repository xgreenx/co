- **A company writes what a model costs:** a row of `build/prices.toml` adds a model or takes the place of the list price that
  `co` has for it, and a change counts without a start. `co usage --prices` prints what counts. Claude Code's own count, at the
  vendor's list price, stays in what a job of `co agent` and a reading cost, and in the limit that ends a session.

  ```toml
  [page.own]
  url = "https://example.com/models"
  read = "2026-01-31"

  [model."acme-small"]
  page = "own"
  card = { input = 0.5, write_5m = 0.0, write_1h = 0.0, read = 0.1, output = 2.0 }
  ```
