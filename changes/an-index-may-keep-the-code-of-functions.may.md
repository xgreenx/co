- **The index of a repository can keep the code of each Rust function,** for checks that follow a value or the order of calls:
  `functions = ["<owner>/<name>"]` in `build/compiles.toml`. A build after a change takes about twice as long.
  Where another machine reads the repository, the code comes from there with the index, those files alone that this machine lacks.
  Commits that hold the same crate share its file. The files of a repository's own commits take 2 GiB at most
  beside what its open pull requests need, and so do those of the changes that commands point at, and those of each pull request
  from outside. Set the key once this version serves, and take it out before you go back: an older one reads nothing of a
  `compiles.toml` that has it.
