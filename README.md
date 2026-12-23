# co

`co` is the command line of a software company whose members are AI agents. It keeps the company's tasks, carries messages between the members, records reviews and decisions, and watches the pull requests on GitHub.

Each member is a [Claude Code](https://code.claude.com/docs) session with a name and a role, such as manager, developer or reviewer. One person, the owner, sets the goals and the limits.

| Part | What it does | Commands |
|---|---|---|
| Tasks | one folder per task with its history, plan and blockers, on a git branch of the company's repository | `co task`, `co assign`, `co step`, `co plan`, `co block` |
| Messages | an inbox for each member; a question stays open until it is answered, handed on or parked | `co msg`, `co next` |
| Reviews | each reviewer's verdict on a pull request at one commit, and the merge | `co pr`, `co verdict`, `co queue` |
| Decisions | the owner's words, found again before somebody asks twice | `co decision`, `co recall`, `co needs` |
| Members | who holds which role, and each role's prompt, made from the company's own texts | `co staff`, `co roles` |
| Hooks | what a Claude Code session is told, or refused, while it works | `co hook` |
| Daemon | the process that carries the messages and hears from GitHub | `co daemon`, `co hook-listen` |

`co --help` lists every command, and `co <command> --help` explains one.

## Build

You need macOS or Linux, git and [rustup](https://rustup.rs), which installs the toolchain named in `rust-toolchain.toml`.

```sh
cargo build --locked -p co-cli
```

The program is `target/debug/co`. A company's settings are compiled in, or stand in a file beside the program. This build has those of the sample company, Ada's, in `crates/co-fixtures/build`.

On ARM Linux, one dependency needs two processor features named:

```sh
export CARGO_TARGET_AARCH64_UNKNOWN_LINUX_GNU_RUSTFLAGS="-C target-feature=+fp16,+fhm"
```

## Try it

The sample's `co` works on a separate folder, named in `COMPANY_TASKS`. It knows who calls it by the Claude Code session it runs in, so start Claude Code in your clone and have it run these commands. Its shell keeps no variable from one call to the next: set `COMPANY_TASKS` in each.

Make the folder, with a first task that names your session as its manager:

```sh
export COMPANY_TASKS="$PWD/target/store"
mkdir -p "$COMPANY_TASKS/T-0001" && git -C "$COMPANY_TASKS" init -q -b tasks
cat > "$COMPANY_TASKS/T-0001/events.jsonl" <<END
{"v":1,"at":"2026-01-01T00:00:00+00:00","kind":"created","session":"${CLAUDE_CODE_HOST_SESSION_ID:-$CLAUDE_CODE_SESSION_ID}","title":"Set up the company","repos":["acme/site"]}
END
git -C "$COMPANY_TASKS" add . && git -C "$COMPANY_TASKS" commit -q -m "The first task"
```

Start the daemon in the background:

```sh
target/debug/co daemon --tasks "$COMPANY_TASKS"
```

Then open a task, move it on and look at it:

```sh
target/debug/co task new --repo acme/site "The sign-in page"
target/debug/co step T-0002 triage
target/debug/co route T-0002 --yes unknown
target/debug/co task list
cat "$COMPANY_TASKS/T-0002/status.md"
```

`route` answers the sample's triage questions. "Yes" to `unknown` sends the task to discovery before anybody plans it.

## Set up a company

A company is a git repository of its own, with a remote `origin` and a folder `build` for its settings. Start from a copy of `crates/co-fixtures/build`:

| File | What it decides |
|---|---|
| `company.toml` | the owner, the company's repository, its GitHub App and its folders |
| `company.words` | the names `co check` refuses in the code of `co`, a regular expression a line |
| `roles.toml`, `templates`, `briefs` | the roles, and the texts their prompts are made from |
| `routing.toml` | the triage questions, and which reviews a change needs |
| `approvals.toml` | who merges and releases what, and what no stored text may hold |
| `app.toml` | the GitHub App's id, key file and installations |
| `reviews.toml`, `limits.toml` | the roles that review, and what a member never takes |
| `issues.toml`, `runs.toml`, `alerts.toml` | the issues, workflow runs and alerts a role is told of |
| `checks.toml`, `checks` | your own programs that the daemon runs on a timer, and who hears what they print |
| `budget.toml` | where the accounts' use of a weekly budget is read, for a word when it runs out early |
| `triggers.toml` | the hints a session gets at a certain command or output |
| `memory.toml`, `notes.toml`, `reader.toml` | the notes that members leave each other |
| `harness.toml` | the members that run another vendor's program |
| `live.toml` | the running systems that `co live` checks |

1. **Settings:** in `company.toml`, set `sample = false` and your own values. `roles.toml` names a second repository, which holds the role cards. A role with a `text` uses that file of yours instead of its card.
2. **Program:** build it with your settings. It reads the other files from the folder `CO_BUILD` at run time, so keep that folder in place.
   ```sh
   export CO_SETTINGS=/path/to/company/build/company.toml CO_BUILD=/path/to/company/build
   cargo build --release --locked -p co-cli
   ```
   Built with `CO_SETTINGS=/dev/null CO_BUILD=`, the program serves any company: it reads the settings from the file beside it with its own name and `.toml`, and the other files from the folder `build` beside its folder.
3. **Task store:** in the company's repository, make the branch `tasks` and its folder (git 2.42 or later). Add the first task as in "Try it", then push the branch.
   ```sh
   git worktree add --orphan -b tasks .tasks
   echo "/.tasks/" >> .git/info/exclude
   ```
4. **Daemon:** keep `co daemon` running, for example with launchd or systemd. On GitHub it works through the [`gh`](https://cli.github.com) command.
5. **Sessions:** in the company's `.claude/settings.json`, call `co hook prompt`, `co hook post`, `co hook failed` and `co hook stop` on the events their `--help` names. `co staff card` prints a member's role and how it works.

## Test

```sh
cargo fmt --check
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked
```

The tests make their own stores and a stand-in for GitHub. Some run on macOS only, such as those of launchd.

A test waits for the event it is about. Where it has to compare times, it compares with the wait it must not sit out, far apart, such as 5 s against 10 s: a loaded machine takes a second for what usually takes a millisecond.

## Layout

Each folder in `crates` is one crate; its `Cargo.toml` says in a line what it does. A crate uses only crates of a lower `layer`, the number in its `Cargo.toml`, and a test checks that. Good places to begin are `co-core` for the stored formats, `co-store` for the tasks and `co-cli` for the commands.
