- **A new lint, `words-decide`,** names each place in Rust where code goes by the words of a text: a sentence in
  `contains`, `==`, a `match`, a list or a pattern, and each word looked for in what a program printed or an error says. It
  tells of the places that a change adds. What `FromStr`, `TryFrom` and `Deserialize` read of a text is left out. A project
  sets its mode in `lints.toml`.
