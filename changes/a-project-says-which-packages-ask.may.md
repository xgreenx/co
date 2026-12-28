- **A project says which of its packages ask a network or a database:** a row in its `callers.toml`, with the crate that
  defines the call and the calls that ask. A project's row takes the place of ours for the same crate, and one without
  `calls` says that the crate asks nobody. The version before refuses a file with such a row.

  ```toml
  [[package]]
  name = "aws_sdk_kms"
  calls = ["send"]
  ```
- **`ask-in-loop` names a package that it does not know:** where a loop calls one that leads to a socket, the list of what to
  look at by hand has the call and its place. A Rust package over the standard library's plain sockets, and every package of
  TypeScript, is still passed over in silence.
