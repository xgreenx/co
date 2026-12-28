- **`co init --project` sees where a clone comes from.** One whose `origin` is on GitHub is worked on there, under its name
  at GitHub, and `co init` writes the account that `gh` is signed in with as the owner's `login`. Before, it became a project
  of this computer, and its pull requests were refused. To work on such a clone without GitHub, rename its remote:
  `git remote rename origin upstream`.
- **A project of another host is told that nothing is pushed:** at `co init` and at each `co change merge`, with the command
  that pushes.
- **`co init` takes a folder or an owner of any name,** `your-company-2` and quotes too.
