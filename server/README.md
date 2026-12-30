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
- **Its parts are timed:** `took <n> ms: …` for the folder and for the files, on `send.sh`'s error output, and the seconds of the command
  in the last line.
- **What comes back** is the log and the exit code. What the command writes stays there.
- **The log is strangers' text.** Take terminal escapes out before anybody reads it.

## A run by the program

A server that has `/home/dev/programs/<commit>/co` for the commit that the calling `co` is built from runs `co server run` in place of the scripts. It works in the same folders, under the same locks and limits, and with the same exit codes, so both ways may serve one branch in turn. One connection carries all of it:

| From | What |
|---|---|
| the caller | one line of JSON: `repo`, `branch` and `command` |
| the server | `waits 1` each minute while another run has the folder, then `holds <tree>`, or `holds nothing` |
| the caller | `<tree> <size>` and a pack of git's with what that tree lacks |
| the server | `took <ms> <ms>` for the folder and for the files, `begins`, then what the command says |

- **The end** is the exit code alone, so nothing that a command prints counts as one: 252 for the time, 253 for the memory, 255 for a lost run, 254 for a command's own of these three, and 2 after a line `refused: <why>`.
- **A server without that program** says `lacks the program`, and the scripts take the run. The order `co-lints program <commit>` below builds it.
- **The program counts as used** at each run: it renews the time of its folder.

## Reading a commit for the lints

`co callers make` reads a commit with the compiler, and the lints of `co` go by what it writes. The server does that beside the tests of the same branch, in a folder of its own, `/home/dev/work/.lints/<owner>.<name>/<branch>`. Four such builds run at a time, one in each folder; `readings` in `run.sh` holds the number, and a server with less memory than 125 GB takes a smaller one. One that lacks memory ends with no answer, so its commit counts as not read. Four orders in the place of a command:

| Order | Files | What it does |
|---|---|---|
| `co-lints program <co>` | those of that commit of `xgreenx/co` | builds `co` and its clippy, and keeps both in `/home/dev/programs/<co>` |
| `co-lints make <co> <commit> [words]` | those of the commit | reads the commit with that `co`; more words go to `co callers make`. A commit that was read before by the same words ends the run before it takes files |
| `co-lints give <co> <commit> [words]` | none | prints the answer's bytes and nothing else, straight from `build-run`; exit code 3 where there is none |
| `co-lints forget <co> <commit> [words]` | none | lets that answer go, so the next `make` reads the commit anew |

- **`<co>` and `<commit>`** are whole commits, `<commit>` the one that the caller knows: the server commits the files anew under another name.
- **One path for all:** the build is at `/home/dev/reading/build` for each branch, and the program at one path for each clippy. So a new branch compiles no package again that the folder it began with holds.
- **An answer** lies in `/home/dev/answers/<owner>/<name>/<commit>/`, by the `co`, the system and the words that made it. A run sees the answers and the programs, and can write neither. A build that failed, or that another try may complete, leaves none: its log says why.
- **Clean both folders** by the age of their files: nothing here removes any.

## Setting it up

- **A user `dev`** without sudo, whom one key opens. Give it a name and an email in git's settings: each run commits its files. `BUILD_SERVER`, the folder that `send.sh` reads, holds that key as `run-key`, the server's `address` and its `known_hosts`, where the server is named `build-server`.
- **`run.sh`** as `/usr/local/bin/build-run`, with `bubblewrap`, `git`, `rsync` and systemd 253 or later. `dev` needs a systemd manager of its own, which `dbus-user-session` and `loginctl enable-linger dev` bring; without it each run is refused. Ubuntu keeps `bwrap` from working without root until `kernel.apparmor_restrict_unprivileged_userns` is 0.
- **`/usr/local/bin/build-repositories <owner>/<name> <command>`**, a script of your own: it sets what a repository needs, such as its version of Node, brings its packages, and starts the command. `MADE` names a folder for its notes, which stays as long as the branch's.
- **To read commits for the lints**, on x86-64 alone: Rust by `rustup`; `typescript` with a link to `node`, as `npm install --prefix ~/.local/share/co-typescript --ignore-scripts typescript@7.1.2 && ln -sfn "$(command -v node)" ~/.local/share/co-typescript/node` lays them; and by `svm install`, as `dev`, each version of solc that a project names. Without one of them a commit that needs it stays unread. `[reads]` in `compiles.toml` names folders of your own machine, which the server does not get: keep a repository whose build reads one in `here`.
- **From outside** let in port 22 alone: tests start servers there.

## Who can read and change what

All runs are the user `dev` and have internet. So a run can read and change the folder of another branch and the caches of packages. Run nobody's code there whom you do not trust with that. If a package turns out hostile, set the server up anew and save nothing from it.
