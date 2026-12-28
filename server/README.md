# The build server

A rented machine (Ubuntu 24.04) that runs the builds and tests of public repositories, each job in a throwaway virtual machine. Whoever rents it out can read everything on it, so nothing lies there whose loss would hurt: no key, token, message or private code.

## What runs where

| Part | What it does |
|---|---|
| `setup.sh` | makes a fresh Ubuntu into the server; a second run brings it back to these files |
| `host/door.py` | all that the queue's key can start: hands one job in, twelve at once, and gives its answer back; further calls wait in a row |
| `host/job.py`, `units/build-job*` | one job for each connection, each as a user made for it |
| `host/machine.py` | a virtual machine from a throwaway copy of an image |
| `host/base.py`, `units/build-base@*` | looks every 15 minutes: tries a repository's image anew once `main` or `guest/` has changed, and each day; tries it before a job gets it |
| `host/stranger.py`, `units/build-stranger*` | makes the images of public projects without a recipe, as a user that can write no other image |
| `guest/` | what goes into an image: the tools (`tools.sh`), `main` built, and the program that runs the job |
| `host/folders.py`, `units/build-folders*` | keeps the build folder of a branch from one job to the next, as a user of its own |
| `host/kept.py` | which files of a branch the next job counts as new |
| `kept_test.py` | who gets which folder, and what counts as new in it: `python3 -I server/kept_test.py` |
| `end_test.py` | what a job makes of its own end, with a stand-in for qemu, then `kept_test.py`: `python3 -I server/end_test.py` |

## A job

The queue calls `ssh job@<server>` and sends one line of JSON, then the commit's files as a tar:

```
{"repository":"xgreenx/co","commit":"<40 hex>","command":["cargo","test","--workspace"]}
```

- **A difference in place of the tar:** with `"send":"diff"` in that line the server first answers `base <40 hex>`, the
  `main` its image of the repository was made from (`base none` for an image without that note). The caller then sends a
  line `diff` and `git diff --binary --full-index --no-renames <base> <commit>`, or, lacking that commit, a line `tar` and
  the tar. The machine applies the difference to its checkout of `main` with `git apply --index` and commits it; one
  that does not apply ends the job as broken. `"send":"tar"`, or no `send`, is the tar alone, as above. The queue sends
  a tar where a difference would hold a file's bytes as git packs them, which no search for secrets reads.
- **Back come** `started <number> <word>`, the log, and `ended <word> <exit code> <seconds>`. `waits <n>` before them, at once and each minute, while every place is taken: `n` calls came earlier. Neither: the server takes no job, or is away. No last line with the first line's word: the result is unknown, since the log can say anything, or the machine ran out of memory.
- **Limits:** 30 minutes from `started` (then the exit code is 124), 4 threads, 12 GB, 200 MB of files, a log of 50 MB, 40 GB written to its disk, and 10 GB to the build folder of its branch.
- **All machines together** get 110 GB (`units/build.slice`), so the server keeps the rest for itself. Past that the kernel ends the largest machine; its call ends as one that broke off.
- **What a job took:** the journal of `build-job@*` holds its memory at most, for the unit and for the machine alone.
- **No network.** What `main` needs lies in the image.
- **The log is strangers' text.** Take terminal escapes out before anybody reads it.

## The build folder of a branch

An order may name a folder: `"folder":{"branch":"…","kind":"tests","who":"…","head":"<40 hex>"}`. Its job then builds on what the last job with the same repository, branch, kind and `who` left in `target/`. `who` is a word that nobody can guess: whoever knows all four can ask for that folder.

