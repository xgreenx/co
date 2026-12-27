- **`co init` makes a company of an empty folder below the home folder:** it makes the git repository and writes the
  sample company that the program carries, with the owner's GitHub login, a repository on this computer alone named
  after the folder, and the folder itself where the sample says `your-login` and `your-company`. Its settings stand in `build/company.toml`,
  beside a copy of the program in `bin/co-current` and a link to them, which git leaves out. The owner's name and
  email come from git's `user.name` and `user.email`, the login from `github.user`; without a name, a login or an
  address to commit by it writes nothing and says which `git config` to run. It commits and names the next two
  commands.
