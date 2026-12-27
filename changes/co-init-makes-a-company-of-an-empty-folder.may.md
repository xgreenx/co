- **`co init` makes a company of an empty folder below the home folder:** it makes the git repository, writes the
  sample's tables that the program carries into `build/`, and its settings beside a copy of the program in `bin/`, which
  git leaves out. The owner's name and email come from git's `user.name` and `user.email`, the login from
  `github.user`; without a name or a login it writes nothing and says which `git config` to run. It commits and names
  the next two commands.
- **`[store] writer` of `approvals.toml` may be left out:** the company's main checkout then writes its task store. The
  sample names none.
