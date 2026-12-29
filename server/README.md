# The build server

A rented machine (Ubuntu 24.04) that runs builds and tests, each job in a throwaway virtual machine. Whoever rents it out can read everything on it, the code of private repositories too. No key, token, sign-in or message lies there.

## What runs where

| Part | What it does |
|---|---|
| `setup.sh` | makes a fresh Ubuntu into the server; a second run brings it back to these files |
| `host/door.py` | all that the queue's key can start: hands one job in, twelve at once, and gives its answer back; further calls wait in a row. It sends the calls of private repositories to units of their own |
| `host/job.py`, `units/build-job*` | one job for each connection, each as a user made for it |
| `host/recipes.py` | which repositories have a recipe, and which of them are private; takes away what lies there of any other |
| `host/keep.py`, `units/build-keep*` | takes in the `main` of a private repository, from which its image is made |
| `units/private/` | what the units of private repositories have beside those of all others |
| `host/machine.py` | a virtual machine from a throwaway copy of an image |
| `host/base.py`, `units/build-base@*` | looks every 3 minutes: makes a repository's image anew once `main` or `guest/` has changed, and each day; tries it before a job gets it |
| `host/stranger.py`, `units/build-stranger*` | makes the images of public projects without a recipe, as a user that can write no other image |
| `guest/` | what goes into an image: the tools (`tools.sh`), `main` built, and the program that runs the job |
| `end_test.py` | what a job makes of its own end, with a stand-in for qemu: `python3 -I server/end_test.py` |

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
- **A private repository** has `"private":true` in that line. The answer to `"send":"diff"` is then `base <40 hex> main <40 hex>`
  (or `none` in either place): the second is the `main` that lies there for the next image. Where the caller has another one, it
  makes a second call: a line `{"repository":…,"commit":"<main>","private":true,"keeps":"<the one told, or null>"}` and
  `git pack-objects` of that one commit with its files. `kept <main>` comes back.
- **`refused for now: <why>`** in place of the job's start: the image is not made yet, and the same job runs later. `refused: <why>`: it never does.
- **Back come** `started <number> <word>`, the log, and `ended <word> <exit code> <seconds>`. `waits <n>` before them, at once and each minute, while every place is taken: `n` calls came earlier. Neither: the server takes no job, or is away. No last line with the first line's word: the result is unknown, since the log can say anything, or the machine ran out of memory.
- **Limits:** 30 minutes from `started` (then the exit code is 124), 4 threads, 12 GB, 200 MB of files, a log of 50 MB, 40 GB written to its disk.
- **All machines together** get 110 GB (`units/build.slice`), so the server keeps the rest for itself. Past that the kernel ends the largest machine; its call ends as one that broke off.
- **What a job took:** the journal of `build-job@*` holds its memory at most, for the unit and for the machine alone.
- **No network.** What `main` needs lies in the image.
- **The log is strangers' text.** Take terminal escapes out before anybody reads it.

## What keeps jobs apart

- **The image is only read.** It belongs to the user `base`; a job's machine writes into its own copy, which goes with the job.
- **The job's process on the server** has a user of its own, no network, and sees no file of another job.
- **From outside** only port 22 answers, to two keys: the one that administers it, and the queue's, which starts `door.py` and nothing else.
- **Making an image needs the network.** It reaches public web servers alone, and no job runs meanwhile in that machine.
- **Other people's projects** have images of their own, below `/var/lib/build-server/strangers`. While such an image is made
  with a network, nothing of the project runs: `guest/any.sh` first takes away the files that can name a program to cargo,
  rustup or npm.

## Private repositories

A repository is private there if its recipe lies in `guest/private/` in place of `guest/repositories/`. A call that says otherwise than the recipe starts nothing.

- **The server signs in nowhere.** Each `main` comes from the caller, as one commit without its history. A submodule comes from GitHub, so a private one can't be had, and neither can a private package.
- **A user of its own,** `private`, holds the images, the packs of `main` and the recipes. The jobs of other repositories run in a unit that is no member of its group: what breaks out of such a machine reads none of them.
- **An image holds one recipe,** its own.
- **While an image is made, the machine has a network,** and the build scripts of the packages run beside the code.
- **The key that hands in jobs opens this code:** whoever holds it can run any command over an image. If it is lost, change it.
- **A recipe that leaves its folder** takes the images and packs with it at the next `setup.sh`.

## Setting it up

Copy this folder to the server with two more things beside it: the queue's public key as `job.pub`, and `guest/repositories/` and `guest/private/` with the repositories it builds. Then run `sudo bash setup.sh`. A third file, `commits`, may say which commits these files are from: the last step keeps it as `/usr/local/lib/build-server/commits`. The file is missing there after a setup that broke off among the server's files. A server takes no job until `systemctl enable --now build-job.socket`, also after a restart; `disable --now` closes it again.

## Repositories

Each repository it builds is `guest/repositories/<owner>/<name>.sh`, which runs as `dev` in a fresh checkout of `main`, and `<name>.env` beside it with the variables of its builds. It writes the names of the Ubuntu packages that it lacks into `~/packages`, and root installs them (`browser_packages` in `tools.sh` does so for Playwright's browsers). One with tests in Rust calls `recorder` of `tools.sh`, by which `co` learns what each of them runs. `<name>.root.sh`, where the repository needs one, runs then as root, such as `postgres.sh`. `<name>.build.sh` holds the builds of the checkout, and whatever may be installed twice. `<name>.job.sh` makes anew what the repository builds outside git, in each job, from the job's own files: without it the tests would read what `main` made. Where it fails, the job ends with its code, and the command does not run. It ends with 75 where the image lacks what the files need, such as a package: such a job has no end line.

## How an image follows `main`

- **In full,** from Ubuntu: at the first look of a day, and when a file of `guest/` has changed. One at a time. Where that
  of a new day fails, or has to wait for another image, steps go on from the older one.
- **By a step,** for a repository with a `<name>.build.sh`: once `main` has moved, the last full image starts with a network,
  `guest/next.sh` brings its checkout to `main`, and `<name>.build.sh` builds what differs. Each step starts from the full
  image, never from another step, so nothing gathers in it. A step waits for no other repository.
- **A step that fails** is made in full at once. If that fails too, the image before it stays.

## Projects without a recipe

The first job of any other repository, which has to be public, on GitHub is refused, and has an image made at its commit by `guest/any.sh`. Later jobs run from it.

- **What is in it:** the toolchain that `rust-toolchain.toml` names by its channel, else stable, with the packages of `Cargo.lock`; Node with those of `package-lock.json`. Nothing of the project is built, so each job builds it whole.
- **One image for each set of packages:** its name holds a hash of the files that name them (`guest/locks.py`). A commit that changes one of these files gets an image of its own.
- **Limits,** at the top of `host/stranger.py`: one is made at a time, in 20 minutes with 4 threads; 12 in a day; 8 stand, in 100 GB together, and the one used longest ago goes first. None is made with less than 100 GB free, or within a day of one that failed.
- **No image** for a project with neither file at its top, with an npm package from git, or whose packages come through a registry that its own `.cargo` or `.npmrc` names. pnpm, yarn, foundry, submodules and further packages of Ubuntu need a recipe.
- **What became of each:** `journalctl -u build-stranger`.