- **The server answers** `base <40 hex> built <40 hex>`: the `main` below that folder, and the `head` of the job that left it, or `none`. The caller sends `diff <bytes>` or `tar <bytes>`, then as many bytes of `git diff --raw -z --no-abbrev --no-renames <base> <commit>`, then the files. With ` anew` behind the bytes the job begins an empty folder: for a branch whose history no longer holds the `head` that was told. A line without bytes gives a job without a folder.
- **On the disk** lies only what the branch built beyond its image: an overlay over the image's `target/`. A folder is used over its own image alone, and only while that is one of the two newest: it serves until `main` was built twice more, however young it is.
- **What is built again:** cargo goes by the time of each file. The server keeps, outside the disk, each path that the branch ever changed, with its content's hash and when that first came, and the machine sets these times. Another content is new, and so is `main`'s own once the branch goes back to it. Where the branch took a file away, the nearest folder above it is new, for a build script that watches that folder. What `<name>.job.sh` makes has no time here, so it must write each file anew in each job.
- **A job writes into a copy.** The service takes it over after a command that ended by itself; after one that was cut off, the folder before it stays. Where the machine itself broke off, the folder goes, since it may be the reason. Before a command starts, root in the machine sets each time that lies after the takeover back to it, so nothing passes for built that is not.
- **Limits,** at the top of `host/folders.py`: 6 GB a folder, 60 folders, 200 GB together, two days without a job. The one used longest ago goes first. A start of the service begins with none: a power cut may leave a disk half written.
- **None** for a project without a recipe.
- **What became of each:** `journalctl -u build-folders` and the journal of the job.

## What keeps jobs apart

- **The image is only read.** It belongs to the user `base`; a job's machine writes into its own copy, which goes with the job.
- **The job's process on the server** has a user of its own, no network, and sees no file of another job. Of the kept build folders it gets the one that its order names, as an open file to read, and the server never mounts a disk that a job wrote.
- **From outside** only port 22 answers, to two keys: the one that administers it, and the queue's, which starts `door.py` and nothing else.
- **Making an image needs the network.** It reaches public web servers alone, and no job runs meanwhile in that machine.
- **Other people's projects** have images of their own, below `/var/lib/build-server/strangers`. While such an image is made
  with a network, nothing of the project runs: `guest/any.sh` first takes away the files that can name a program to cargo,
  rustup or npm.

## Setting it up

Copy this folder to the server with two more things beside it: the queue's public key as `job.pub`, and `guest/repositories/` with the repositories it builds. Then run `sudo bash setup.sh`. A third file, `commits`, may say which commits these files are from: the last step keeps it as `/usr/local/lib/build-server/commits`. The file is missing there after a setup that broke off among the server's files. A server takes no job until `systemctl enable --now build-job.socket`, also after a restart; `disable --now` closes it again.

## Repositories

Each repository it builds is `guest/repositories/<owner>/<name>.sh`, which runs as `dev` in a fresh checkout of `main`, and `<name>.env` beside it with the variables of its builds. It writes the names of the Ubuntu packages that it lacks into `~/packages`, and root installs them (`browser_packages` in `tools.sh` does so for Playwright's browsers). `<name>.root.sh`, where the repository needs one, runs then as root, such as `postgres.sh`. `<name>.job.sh` makes anew what the repository builds outside git, in each job, from the job's own files: without it the tests would read what `main` made. It writes each of them anew, an equal one too: a kept build folder may hold what an earlier job made of another text. Where it fails, the job ends with its code, and the command does not run. It ends with 75 where the image lacks what the files need, such as a package: such a job has no end line.

## Projects without a recipe

The first job of any other public repository on GitHub is refused, and has an image made at its commit by `guest/any.sh`. Later jobs run from it.

- **What is in it:** the toolchain that `rust-toolchain.toml` names by its channel, else stable, with the packages of `Cargo.lock`; Node with those of `package-lock.json`. Nothing of the project is built, so each job builds it whole.
- **One image for each set of packages:** its name holds a hash of the files that name them (`guest/locks.py`). A commit that changes one of these files gets an image of its own.
- **Limits,** at the top of `host/stranger.py`: one is made at a time, in 20 minutes with 4 threads; 12 in a day; 8 stand, in 100 GB together, and the one used longest ago goes first. None is made with less than 100 GB free, or within a day of one that failed.
- **No image** for a project with neither file at its top, with an npm package from git, or whose packages come through a registry that its own `.cargo` or `.npmrc` names. pnpm, yarn, foundry, submodules and further packages of Ubuntu need a recipe.
- **What became of each:** `journalctl -u build-stranger`.
