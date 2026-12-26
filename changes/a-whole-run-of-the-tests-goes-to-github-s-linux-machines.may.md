- **A run of every test goes to GitHub's Linux machines,** where `lanes.toml` has `[leaves.whole."<owner>/<repository>"]` with the
  start of its branches and the name of the job that lists the tests. `co run add -- cargo test --workspace` pushes the files to a
  public branch of the run's own, the jobs share the tests, and the run has one end. It takes no place at the other machine. Files
  that GitHub does not show yet go there with `--public` alone; what may not go is run by the other machine, and the queue says why.
- **GitHub's answer is read from several jobs:** `<name>, 1 of 3` to `3 of 3` answer for the job `<name>` that `ci` names.
- **A run for GitHub's Mac takes no place at the other machine either:** it only waited there for GitHub.
