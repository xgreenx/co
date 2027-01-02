# The build server

A rented machine (Ubuntu 24.04) that runs builds and tests, each in a folder that stays with its branch, so a run compiles only what changed since the one before. Whoever rents the machine out can read everything on it. No key, token or sign-in lies there.

| Part | What it does |
|---|---|
| `co server run` | takes one order over ssh: the branch's folder, the files, the command in its fence, its log and its code |
| `co server picked` | prints the names of the tests that a run keeps to, from the list of those it built; the script of a run asks it |
| `install.sh` | builds that program there from the files of a commit; `co` sends the script along |

## A run

Each `co` calls the program that is built from its own commit, `/home/dev/programs/<commit>/co`. One connection carries all of a run:

| From | What |
|---|---|
| the caller | one line of JSON: `repo`, `branch`, and under `asks` one of the orders below |
| the server | `waits 1` each minute while another run has the folder, then `holds <tree>`, or `holds nothing` |
| the caller | `<tree> <size>` and a pack of git's with what that tree lacks |
| the server | `took <ms> <ms>` for the folder and for the files, `begins`, then what the command says |

An order to run holds the command's `words` and its repository's `row` of `server.toml`, over the usual one, with the parts that these words need. It is `null` where the table has no `[usual]`: the machine's script then sets what the repository needs.

The caller keeps its input open while the run is wanted: when that ends, the command ends too.

- **The end** is the exit code alone, so nothing that a command prints counts as one: 252 for the time, 253 for the memory, 255 for a lost run, 254 for a command's own of these three, and 2 after a line `refused: <why>`.
- **The program counts as used** at each run: it renews the time of its folder.
- **The files** are those of the tree and of its submodules, byte for byte. Ignored files are in no tree. No setting of the clone counts, so a filter named there starts nothing. The caller searches the files for keys first.
- **The folder** is `/home/dev/work/<owner>/<name>/<branch>`, a git checkout. A file that is equal is not written, so it keeps its time and is not built again. What the tree no longer has goes, and so does what a run wrote and the repository does not ignore; what was built stays.
- **A new branch** begins with a copy of the folder that its repository used last, of those in which nothing runs and whose last run got as far as its command. Every folder is built at the path `/home/dev/checkout`, so what one has built counts in its copy.
- **One run at a time** in a folder; a second one waits. Other branches go beside it.
- **Old folders** stay until something of yours removes them. `<branch>.lock` has the time of the last run; take that lock first, then remove `<branch>` and `<branch>.made`.
- **Limits:** 30 minutes, and 40 % of the machine's memory for each run, so one that takes too much ends alone. Three or more can still take too much together: the kernel then ends a process of one of them, and that run counts as lost, not as over its limit. A run can't raise its limit. `/tmp` is the run's own, in memory.
- **What comes back** is the log and the exit code. What the command writes stays there.
- **The log is strangers' text.** Take terminal escapes out before anybody reads it.

## The program of a version

A server without the program of a commit says `lacks the program`. The daemon alone brings it: at its own start, and when a run or a reading hears that it is missing. It sends `install.sh` over the ssh call, with the commit's files as a tar on its input. That builds `co` and its clippy behind the fence and within the memory limit of a run, in a folder that keeps what was built, and puts them into `/home/dev/programs/<commit>` once they are whole. A run waits meanwhile and goes there once more. If the build fails, the run says why.

## Reading a commit for the lints

`co callers make` reads a commit with the compiler, and the lints of `co` go by what it writes. The server does that beside the tests of the same branch, in a folder of its own, `/home/dev/work/.lints/<owner>.<name>/<branch>`. Four such builds run at a time, one in each folder; `AT_ONCE` in `crates/co-run/src/server/reading.rs` holds the number, for a server with 125 GB of memory. One that lacks memory ends with no answer, so its commit counts as not read. The orders under `asks`:

