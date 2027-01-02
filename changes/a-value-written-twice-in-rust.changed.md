- **`value-written-twice` reads Rust too.** Where a change writes a constant whose value another constant of the repository has
  already, its author is asked which one goes, or why they may differ: "`LOCKFILE` is `"Cargo.lock"`, and so is `LOCK` at
  src/compiled.rs:131".
  - A text counts under any name. A single word or a number counts only where both constants have the same name of several words, such
    as `MOST_LOAVES`: alone it stands in many places by chance.
  - A constant that only moved or got another name is not asked about, nor is one of a test or one that a trait names. A value that
    names something else, as `Duration::from_secs(60)` does, is not compared.
