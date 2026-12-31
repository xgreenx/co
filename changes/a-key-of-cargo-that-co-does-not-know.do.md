- **Take each key that cargo does not have out of its settings:** a light command, such as `co cargo fmt`, refuses a
  `.cargo/config.toml` of the checkout, of a folder above it or of the sessions' `CARGO_HOME` with a key at the top that `co` does not know, and
  names the file and the key. A later cargo may start a program by it.
