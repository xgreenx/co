- **Take `draft` out of `[waits]` in `times.toml`** before this version serves: no draft of a design has a clock any more, and the
  file is refused with a key that nobody knows. The version before reads the file without it too. Texts of yours that name
  `co pr propose` lose it as well.
