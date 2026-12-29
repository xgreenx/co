- **Set the build server up anew before you take this version:** `server/README.md` says how. It is a plain machine with a folder for
  each branch, which stays with all that was built in it, and without images, recipes or virtual machines. Put its key as `run-key`
  beside `address` and `known_hosts` in the folder that `machine` names. A run starts on this machine where the server does not answer.
- **Take `programs` and `pins` out of `[leaves]` in `lanes.toml`: they are read no more.** Each command that the queue starts goes to
  the other machine, with every word as it is: names with spaces, `|`, `*` and `$` too. New packages and moved submodules go as well.
  What the command writes into the folder stays there and only its text comes back, so give `--mac <reason>` where you need the
  files. A word that names a place on this machine, as `/opt/tool` or `../other`, keeps the run here.
- **Nothing of a stranger's request is compiled or run by itself.** Its commits are not queued, nor work on top of them; of a
  closed request `co` knows the last commit alone, and only where the repository's runs go to another machine. The manager alone starts a run, with `--server "<why>"`, once the owner lets
  it. The daemon builds no index of such a head, nor of a request that no open task links: the lints that read text go on, and
  what they say names that the compiler's lints did not look. A team lead lets that pass by `co pr pass`.
