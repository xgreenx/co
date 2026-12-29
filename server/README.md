# The build server

A rented machine (Ubuntu 24.04) that runs builds and tests, each in a folder that stays with its branch, so a run compiles only what changed since the one before. Whoever rents the machine out can read everything on it. No key, token or sign-in lies there.

| Part | What it does |
|---|---|
| `files.sh` | on the machine that asks: lays the files of a git tree and its submodules into a folder |
| `send.sh` | on the machine that asks: brings files there, starts the command, prints what it says and ends with its code |
| `run.sh` | on the server, as `/usr/local/bin/build-run`: takes the branch's folder, waits for the files, runs the command |
| `test.sh` | what the three do, with stand-ins for ssh, rsync and, on Linux, bwrap and systemd-run |

## A run

`send.sh` reads its order from its input and ends when that ends, with the command there:

```
<number of words>
<owner>/<name> <branch> <command> [its words]     each word ended by a zero byte
<size of the tar>
<the tar with the files>
```

It prints `waits 1` each minute while another run has the folder, `started 1 <word>` when the command begins, what the command says, and as the last line `ended <word> <code> <seconds>`. The word is new for each run and unknown to the command. `refused: <why>` says that the order cannot run there. Without `ended` or `refused` the run was lost: the exit code is 255.

- **The files** are those of the tree and of its submodules, byte for byte. Ignored files are in no tree. No setting of the clone counts, so a filter named there starts nothing. The caller searches the files for keys first.
- **The folder** is `/home/dev/work/<owner>/<name>/<branch>`, a git checkout. rsync compares by content, so a file that is equal keeps its time and is not built again. What the tree no longer has goes, and so does what a run wrote and the repository does not ignore; what was built stays.
- **A new branch** begins with a copy of the folder that its repository used last, of those in which nothing runs and whose last run got as far as its command. Every folder is built at the path `/home/dev/checkout`, so what one has built counts in its copy.
- **One run at a time** in a folder; a second one waits. Other branches go beside it.
- **Old folders** stay until something of yours removes them. `<branch>.lock` has the time of the last run; take that lock first, then remove `<branch>`, `<branch>.made` and `<branch>.names`.
- **Limits:** 30 minutes, and 40 % of the machine's memory for each run, so one that takes too much ends alone. Three or more can still take too much together: the kernel then ends a process of one of them, and that run counts as lost, not as over its limit. A run can't raise its limit. `/tmp` is the run's own, in memory.
- **The exit code** is the command's, with 254 for its 252, 253 and 255. `ended <word> memory <seconds>` or `ended <word> time <seconds>` says that this limit ended the run.
- **What comes back** is the log and the exit code. What the command writes stays there.
- **The log is strangers' text.** Take terminal escapes out before anybody reads it.

## Setting it up

- **A user `dev`** without sudo, whom one key opens. Give it a name and an email in git's settings: each run commits its files. `BUILD_SERVER`, the folder that `send.sh` reads, holds that key as `run-key`, the server's `address` and its `known_hosts`, where the server is named `build-server`.
- **`run.sh`** as `/usr/local/bin/build-run`, with `bubblewrap`, `git`, `rsync` and systemd 253 or later. `dev` needs a systemd manager of its own, which `dbus-user-session` and `loginctl enable-linger dev` bring; without it each run is refused. Ubuntu keeps `bwrap` from working without root until `kernel.apparmor_restrict_unprivileged_userns` is 0.
- **`/usr/local/bin/build-repositories <owner>/<name> <command>`**, a script of your own: it sets what a repository needs, such as its version of Node, brings its packages, and starts the command. `MADE` names a folder for its notes, which stays as long as the branch's.
- **From outside** let in port 22 alone: tests start servers there.

## Who can read and change what

All runs are the user `dev` and have internet. So a run can read and change the folder of another branch and the caches of packages. Run nobody's code there whom you do not trust with that. If a package turns out hostile, set the server up anew and save nothing from it.
