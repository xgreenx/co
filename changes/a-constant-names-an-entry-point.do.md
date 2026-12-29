- **Name the constant that says what an entry point is called:** where your `callers.toml` has an `[[entry]]` with a `trait`
  whose types tell their name in a constant, add it, as `name = "NAME"`. Without it such an entry point is called by its type.