| Order | Files | What it does |
|---|---|---|
| `run` | those of the run | runs these words |
| `read` | those of the commit | reads the commit; `words` go to `co callers make`. A commit that was read before by the same words ends the run before it takes files |
| `give` | none | prints the answer's bytes and nothing else; exit code 3 where there is none |
| `code` | none | packs the files of the functions' code that it names and that lie beside the answer, and prints them; one that is not there is left out |
| `forget` | none | lets that answer go with the files beside it, so the next `read` reads the commit anew |

- **`commit`** is the one that the caller knows: the server commits the files anew under another name.
- **One path for all:** the build is at `/home/dev/reading/build` for each branch, and the program at one path for each clippy. So a new branch compiles no package again that the folder it began with holds.
- **An answer** lies in `/home/dev/answers/<owner>/<name>/<commit>/`, by the `co`, the system and the words that made it. A run sees the answers and the programs, and can write neither. A build that failed, or that another try may complete, leaves none: its log says why.
- **Clean both folders** by the age of the folder of each commit, and take that folder whole: nothing here removes any but the files of the functions' code beside an answer, which each reading of the repository lets go after an hour. Each use of a program renews the time of its folder, not of its files.

## Setting it up

`co server prepare <user>@<address>` sets up an empty Ubuntu 24.04 on x86-64 by [`server.toml`](../crates/co-fixtures/build/server.toml), and `co server check` prints what the machine lacks, each with the command that brings it. Both may run at any time.

- **Before the first time:** name the folder of the machine's keys as `machine` under `[leaves]` in `lanes.toml`, and have a key of yours let you in as root, or as a user who becomes root without a password. A key that lies in that folder as `key` is taken before the account's own.
- **The fingerprint:** `prepare` shows the machine's, and waits for your yes. Compare it with the one in your provider's panel. A script gives that one with `--fingerprint`.
- **What each machine gets:** the user `dev` without sudo, whom the folder's `run-key` alone opens; a systemd manager of its own; the packages of a run's fence; Rust by `rustup` and a C compiler, which build the program of a version; a firewall that lets in port 22 alone; updates by themselves, with a restart at 5:00 where one needs it.
- **What `server.toml` adds:** packages, Rust toolchains, tools with their checksum, and needs in your own shell lines.
- **What the runs of a repository need** stands in `[usual]` for all, and in the repository's row: tools and variables, an empty database, and what `made` makes, such as its packages. The file's own lines say what each key means. A version that the machine lacks keeps the run on your computer.
  - **`made`** runs in the fence of the run, before its command, and its time counts to the run's. A line `== <what runs>` in the log stands before each.
  - **Without `[usual]`** the script that `starts` names sets all that. It gets `<owner>/<name> <command>`, and `MADE` names a folder for its notes.
  - **`alone`** is waited for before the run begins, so the wait counts to no limit. The lock is `/home/dev/work/<name>.alone`.
- **A machine that you set up by hand** keeps its key: run `prepare` for it once. Until then `check` can't say who else than the runs may sign in.
- **Another machine** is set up beside the old one, in the folder's `next`, and takes its place once it lacks nothing. Until then runs go to the old one.
- **To read commits for the lints**, on x86-64 alone, `server.toml` needs two more: `typescript` with a link to `node`, as `npm install --prefix ~/.local/share/co-typescript --ignore-scripts typescript@7.1.2 && ln -sfn "$(command -v node)" ~/.local/share/co-typescript/node` lays them, and by `svm install` each version of solc that a project names, both as `dev`. Without one of them a commit that needs it stays unread. `[reads]` in `compiles.toml` names folders of your own machine, which the server does not get: keep a repository whose build reads one in `here`.
- **Nothing clears old folders:** a machine set up by the table alone keeps every branch's folder, each commit's answer and each version's program until you remove them. Watch its free room; [A run](#a-run) says what may go, and how.

## Who can read and change what

All runs are the user `dev` and have internet. So a run can read and change the folder of another branch and the caches of packages. Run nobody's code there whom you do not trust with that. If a package turns out hostile, set the server up anew and save nothing from it.
