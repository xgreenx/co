- **`co init` makes a company of an empty folder below the home folder:** it makes the git repository and writes the
  sample company that the program carries, with a repository on this computer alone named after the folder, and the
  folder itself where the sample says `your-company`. Its settings stand in `build/company.toml`, beside a copy of the
  program in `bin/co-current` and a link to them, which git leaves out. The owner's name comes from git's `user.name`,
  the address is the one git signs a commit with; without a name or an address it writes nothing and says which
  `git config` to run. A git older than 2.42 is refused before anything is written, with where to get a newer one. It needs no account at GitHub and names none. It commits, with the version of `co` in the message,
  and names the next two commands.
