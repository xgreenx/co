- **A project says which calls of its packages write to a chain, or wait for that:** `sends` in a `[[package]]` or `[[module]]`
  of its `callers.toml`. `ask-in-loop` names no loop of them, since each has to be sent by itself. A row
  with one call in both `calls` and `sends` is refused. The version before refuses a file with that key.

  ```toml
  [[package]]
  name = "acme_chain"
  calls = ["balance"]
  sends = ["transfer"]
  ```
