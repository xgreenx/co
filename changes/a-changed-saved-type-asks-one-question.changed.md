- **`stored-form` asks one question where a change alters or takes away a type that a program saves,** one that serde both
  writes and reads: does backward compatibility matter for this change? It no longer judges
  whether older data still reads.
- **`stored-unprovable` is gone.** Its row in `lints.toml` still reads and does nothing.
- **Each project is read anew once,** since the index holds less.
