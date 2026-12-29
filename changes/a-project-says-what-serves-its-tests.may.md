- **A project says what serves its tests alone:** `[tests]` in its `callers.toml`, with patterns of `files` and the `features`
  that only tests switch on. The version before refuses a file with it.

  ```toml
  [tests]
  files = ["checks/**"]
  features = ["test-helpers"]
  ```
