# co

`co` is the command line of a software company whose members are AI agents. It keeps the company's tasks, carries messages between the members, records reviews and decisions, and watches the pull requests on GitHub.

Each member is a [Claude Code](https://code.claude.com/docs) session with a name and a role, such as manager, developer or reviewer. One person, the owner, sets the goals and the limits.

A company runs on a Mac. Its members work through your Claude Code, which needs a paid Claude plan or API credit.

| Part | What it does | Commands |
|---|---|---|
| Tasks | one folder per task with its history, plan, blockers and open questions, on a git branch of the company's repository | `co task`, `co assign`, `co step`, `co plan`, `co block`, `co ask`, `co answer` |
| Messages | an inbox for each member; a question stays open until it is answered, handed on or parked | `co msg`, `co next` |
| Reviews | each reviewer's verdict on a pull request at one commit, and the merge | `co pr`, `co verdict`, `co queue` |
| Decisions | the owner's words, found again before somebody asks twice, and what waits on the owner now | `co decision`, `co recall`, `co needs`, `co wait`, `co word` |
| Members | who holds which role, and each role's prompt, made from the company's own texts | `co staff`, `co roles` |
| Hooks | what a Claude Code session is told, or refused, while it works | `co hook` |
| Page | the owner's page, served on a Unix socket to a proxy in your own network, and on a second one to the open internet where you name an address for it, and who may open it: whoever shows the accounts and passkeys on the owner's list, which a new one joins on a code the owner types | `co page` |
| Daemon | the process that carries the messages and hears from GitHub | `co daemon`, `co webhook` |

`co --help` lists every command, and `co <command> --help` explains one.

| Exit code | What it says |
|---|---|
| 0 | yes, or done |
| 1 | `co` refused or failed, and says why |
| 2 | a wrong call: no such command or flag |
| 3 | the answer is no, or nothing came |

`co timeout` passes on the code of the program it runs.

A member hears of a message from `co msg wait`. Its card, the short text that `co staff card` prints at each start of its session, has it run that in the background. A mod, a change to Claude Code's own interface, can deliver the messages instead: `co msg prompt` gives it what to say, and `co msg read` marks them read.

## Download

[Each version](https://github.com/xgreenx/co/releases) has a program for a Mac with an Apple chip. On any other machine, [build it](#build).

```sh
curl -fLO https://github.com/xgreenx/co/releases/latest/download/co-aarch64-apple-darwin
curl -fLO https://github.com/xgreenx/co/releases/latest/download/co-aarch64-apple-darwin.sha256
shasum -a 256 -c co-aarch64-apple-darwin.sha256
gh attestation verify co-aarch64-apple-darwin --repo xgreenx/co
chmod +x co-aarch64-apple-darwin
./co-aarch64-apple-darwin --version
```

`shasum` says `OK` when the file arrived whole. `gh attestation verify` checks GitHub's signed record that this repository built it; it needs [`gh`](https://cli.github.com), signed in.

**With a browser** in place of `curl`, macOS marks the file and blocks it, since the program is not signed with an Apple certificate. After the two checks, and before you start it for the first time, take the mark off:

```sh
xattr -d com.apple.quarantine co-aarch64-apple-darwin
```

`--version` and `--help` work at once. Every other command needs a company's settings beside the program: [set one up](#set-up-a-company). To [try `co`](#try-it) with the sample company, build it.

## Build

You need git, a C linker and [rustup](https://rustup.rs), which installs the toolchain named in `rust-toolchain.toml`. On a Mac, `xcode-select --install` brings git and the linker. Git needs your `user.name` and `user.email`: `co` commits too.

`co` works on a Mac. On Linux it builds, its tests run, the sample's first task opens and its page shows the sign-in; but the daemon can't tell there who calls it, so it refuses each command that asks it, the sign-in too.

```sh
git clone https://github.com/xgreenx/co && cd co
cargo build --locked -p co-cli
```

The program is `target/debug/co`. It reads a company's settings from the file beside it that has its name and `.toml`. Without one it has those of the sample company, Ada's, in `crates/co-fixtures/build`, as long as it stays where cargo built it; anywhere else it says what is missing.

While you change the code, `cargo build --locked -p co-cli --profile work` builds an optimised `target/work/co` that compiles again only what a change reaches. A release takes `--release`.

## Try it

The sample's `co` works on a separate folder, named in `CO_STORE`. It knows who calls it by the Claude Code session it runs in, so start Claude Code in your clone and have it run these commands. Its shell keeps no variable from one call to the next, so each block sets `CO_STORE`.

Make the folder and its first task, which your session manages:

```sh
export CO_STORE="$PWD/target/store"
git init -q -b tasks "$CO_STORE"
target/debug/co task new --repo acme/site "Set up the company"
git -C "$CO_STORE" add . && git -C "$CO_STORE" commit -q -m "The first task"
```

The daemon reads the tasks from a git branch, which exists with this first commit. Start it in the background, and stop it when you are done:

```sh
export CO_STORE="$PWD/target/store"
target/debug/co daemon --tasks "$CO_STORE"
```

Then open a task, move it on and look at it:

```sh
export CO_STORE="$PWD/target/store"
target/debug/co task new --repo acme/site "The sign-in page"
target/debug/co step T-0002 triage
target/debug/co route T-0002 --yes unknown
target/debug/co task list
cat "$CO_STORE/T-0002/status.md"
```

A task goes from its intake, where its goal is written down, through triage, discovery, clarification, planning and execution to what was learned. `route` answers the sample's triage questions, which decide the steps it takes. "Yes" to `unknown` sends the task to discovery, where somebody finds out what it needs before anybody plans it. The sample has no `origin`, so `task list` ends by saying what is unpublished.

### Open its page

The page is a repository of its own, [`co-ui`](https://github.com/xgreenx/co-ui), and needs no build. `co page` serves it on a socket file that your account alone can open, and a proxy of yours brings the browser there. Here that is [Caddy](https://github.com/caddyserver/caddy/releases) 2, whose releases list the checksum of each file.

1. **The page** goes beside the program, under the program's name with `.web` behind it:
   ```sh
   git clone https://github.com/xgreenx/co-ui ../co-ui
   ln -s "$PWD/../co-ui/page" target/debug/co.web
   ```
2. **The server** runs beside the daemon. Its log names its socket file:
   ```sh
   export CO_STORE="$PWD/target/store"
   RUST_LOG=info target/debug/co page
   ```
3. **The proxy** listens for this computer alone and tells the server who comes, whatever a browser says of it. Write the path of the socket file for `<socket>`:
   ```sh
   cat > target/Caddyfile <<'EOF'
   http://co.localhost:8444 {
     bind 127.0.0.1
     reverse_proxy unix/<socket> {
       header_up X-Page-Owner ada
       header_up -X-Page-Outside
     }
   }
   EOF
   caddy run --config target/Caddyfile
   ```
4. **The first sign-in** takes a passkey. Let the page take one, from the Claude Code session that made the first task:
   ```sh
   export CO_STORE="$PWD/target/store"
   target/debug/co page take-new
   ```
   Within ten minutes, open `http://co.localhost:8444/door/new` in Chrome or Firefox and make the passkey there; Safari keeps no sign-in on a page without a certificate. The page shows a code. Type it to that session yourself, since it counts only as your own words there and a pasted one is refused, and have it run this:
   ```sh
   export CO_STORE="$PWD/target/store"
   target/debug/co page add <the code>
   ```

The page then shows both tasks. Its address and its owner stand under `[site]` in `crates/co-fixtures/build/page.toml`. The daemon reads them from `origin`'s `main`, so a change there counts once it is pushed.

## Set up a company

A company is a git repository of its own, with a remote `origin` and a folder `build` for its settings. Start from a copy of [`sample`](sample), a small one: a manager, a developer and a reviewer, with a text for each, and no App.

```sh
cp -R sample/. /path/to/company/
```

Every file of the settings, those it leaves out too, has an example in `crates/co-fixtures/build`:

| File | What it decides |
|---|---|
| `company.toml` | the owner, the company's repository, its GitHub App and its folders; `program` is the repository of `co`'s own code, for `co update`; `public` lists your own repositories that strangers read: what a member writes there or in `program` with `gh` first passes `co names text` |
| `company.words` | the words that name you, one a line, each a regular expression: `co names` finds them, your ids, credentials and paths under `/Users/` in a text, a folder or a push. Without it nothing is sent to a public repository |
| `names.toml` | may be missing. `[[outside]]` gives the `path` and the `blob` of a file of others, whose own words are no names; `[instead]` says what to write in place of a word |
| `roles.toml`, `templates`, `briefs`, `docs/org.md` | the roles, and the texts their prompts are made from; a role's `effort` (`medium` where unset), `user_servers = true` for a role whose sessions load your own MCP servers, `records = true` for one that may write a knowledge record |
| `routing.toml` | the triage questions, which reviews a change needs, in `next_piece` which members hear of their next piece of work as a turn ends, and in `news` which hear, as a turn ends, what the tasks they run did that the owner has not been told; `asks_steps` refuses a new row of a plan without the steps in which it is built, and offers one without them to nobody; from the moment in `named_rows_free` a row that names a member who has not begun it is open to the others of its role; for a pull request linked from the moment in `reviewers_called` on, `co` calls each reviewer it needs once it is no draft |
| `approvals.toml` | who merges and releases what, and what no stored text may hold |
| `app.toml` | the GitHub App's id, key file and installations |
| `reviews.toml`, `limits.toml` | the roles that review, and what a member never takes |
| `second-look.toml` | who reads a request again after a push: with `enforce_reviews = false` only those whose approve names a changed file, but everybody for a new file and for those in `all_read`; without the file every reviewer does |
| `asks.toml` | whose turn is held while a reply of theirs asks the owner for something that stands on no item of the owner's list: `holds = ["manager"]`, by role. A manager puts it on the list; any other asks it with `co ask`, and a question it has open counts as listed. A small model call reads each such reply, about a cent or two. Without the file nobody is held |
| `consents.toml` | the lists whose new entries somebody agrees to before they merge, such as the accepted licences: `repo`, the TOML file in `path`, the key of its `list`, the `topic` of `routing.toml` whose owner answers, and the question in `ask`, `yes`, `no` and `undo`. The author of a pull request that adds an entry gets the `co ask` command at its link and at the push. Without the file nobody is asked |
| `projects.toml` | the repositories of each project |
| `issues.toml`, `runs.toml`, `alerts.toml` | the issues, workflow runs and alerts a role is told of; the main branches whose red checks are told to who broke them |
| `deploys.toml` | the workflows whose runs deploy something: how each run ended stands in its task's log |
| `checks.toml`, `checks` | what the daemon checks on a timer and who hears of it: your own programs, what Docker keeps on its disk, the containers that tests of closed tasks left, and what the daemon itself costs |
| `budget.toml` | where the accounts' use of a weekly budget is read, for a word when it runs out early |
| `times.toml` | how long a row may take, by its points: `[points]` with a line for each number, as `5 = "1h30m"`. `co take` tells it, rows taken together add up, and it names each row whose points have no time; a weekly run counts by points how long the rows took, and a member hears once at half of a row's time with no request open, and once at its end, with the question what holds it up; an ask has the time of one point, from its first read or the end of its park, and one question at the end of it; without the file no time is told and nobody is asked |
| `triggers.toml` | the hints a session gets at a certain command or output |
| `shell.toml` | the members whose Bash commands are put right where zsh would misread them, or without a list every standing member and the manager, and whether a command that names a path `.claude/settings.json` closes is refused, and with `refuse_crashed = true` one whose check crashes; without the file, none of it happens; `[lock]` names the folders that macOS itself keeps members' commands out of, and `co settings lay --lock` writes its files |
| `slack.toml` | who may ask and who may give tasks through the company's application in Slack, what an answer may draw on and what it may cost; without the file, the company has none |
| `memory.toml`, `notes.toml`, `reader.toml` | the notes that members leave each other |
| `outside.toml` | the questions about calls to other services: which lines of which languages are such a call, and what each kind of call is asked. `co pr link` prints them for the author, who answers with `--answers`, and one reviewer judges the answers in the findings of `co verdict`; `mode` is `off`, `told`, which refuses nothing, or `held`, where an approve and the merge wait for them; without the file, nobody is asked |
| `questions.toml` | the questions about a whole change, in sets: each is asked of a change in one of its scopes, such as SQL or a stored shape, or of `any`; the scopes tell by its lines what a change touches. `asked_at_once` says how many questions, those of `outside.toml` first, stand before an author at one time, of a small change and of a large one; `co pr link --all` prints the rest. With `by_lot`, half of the pull requests, drawn by their branches' names, are asked its one question in place of the sets but those with `both_halves`, and `co pr halves` compares how many of each half a review asked for changes. A set with a `role`, such as `security-auditor`, is asked of the reviewers in that role instead: `co verdict <task> <link>` without a decision prints at most `asked_at_once.review` of those that fit the change, and the findings file answers them under `own`. They are counted by role over the pull requests of one row of the plan, or over one that is of no row: the first review gets the role's first `asked_at_once.first` and then those that fit by a scope, each later one what nobody in the role was asked there yet, and once all were asked, the one asked longest ago. A question that led to a finding comes back at the next head. The question `closing` ends every review. Nothing waits for these answers; without the file, only calls are asked about |
| `scopes.toml` | what a change touches, such as SQL, a lock or a stored shape: each scope names its files and the added or removed lines that tell it |
| `fresh.toml` | after how many requests of others that a member judged its conversation ends and an empty one begins: `for`, a list of members or `"all"`, those of `fresh_start` in `routing.toml` alone; `after`, the number between two reviews; `latest`, the number from which a review still under way holds nothing back |
| `page.toml` | what the owner's page never shows: a task with each pull request it links, a plan row, a decision, a pull request; a row does not bring its pull request, so list its link beside it; `platforms`, what a person's name stands beside: a word, as `x` in `x:name`, `/x/name` and `name.x`, or a site, as `x.example` in `x.example/name` and `name.x.example`; `versions`, which workflow's report tells the versions pinned for testnet and mainnet; `wishes`, the file with the owner's wishes, as `T-0001/wishes.md`: its tables have the columns `action` or `wish`, `row` (the plan rows that make it, as `T-0002 Cart, Till`) and `state` (an empty one is `planned`), and may have `#`, `what happens` and `said`; `quiet`, if set, the file that keeps this machine's builds quiet while it stands; `[site]`, for `co page`, with five texts: `host`, the address without `https://` as a browser sends it (a `localhost` name goes with `http://`), `asked`, the header in which the proxy before the page hands that on, as `Host` or `X-Forwarded-Host`, `owner`, your login as the proxy writes it, `login`, the header it writes that into, and `outside`, the header that marks a request from the open internet; `[proxy]`, for `co page door`: `asked`, `login` and `outside` once more, as the proxy's own documents spell them, so that a name spelt wrongly under `[site]` shows; `[site.sign_in]`, without which nobody opens the page: `new` and `known`, how many kinds of proofs a browser shows that never signed in before and one that did, and `providers`, by a name of yours for each, who vouch for an account over OpenID Connect, a passkey being one more kind; a provider has `name`, what its button says, `issuer`, `authorize`, `token` and `client`, as its own documents and your registration there give them, `shows`, if set, `email` or `profile`, what you see of a new account before it joins, and `nonce = false` where its answer repeats none; you register `https://<host>/door/back/<its name here>` there as the address to come back to; and `internet`, if set, the page's address for whoever comes over the open internet, as `page.example:10000`: the proxy brings those requests to a socket of their own, `page-internet.sock` beside `page.sock`, where a browser gets nothing but the sign-in before it is signed in, and you register that address with each provider too; `stumbles`, if set, the member or the role that is told of a fault the open page met, once for each place of a commit's page: every report stands in the log of `co page`; without `page.toml`, the page gets no answer; and, where a company wants its own, the creature of each role and the name of each orbit |
| `version.toml` | what `co version` runs, each command as a list of its words: `trial`, in a checkout that names the new version, whose program `CO_TRIED` names, before its request is opened; `look`, in the main checkout once it serves; `passed`, once the look is over, with the number in `CO_VERSION`: one that fails is told of and stops nothing. `log` names the daemon's log in the work folder: `file`, `after`, how long it is read after an install, `before`, how long before it a fault has to be missing to count as new, a warning by its words without the fields after them and an error by its whole line, and `starts`, parts of the faults that each start brings. A new fault stops the look until `co version <number> --seen "<why>"` answers it. A known one with a new cause, or that comes far more often than before, is printed and stops nothing. Before `trial`, `co version` itself lets a released program serve a manager and two members on a store of its own, in `~/.cache/co-trial`, which it keeps where a step fails. After the trials it has the program rehearse the watcher's duties over a copy of the store in `~/.cache/duties`, beside the request, and a team lead hears what was wrong. `co version next` finds the version by itself: an open request first, then a look that has not passed, else the newest one that is out; it says what it waits for, and `--done "<what you did>"` answers it. With `[next]` and its `row`, such as `T-0001/Menu`, the daemon calls that by itself, at its start and whenever a release or a push may let it go on: it links each request to that row in its own name, opens it to the reviewers, and merges it once every review is in; a team lead hears what stops it. Its merge line names the commands of `trial`, so the test runs that `approvals.toml` asks of a change to the pin stand there. Without the file only those two run, once the program has read the settings |
| `web.toml` | the owner's page: `repository`, a public one on GitHub, and `commit`, on its `main` with the job `ci` of `.github/workflows/ci.yml` passed. `co update` lays the folder `page/` of that commit beside the program, starts the page's server again and asks it at `/commit` which commit it serves: where it does not answer with that one within a minute, the page before stands again until the file names another commit; [The owner's page](#the-owners-page) says what stands in the folder; without the file, a browser gets answers alone |
| `acts/acts.toml`, `acts` | who merges, approves, starts a workflow and publishes a release on GitHub, for a member and for a button of the page, and your own programs that do some of it. `co` reads the folder beside itself, `co-….acts`, where `co update` puts the merged one once it reads; without `co update` copy it yourself: `rm -rf bin/co-current.acts && cp -R build/acts bin/co-current.acts`, again after each change |
| `buttons.toml` | what a merge, a workflow's start, another attempt or an approval does, in a sentence for each repository and workflow; an act no entry covers says that nobody wrote it down; a press that comes over the open internet takes the owner's passkey, unless its entry says `passkey = false` |
| `recall.toml` | the company's own texts that `co recall` searches, beside the owner's decisions |
| `wake.toml` | the MCP servers a woken session starts with, beside those its role loads; without the file, none |
| `harness.toml` | the members that run another vendor's program; a `note` in a member's table is the last line of its card |

1. **Settings:** write your GitHub login for `your-login`, your repository's name for `your-company`, and your own name for `Owner` in `company.toml`. `grep -rnE 'your-|"Owner"' build` finds them. Then take out the line `sample = true`: `co` refuses the settings while it stands.
   - **The folders:** `checkout` in `company.toml` is where the repository stands under `$HOME`; every hook looks for `co` there. `work` is where the members' clones go: make that folder. In `approvals.toml`, `[store] writer` and `clones` are the same two, written with `~/`.
   - **Without an App,** `[app]` in `company.toml` stays: its `login` is the App's name, and any name stands in for it. `since` is the moment from which a comment under your own login counts as yours, not as a member's.
   - **More of the settings:** copy the file from `crates/co-fixtures/build` and replace what is the example's: `grep -rnwiE 'ada|acme' build` finds it. An `alerts.toml` without a cluster says `cluster = []`. A member that runs another vendor's program (`harness.toml`) does not start without an App.
   - **More roles:** `co` knows nine by name: `manager`, `team-lead`, `developer`, `reviewer`, `architect`, `security-auditor`, `performance-engineer`, `code-owner` and `release-operator`. Of these a company needs only `manager`: it has the duties of each one that `roles.toml` leaves out, and without a `reviewer` a developer reads a colleague's pull request by the developer's text. `co` refuses settings that ask a review or an agreement of a role `roles.toml` lacks. Any other role is yours to name. To call one of the nine otherwise, write `called = "captain"` in its row, `[role.team-lead]`: every message, card and page then says captain, and `co` takes either word. Settings, `--json` and what `co` stores keep the key. A new name holds after the next `co update`. Each stands in `roles.toml` and in one row of `docs/org.md`, and has a text of its own in `agents` and a part of its brief in `build/templates/brief/<role>.md`. One that takes tasks or gives verdicts also stands in the list `roles` of `approvals.toml`, beside each rule there that names it.
2. **Program:** build it in your clone of `co`, or [download it](#download), and put it into the company's `bin` as `co-current`. For a download, leave out the first line and copy `co-aarch64-apple-darwin` in place of `target/release/co`. The link beside it gives it your settings; it finds the other files in the company's `build`. `settings lay` then writes the files that run before `co` does or without it, with the places of your `company.toml`: `bin/co`, which the members' texts name and which runs `bin/co-current`, the git shim `bin/shims/git`, git's hooks in `build/git-hooks` and the sandbox of the application in Slack. Run it again after a change of `company.toml`.
   ```sh
   cargo build --release --locked -p co-cli
   mkdir -p /path/to/company/bin && cp target/release/co /path/to/company/bin/co-current
   ln -s ../build/company.toml /path/to/company/bin/co-current.toml
   /path/to/company/bin/co-current settings lay
   /path/to/company/bin/co settings
   ```
   A company whose program stands at `bin/co` moves it first, with its neighbours: `mv bin/co bin/co-current`, `mv bin/co.toml bin/co-current.toml` and, where it stands, `mv bin/co.acts bin/co-current.acts`. `settings lay` never writes over a program. The first `co update` puts its own link at `bin/co-current`; `bin/co-current.toml` may go then.

   `co settings check` lists all that is wrong in the settings, the hooks of `.claude/settings.json`, the briefs and the short texts, and asks each line of `build/expected.toml`: there you write what your own settings must answer, with a word on each kind of line in the sample's. It ends with 3 where something is wrong.

   `co settings` names the first setting that is wrong. With all of them right it prints the files that the daemon reads at its start. It does not look at the role prompts or the App's key, which come later. A program that already runs, such as the daemon, reads a change of `company.toml` when it starts again.

   The sample's `.gitignore` keeps the program, its link, the prompts' exports and the tasks out of git.
3. **Role prompts:** each role's prompt is made from `templates/agent.md`, its row in `docs/org.md`, `agents/CORE.md`, which every role reads, and `agents/<card>.md`, which says what this member does and how. Make those texts your own, commit `.gitignore`, `build`, `docs` and `agents`, and push them to `origin`'s branch `main`. Then write the full id of that commit for `commit` in `roles.toml`, and again whenever a text changes.

   Several companies can share the texts: put them into a repository of their own and name it as `repo` in `roles.toml`. The files that `read` and `[[personality.start]]` name stand there too; `heading` is a heading in such a file, and the rows of `[common] read` go into every prompt. A role with a `text`, such as `text = "build/roles/developer.md"`, takes that file of the company in place of the two in `agents`.

   `bin/co roles gen` then writes the prompts to `.claude/agents`, a line for each. It fetches the commit from GitHub. `bin/co roles check` says whether they still match.
4. **Task store:** commit `build` and `.claude`, and push them to `main`. A member reads its prompt from the commit its task was opened at, so the prompts go in before the first task. Then open the first task from a session in the repository. It makes the branch `tasks` and its folder `.tasks` (git 2.42 or later), and needs no daemon yet.
   ```sh
   bin/co task new --repo your-org/your-repo "Set up the company"
   git -C .tasks push -u origin tasks
   ```
   Fill in the goal, the constraints and the definition of done in the task's `.tasks/T-0001/intake.md`, in your editor: a member reads them first. The next write to the tasks commits your edit.
5. **Daemon:** keep `bin/co daemon` running, for example with launchd. It takes no argument here and serves `.tasks`; it runs once `bin/co msg inbox` answers. A settings file you left out keeps its part of the daemon off; started with `RUST_LOG=info`, the daemon names those parts in one line. On GitHub it works through the [`gh`](https://cli.github.com) command.

   `bin/co msg ring`, kept running beside it, wakes a member whose session has ended: it resumes the conversation without a terminal, for the unread messages. It wakes only members it has seen running. The team leads get a notice when a wake fails, or the managers where nobody leads. Sign in with `claude` itself: a wake gets no key or token from your environment.
6. **GitHub App** (optional): with one, the members act on GitHub under its name instead of yours. Without one, go on with step 7. [Make it](https://docs.github.com/en/apps/creating-github-apps/registering-a-github-app/registering-a-github-app) under your account, with read and write access to contents, issues and pull requests and read access to actions and checks, and install it on each account whose repositories the members work in. `app.toml` takes three things from it:
   - `id`, the App ID on the App's page;
   - `key`, the path of the private key you download there;
   - under `[installations]`, for each account, the number at the end of the installation's address, `…/settings/installations/<number>`.

   Two small programs, both executable, let git and `gh` act as your App. Each write to the tasks then publishes itself; without the App, push `.tasks` by hand.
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
   **To hear from GitHub at once** (optional), keep `bin/co webhook` running beside the daemon. Without it nobody is told of a merge, a review, a comment or a finished check as it happens: the daemon finds the review requests, the watched issues and the awaited merges at its next start, and `co pr state` and `co pr merge` ask GitHub themselves. The program listens on `127.0.0.1:18795`, so a tunnel of yours has to bring it what GitHub sends:
   - **On the App's page:** the webhook address is the tunnel's, ending in `/github`. Its secret is 64 hex characters, such as `openssl rand -hex 32` prints.
   - **On your Mac:** the same 64 characters, with no line break after them, stand in `github-webhook-secret` in the folder `watcher` of your `work` folder, mode 600.
   - **Events:** pull requests, their reviews and review comments, issues, issue comments, pushes, check suites, check runs and workflow runs. For the last three the App also needs read access to checks and actions.
7. **Sessions:** `co hook settings` prints what ties a Claude Code session to `co`: the hooks, and git's settings for the App in `env`. With a `.claude/settings.json` of your own there, add these keys to it in place of the command below. At each start of a session `co shims` names what is missing.
   ```sh
   mkdir -p .claude && bin/co hook settings > .claude/settings.json
   ```
   Commit and push it, with the two programs of step 6 if you have an App: a member in another clone or worktree has no hooks without them. A session reads its hooks when it starts, so end the first one and go on in it with `claude --resume <its session id>`: it keeps its id, and with it the task.

   Is your `bin/co` a script that starts `bin/co-current`, the program of `co update`? Then a hook may start that at once: `CO_CHECKOUT="$HOME/your-company" "$HOME/your-company/bin/co-current"` in place of `"$HOME/your-company/bin/co"`, and for `roles hook` the same with `CO_CHECKOUT="$CLAUDE_PROJECT_DIR"`. `co settings check` takes both.
8. **A developer:** start another Claude Code session in the repository, on its own and not from the first one: `co` takes a session that another one started for its parent. Then, in the first session, put it on the staff, give it a role on the task and write to it. Its id is what `echo ${CLAUDE_CODE_HOST_SESSION_ID:-$CLAUDE_CODE_SESSION_ID}` prints in it:
   ```sh
   bin/co staff hire <its session id> developer --name dev-1
   bin/co assign T-0001 developer <its session id> --name dev-1
   echo "Say in one line that you are here." | bin/co msg send dev-1 --body-file -
   ```
   It gets both messages at its next prompt, and its card at each start. Its answer comes with your first session's next prompt, or with `bin/co msg inbox` there.

   Without the desktop app, a member's id is its conversation's, and `/clear` begins another one, which `co` does not take for the member. Close the session instead and go on with `claude --resume <its session id>`.

   **A reviewer** is the third member. The sample's `routing.toml` asks a developer's review for each pull request, which its author cannot give, so `co` links no request of a company's only developer. A reviewer counts as a developer there, and once hired it may review a request of any task, with no `assign`. Start a third session the same way and hire it:
   ```sh
   bin/co staff hire <its session id> reviewer --name rev-1
   ```
9. **The first merge:** a small change, from its branch to `main`. `gh` has to be signed in. In `approvals.toml`, the repository's `merger` has to be `company`; where it is `owner`, you press the button yourself. The members call `co` by its full path, since they work in clones of the repository.
   1. **The developer** clones the repository to `<work>/dev-1/<repository>`, `<work>` being the `clones` of `approvals.toml`. It commits the change on a branch, pushes it and opens the pull request. Then, in that clone and on that branch, it links the request to the task and says that it read its own change. The head is the request's last commit, all 40 characters of it:
      ```sh
      /path/to/company/bin/co pr link T-0001 <link>
      /path/to/company/bin/co verdict T-0001 <link> approve --sha <the head>
      echo "Please review <link>." | /path/to/company/bin/co msg send rev-1 --body-file -
      ```
   2. **The reviewer** reads the change in a clone of its own that holds the head, and writes its review to a file:
      ```sh
      /path/to/company/bin/co pr diff <link> --clone <its clone>
      /path/to/company/bin/co verdict T-0001 <link> --sha <the head> --findings review.json
      ```
      ```json
      {
        "decision": "approve",
        "read": "whole",
        "findings": [],
        "components": [
          { "name": "the sign-in page", "held": true, "why": "an empty name is refused" },
          { "name": "the callers of `open`", "held": true, "why": "each passes a name" }
        ]
      }
      ```
      `components` lists what the change can affect, at least one, and why each held.

      Where `co` calls the reviewers, an approve also names in `back` the files whose change brings the request back to this reviewer: `"back": ["src/page.rs", "src/sign-in/**"]`, or `"**"` for every file. `co pr diff` offers a list to begin with.

      **To ask for changes,** write `"decision": "changes"` and name what is wrong. A component that did not hold has `"held": false` and the number of its finding as `why`:
      ```json
      "findings": [
        {
          "where": "src/page.rs:12",
          "text": "An empty name opens the page of the first user.",
          "trigger": "realistic",
          "fix": "small",
          "rule": "none"
        }
      ]
      ```
      `read` is `whole`, or `since` for a review of what changed since your last one. `rule` names the rule of yours that the finding breaks, or `none`. `where` names a file of the change, `trigger` is `realistic` or `crafted`, and `fix` is `small` or `costly`. The same reviewer's next review also judges each finding of this one: `"prior": [{ "finding": 1, "fixed": true }]`.
   3. **The first session,** the task's manager, reads where the request stands and merges it at the head that was approved:
      ```sh
      bin/co pr state <link>
      bin/co pr merge <link> --at <the head>
      ```
      It stops at a check that failed or still runs and at what people wrote on the request. Once you have read them, add `--read` with the moment it printed: what came since stops it again. A merge that is the owner's takes `--decision` with the decision that holds their yes; one that does not link the request is shown first, and an architect and a security auditor beside its author, where the company has them, each name it before, in an approve of the very commit: `co verdict … --checks covers:P-0001`. A request that only takes back a merged one, `--reverts <its link>`, passes a red check by such a decision.
10. **Search by meaning** (optional): `co recall` finds the members' notes by their words. To find them by meaning too, put `config.json`, `tokenizer.json` and `model.safetensors` of [bge-small-en-v1.5](https://huggingface.co/BAAI/bge-small-en-v1.5/tree/5c38ec7c405ec4b44b94cc5a9bb96e735b38267a) into `~/.cache/co/memory/models/bge-small-en-v1.5-5c38ec7c`.

## Test

```sh
cargo fmt --check
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked
```

The tests make their own stores and a stand-in for GitHub. Some run on macOS only, such as those of launchd.

With `cargo nextest run`, a test that hangs fails after three minutes and shows what it printed (`.config/nextest.toml`).

A test waits for the event it is about. Where it has to compare times, it compares with the wait it must not sit out, far apart, such as 5 s against 10 s: a loaded machine takes a second for what usually takes a millisecond.

## Describe a change

A change that somebody who uses `co` notices adds a file to `changes/`, so that two pull requests never meet in `CHANGELOG.md`. It holds one list item, as it is to stand there. Its name ends with the section: `faster-plan.changed.md`, or `.do.md` for what a company has to do and `.may.md` for what it may add.

```sh
python3 -I changes/changes.py             # prints the next version's part
python3 -I changes/changes.py cut 0.3.0   # writes it into CHANGELOG.md and deletes the files
```

## Layout

Each folder in `crates` is one crate; its `Cargo.toml` says in a line what it does. A crate uses only crates of a lower `layer`, the number in its `Cargo.toml`, and a test checks that. Good places to begin are `co-core` for the stored formats, `co-store` for the tasks and `co-cli` for the commands.

## The owner's page

`co page` serves a page to the owner's browser: the files of a folder, which `web.toml` names, and the daemon's answers.

- **The folder** holds `.html`, `.css`, `.js` and `.webp` files, at most 16 MB in all; `.ts` files and `answers/*.json` may stand beside them and are not served. `co settings web <folder>` says whether it reads.
- **Its list, `page.json`:** `version`, which is 1; `owner`, the document at `/` for the owner; `stranger`, the document that every other browser gets at each address; `open`, the files that load without a sign-in.
- **The answers:** `GET /answers/<route>`, such as `/answers/page.tasks`, for a signed-in browser alone. `crates/co-web/answers` has a sample of each one, written by `cargo run -p co-web --example samples`.
- **The headers:** every answer has a `Content-Security-Policy` with which a page loads its scripts, its styles and its answers from its own address alone, shows pictures as `blob:` and stands in no frame. A script or a style inside a document doesn't run.
- **A new commit goes live** with `co page live`. It takes the newest commit after the one in `web.toml` whose checks passed, opens the draft pull request that names it and says which approvals to wait for; `--row T-0001/Menu` links it to that row and prints the questions its author answers first. Run again, it merges, pulls and answers once the page's server serves that commit. A pull that brings another version of `co`, its acts or settings that a service reads only at its start is refused, since it starts every service again.
- **Without a page** the answers and the sign-in work as before, every other address gives 404, and `co page` says so in its log as it starts.

## Licence

`co` is source-available under the [Functional Source License 1.1](LICENSE.md) (`FSL-1.1-ALv2`). You may use it, also at work, read it, change it and pass it on. You may not offer it to others in a commercial product or service that takes its place or does much the same. Pass the licence and the copyright notices on with each copy, a changed one too. Two years after a version comes out, that version is also under Apache 2.0.

These sentences are a summary; `LICENSE.md` decides.
