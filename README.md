# co

`co` is the command line of a software company whose members are AI agents. It keeps the company's tasks, carries messages between the members, records reviews and decisions, and watches the pull requests on GitHub.

Each member is a [Claude Code](https://code.claude.com/docs) session with a name and a role, such as manager, developer or reviewer. One person, the owner, sets the goals and the limits.

| Part | What it does | Commands |
|---|---|---|
| Tasks | one folder per task with its history, plan and blockers, on a git branch of the company's repository | `co task`, `co assign`, `co step`, `co plan`, `co block` |
| Messages | an inbox for each member; a question stays open until it is answered, handed on or parked | `co msg`, `co next` |
| Reviews | each reviewer's verdict on a pull request at one commit, and the merge | `co pr`, `co verdict`, `co queue` |
| Decisions | the owner's words, found again before somebody asks twice, and what waits on the owner now | `co decision`, `co recall`, `co needs`, `co wait` |
| Members | who holds which role, and each role's prompt, made from the company's own texts | `co staff`, `co roles` |
| Hooks | what a Claude Code session is told, or refused, while it works | `co hook` |
| Daemon | the process that carries the messages and hears from GitHub | `co daemon`, `co webhook` |

`co --help` lists every command, and `co <command> --help` explains one.

| Exit code | What it says |
|---|---|
| 0 | yes, or done |
| 1 | `co` refused or failed, and says why |
| 2 | a wrong call: no such command or flag |
| 3 | the answer is no, or nothing came |

`co timeout` passes on the code of the program it runs.

## Build

You need macOS or Linux, git and [rustup](https://rustup.rs), which installs the toolchain named in `rust-toolchain.toml`.

```sh
cargo build --locked -p co-cli
```

The program is `target/debug/co`. A company's settings are compiled in. This build has those of the sample company, Ada's, in `crates/co-fixtures/build`.

On ARM Linux, one dependency needs two processor features named:

```sh
export CARGO_TARGET_AARCH64_UNKNOWN_LINUX_GNU_RUSTFLAGS="-C target-feature=+fp16,+fhm"
```

## Try it

The sample's `co` works on a separate folder, named in `CO_STORE`. It knows who calls it by the Claude Code session it runs in, so start Claude Code in your clone and have it run these commands. Its shell keeps no variable from one call to the next: set `CO_STORE` in each.

Make the folder and its first task, which your session manages:

```sh
export CO_STORE="$PWD/target/store"
git init -q -b tasks "$CO_STORE"
target/debug/co task new --repo acme/site "Set up the company"
git -C "$CO_STORE" add . && git -C "$CO_STORE" commit -q -m "The first task"
```

Start the daemon in the background:

```sh
target/debug/co daemon --tasks "$CO_STORE"
```

Then open a task, move it on and look at it:

```sh
target/debug/co task new --repo acme/site "The sign-in page"
target/debug/co step T-0002 triage
target/debug/co route T-0002 --yes unknown
target/debug/co task list
cat "$CO_STORE/T-0002/status.md"
```

`route` answers the sample's triage questions. "Yes" to `unknown` sends the task to discovery before anybody plans it.

## Set up a company

A company is a git repository of its own, with a remote `origin` and a folder `build` for its settings. Start from a copy of `crates/co-fixtures/build` and of the page `crates/co-fixtures/docs/org.md`, as `docs/org.md`:

| File | What it decides |
|---|---|
| `company.toml` | the owner, the company's repository, its GitHub App and its folders |
| `roles.toml`, `templates`, `briefs`, `docs/org.md` | the roles, and the texts their prompts are made from |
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

1. **Settings:** set `sample = false` and your own values in `company.toml`. Then replace the rest of the sample, in every file:
   - **The owner's name,** `name` of `company.toml` in lower case: each `"ada"` that stands alone in `approvals.toml` and `routing.toml`.
   - **The owner's GitHub login,** `login` of `company.toml`: `creator` in `issues.toml`.
   - **Your repositories:** each `ada/…` and `acme/…`, in `approvals.toml`, `routing.toml`, `reader.toml` and `roles.toml`.
   - **Your App:** its id, its key's path and the number of its installation on each account, in `app.toml`.
   - **The one writer:** `[store] writer` in `approvals.toml` names the checkout that writes the tasks.
   - **What you do not have yet:** write `cluster = []` in place of the `[[cluster]]` rows of `alerts.toml`, and empty `runs.toml`, `issues.toml`, `limits.toml` and `projects.toml`; keep the files.
   - **The roles:** `co` knows nine by name, so keep them in `roles.toml`: `manager`, `team-lead`, `developer`, `reviewer`, `architect`, `security-auditor`, `performance-engineer`, `code-owner` and `release-operator`. Any other role is yours to name.
   - **What is left:** `grep -rniE 'ada|acme' build` finds it.
2. **Program:** build it with your settings and put it into the company's `bin`, where the members' texts name it. It reads the other files from the folder `CO_BUILD` at run time, so keep that folder in place.
   ```sh
   export CO_SETTINGS=/path/to/company/build/company.toml CO_BUILD=/path/to/company/build
   cargo build --release --locked -p co-cli
   mkdir -p /path/to/company/bin && cp target/release/co /path/to/company/bin/co
   /path/to/company/bin/co settings
   ```
   `co settings` reads the files the daemon needs and names the first that is wrong. Build again after a change of `company.toml`.
3. **Task store:** commit the settings and push them to `origin`'s branch `main`, then open the first task from a session in the repository. It makes the branch `tasks` and its folder `.tasks` (git 2.42 or later), and needs no daemon yet.
   ```sh
   bin/co task new --repo your-org/your-repo "Set up the company"
   git -C .tasks push -u origin tasks
   ```
   Fill in the goal, the constraints and the definition of done in the task's `intake.md`: a member reads them first.
4. **Daemon:** keep `co daemon` running, for example with launchd or systemd. On GitHub it works through the [`gh`](https://cli.github.com) command.
5. **Sessions:** give Claude Code the hooks in the company's `.claude/settings.json`:
   ```json
   {
     "hooks": {
       "SessionStart": [
         { "hooks": [{ "type": "command", "command": "\"$CLAUDE_PROJECT_DIR\"/bin/co shims" }] },
         { "hooks": [{ "type": "command", "command": "\"$CLAUDE_PROJECT_DIR\"/bin/co staff card --hook" }] }
       ],
       "UserPromptSubmit": [
         { "hooks": [{ "type": "command", "command": "\"$CLAUDE_PROJECT_DIR\"/bin/co hook prompt" }] }
       ],
       "PostToolUse": [
         { "hooks": [{ "type": "command", "command": "\"$CLAUDE_PROJECT_DIR\"/bin/co hook post" }] }
       ],
       "PostToolUseFailure": [
         { "hooks": [{ "type": "command", "command": "\"$CLAUDE_PROJECT_DIR\"/bin/co hook failed" }] }
       ],
       "Stop": [
         { "hooks": [{ "type": "command", "command": "\"$CLAUDE_PROJECT_DIR\"/bin/co hook stop" }] }
       ]
     }
   }
   ```
6. **GitHub App:** two small programs let git and `gh` act as your App. `bin/gh-app` runs `co gh-app "$@"`, and `bin/shims/gh` runs `co gh-app gh "$@"`. Git's settings go into `env` of `.claude/settings.json` as `GIT_CONFIG_COUNT` with its keys and values; `co shims` names the first that is missing or differs at each start of a session. Each write to the tasks then publishes itself; without the App, push `.tasks` by hand.
7. **A second member:** start another Claude Code session in the repository, on its own and not from the first one: `co` takes a session that another one started for its parent. Then give it a role on the task and write to it:
   ```sh
   bin/co assign T-0001 developer <its session id> --name dev-1
   echo "Say in one line that you are here." | bin/co msg send dev-1 --body-file -
   ```
   It gets both messages at its next prompt.

**The role prompts** come from a second repository, `[personality] repo` in `roles.toml`, at the commit named there. `co roles gen` writes them to `.claude/agents`. That repository holds `agents/CORE.md`, which every role reads, one `agents/<card>.md` for each role's `card`, and the files that `read` and `[[personality.start]]` name. `docs/org.md` has one row for each card, which goes into that role's prompt. A role with a `text` uses that file of yours instead of its card.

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
