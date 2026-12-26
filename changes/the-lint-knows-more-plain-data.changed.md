- **`co-lints` names fewer functions that can't move onto a type:** a function that a macro gets by name, as in
  `entrypoint!(process)`, and one that takes `Pubkey`, `serde_json::Value`, `toml::Value` or `toml::Table` first. A type of
  your own called `Value` or `Table` stays an object.
  A function that takes an object by value and gives one of the last three is named now, as one that gives a `String` is.
