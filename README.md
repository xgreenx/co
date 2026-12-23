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

A member hears of a message from `co msg wait`, which its card has it run in the background. A Claude Code mod can deliver the messages instead: `co msg prompt` gives it what to say, and `co msg read` marks them read.

## Build

You need git and [rustup](https://rustup.rs), which installs the toolchain named in `rust-toolchain.toml`. Git needs your `user.name` and `user.email`: `co` commits too.

A company runs on macOS. On Linux `co` builds and its tests run, but it knows no Claude Code session there, so its commands refuse.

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

`route` answers the sample's triage questions. "Yes" to `unknown` sends the task to discovery before anybody plans it. The sample has no `origin`, so `task list` ends by saying what is unpublished.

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
| `shell.toml` | the members whose Bash commands are put right where zsh would misread them; without the file, none |
| `memory.toml`, `notes.toml`, `reader.toml` | the notes that members leave each other |
| `page.toml` | what the owner's page never shows: a task with each pull request it links, a plan row, a decision, a pull request; a row does not bring its pull request, so list its link beside it; without the file, the page gets no answer |
| `buttons.toml` | what a merge, a workflow's start, another attempt or an approval does, in a sentence for each repository and workflow; an act no entry covers is unknown, and the owner is asked twice |
| `recall.toml` | the company's own texts that `co recall` searches, beside the owner's decisions |
| `wake.toml` | the MCP servers a woken session starts with, beside those its role loads; without the file, none |
| `harness.toml` | the members that run another vendor's program |

1. **Settings:** set `sample = false` and your own values in `company.toml`. Then replace the rest of the sample, in every file:
   - **The owner's GitHub login,** `login` of `company.toml`: `creator` in `issues.toml`.
   - **Your repositories:** each `ada/…` and `acme/…`, in `approvals.toml`, `routing.toml`, `reader.toml` and `roles.toml`. Delete the rows of those you have no counterpart for: a table takes each repository once.
   - **Your App:** its id, its key's path and the number of its installation on each account, in `app.toml`. Without an App, delete the file: `co` then asks for none of its settings. A member that runs another vendor's program (`harness.toml`) does not start without it.
   - **The folder:** `checkout` in `company.toml` is where the repository stands under `$HOME`; every hook looks for `co` there. Make the folder `work` names: the members' clones go there, and `clones` in `approvals.toml` names it too.
   - **The one writer:** `[store] writer` in `approvals.toml` names the checkout that writes the tasks.
   - **Your own texts:** `guides` in `recall.toml`.
   - **What you do not have yet:** write `cluster = []` in place of the `[[cluster]]` rows of `alerts.toml`, and empty `runs.toml`, `issues.toml`, `limits.toml`, `projects.toml` and `harness.toml`; keep the files. The `rust` rule in `triggers.toml` says a file of rules: name your own there, or take `file` out.
   - **The sample's tasks:** write `T-0001`, your first one, for `task` in `reviews.toml` and `history_task` in `company.toml`. In `notes.toml` write `task = ""` and `closed = []`.
   - **The roles:** `co` knows nine by name, so keep them in `roles.toml`: `manager`, `team-lead`, `developer`, `reviewer`, `architect`, `security-auditor`, `performance-engineer`, `code-owner` and `release-operator`. Any other role is yours to name.
   - **What is left:** `grep -rnwiE 'ada|acme' build` finds it. The `commit` in `roles.toml` comes with the role prompts, step 3.
2. **Program:** build it with your settings and put it into the company's `bin`, where the members' texts name it. It reads the other files from the folder `CO_BUILD` at run time, so keep that folder in place.
   ```sh
   export CO_SETTINGS=/path/to/company/build/company.toml CO_BUILD=/path/to/company/build
   cargo build --release --locked -p co-cli
   mkdir -p /path/to/company/bin && cp target/release/co /path/to/company/bin/co
   /path/to/company/bin/co settings
   ```
   `co settings` reads the settings and names the first that is wrong. Build again after a change of `company.toml`.

   Keep the program and the prompts' exports out of git: put `/bin/co` and `/personality/` into `.gitignore`.
3. **Role prompts:** they come from a second repository, `[personality] repo` in `roles.toml`, at the commit named there. That repository holds `agents/CORE.md`, which every role reads, one `agents/<card>.md` for each role's `card`, and the files that `read` and `[[personality.start]]` name. `docs/org.md` has one row for each card, which goes into that role's prompt. A role with a `text` uses that file of yours instead of its card.

   Git fetches that commit from GitHub, so push it first. In `roles.toml`, `heading` of `[[personality.start]]` is a heading of your own file, and the rows of `[common] read` go into every prompt. Then `bin/co roles gen` writes the prompts to `.claude/agents`.
4. **Task store:** commit `.gitignore`, `build`, `docs` and `.claude`, and push them to `origin`'s branch `main`. A member reads its prompt from the commit its task was opened at, so the prompts go in before the first task. Then open the first task from a session in the repository. It makes the branch `tasks` and its folder `.tasks` (git 2.42 or later), and needs no daemon yet.
   ```sh
   bin/co task new --repo your-org/your-repo "Set up the company"
   git -C .tasks push -u origin tasks
   ```
   Fill in the goal, the constraints and the definition of done in the task's `intake.md`: a member reads them first.
5. **Daemon:** keep `bin/co daemon` running, for example with launchd or systemd. On GitHub it works through the [`gh`](https://cli.github.com) command.

   `bin/co msg ring`, kept running beside it, wakes a member whose session has ended: it resumes the conversation without a terminal, for the unread messages. It wakes only members it has seen running. Sign in with `claude` itself: a wake gets no key or token from your environment.
6. **GitHub App:** two small programs, both executable, let git and `gh` act as your App. Each write to the tasks then publishes itself; without the App, push `.tasks` by hand.
   ```sh
   #!/bin/sh
   # bin/gh-app: git's credential helper
   exec "$(dirname "$0")/co" gh-app "$@"
   ```
   ```sh
   #!/bin/sh
   # bin/shims/gh: stands before the real gh on a session's PATH
   exec "$(dirname "$0")/../co" gh-app gh "$@"
   ```
7. **Sessions:** `co hook settings` prints what ties a Claude Code session to `co`: the hooks, and git's settings for the App in `env`. With a `.claude/settings.json` of your own there, add these keys to it in place of the command below. At each start of a session `co shims` names what is missing.
   ```sh
   mkdir -p .claude && bin/co hook settings > .claude/settings.json
   ```
   Commit and push it, with the two programs of step 6: a member in another clone or worktree has no hooks without them.
8. **A second member:** start another Claude Code session in the repository, on its own and not from the first one: `co` takes a session that another one started for its parent. Then, in the first session, put it on the staff, give it a role on the task and write to it. Its id is what `echo ${CLAUDE_CODE_HOST_SESSION_ID:-$CLAUDE_CODE_SESSION_ID}` prints in it:
   ```sh
   bin/co staff hire <its session id> developer --name dev-1
   bin/co assign T-0001 developer <its session id> --name dev-1
   echo "Say in one line that you are here." | bin/co msg send dev-1 --body-file -
   ```
   It gets both messages at its next prompt, and its card, `co staff card`, at each start.

   Without the desktop app, a member's id is its conversation's, and `/clear` begins another one, which `co` does not take for the member. Close the session instead and go on with `claude --resume <its session id>`.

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

## The owner's page

`web/` is a page for the owner's browser: the open tasks, who is on them, and what waits on the owner. A browser runs its files as they stand. Node checks and tests them, against the sample company's answers in `web/tests/answers`:

```sh
cd web
npm ci
npm run check
npx playwright install chromium webkit
npm test
```
