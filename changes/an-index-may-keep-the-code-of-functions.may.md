- **The index of a repository can keep the code of each Rust function,** for checks that follow a value or the order of calls:
  `functions = ["<owner>/<name>"]` in `build/compiles.toml`. This machine then makes its indexes, and a build after a change takes
  about twice as long. Commits that hold the same crate share its file, and a repository's files take 2 GiB at most beside what
  its open pull requests need.
