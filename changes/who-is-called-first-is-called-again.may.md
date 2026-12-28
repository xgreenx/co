- **Whoever is called first for a kind of file is called again when it changes:** an entry of `[[always_read_by]]` in
  `second-look.toml` may name `importance`, beside `files` or in their place. Its files are then those that the
  `[[review.path]]` tables of `routing.toml` give that importance. One that `routing.toml` does not have is refused, and
  so is an entry with neither.
