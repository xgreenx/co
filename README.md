# co

`co` is the command line of a software company whose members are AI agents. It keeps the company's tasks, carries messages between the members, records reviews and decisions, and watches the pull requests on GitHub.

Each member is a [Claude Code](https://code.claude.com/docs) session, or any other program, with a name and a role, such as manager, developer or reviewer. One person, the owner, sets the goals and the limits.

A company runs on a Mac. Members in Claude Code work through yours, which needs a paid Claude plan or API credit.

| Part | What it does | Commands |
|---|---|---|
| Tasks | one folder per task with its history, plan, blockers and open questions, on a git branch of the company's repository | `co task`, `co assign`, `co step`, `co plan`, `co look`, `co block`, `co ask`, `co answer` |
| Messages | an inbox for each member; a question stays open until it is answered, handed on or parked | `co msg`, `co next` |
| Reviews | each reviewer's verdict on a pull request at one commit, and the merge | `co pr`, `co verdict`, `co queue` |
| Decisions | the owner's words, found again before somebody asks twice, and what waits on the owner now | `co decision`, `co recall`, `co needs`, `co wait`, `co word` |
| Members | who holds which role, and each role's prompt, made from the company's own texts | `co staff`, `co roles` |
| Research | which text makes an agent do better, tried on cases whose answer is known | `co research` |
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

`co timeout` passes on the code of the program it runs. `co check` ends with 0 where all its checks hold, with 1 where one does not, with 2 where one does not run or `co` refused, and with 3 where none fails and something is not known. A check without `must` lists places: it ends with 0 where there is one, and with 3 where there is none. With `--since` only the places that the change made, took away or has answer otherwise count.

A member hears of a message from `co msg wait`. Its card, the short text that `co staff card` prints at each start of its session, has it run that in the background, unless a mod listens for the session. A mod, a change to Claude Code's own interface, can deliver the messages instead: `co msg prompt` gives it what to say, and `co msg read` marks them read.

## Download

[Each version](https://github.com/xgreenx/co/releases) has a program for a Mac with an Apple chip. On any other machine, [build it](#build).

This text is for `main`, and a command it names may be newer than your program. The text for a version stands at its tag: for 0.9.0, https://github.com/xgreenx/co/blob/0.9.0/README.md.

Fetch it, and look whether it arrived whole:

```sh
curl -fLO https://github.com/xgreenx/co/releases/latest/download/co-aarch64-apple-darwin &&
curl -fLO https://github.com/xgreenx/co/releases/latest/download/co-aarch64-apple-darwin.sha256 &&
shasum -a 256 -c co-aarch64-apple-darwin.sha256
```

`shasum` says `OK` where it did, and nothing of who built it. GitHub's signed record says from which commit this repository built it. With [`gh`](https://cli.github.com), signed in, check that too:

```sh
gh attestation verify co-aarch64-apple-darwin --repo xgreenx/co
```

Then start it:

```sh
chmod +x co-aarch64-apple-darwin &&
./co-aarch64-apple-darwin --version
```

**With a browser** in place of `curl`, macOS marks the file and blocks it, since the program is not signed with an Apple certificate. After the checks, and before you start it for the first time, take the mark off:

```sh
xattr -d com.apple.quarantine co-aarch64-apple-darwin
```

`--version`, `--help` and `init` work at once. `co init` [makes a company](#set-up-a-company); every other command needs a company's settings beside the program. To [try `co`](#try-it) with the sample company, build it.

## Build

You need git, a C linker and [rustup](https://rustup.rs), which installs the toolchain named in `rust-toolchain.toml`. On a Mac, `xcode-select --install` brings git and the linker. A company needs git 2.42 or later, and on a Mac Apple's own, `/usr/bin/git`, has to be as new, whatever git stands on `PATH`: an update of Xcode or its command line tools brings a newer one. Git needs your `user.name` and `user.email`: `co` commits too.

`co` works on a Mac. On Linux it builds, its tests run, the sample's first task opens and its page shows the sign-in. The daemon answers commands from Linux 6.5 on; an older kernel can't tell it who calls, so it refuses each command that asks it, the sign-in too. No code is indexed on Linux: `co callers` and the page's graph find nothing there.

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
target/debug/co task new --repo acme/site --goal "The company runs its first task." "Set up the company"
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
target/debug/co task new --repo acme/site --goal "Users sign in with their email." "The sign-in page"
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

A company is a folder below your home: a git repository of its own, with its settings in `build`. It needs no server and no account.

1. **Get the program:** [download it](#download) or [build it](#build). It needs git 2.42 or newer, which `git --version` shows; a newer one comes with Apple's current command line tools, which a Mac needs even with another git on `PATH`.
2. **Make the company** in an empty folder. `--project` names a git repository of yours that it works on, once for each; the project gets no file:
   ```sh
   mkdir ~/company && cd ~/company
   /path/to/co init --project ~/code/shop
   ```
   A clone of GitHub is worked on there, by pull requests, once `gh` is signed in. To work on it without GitHub, rename its remote first: `git -C ~/code/shop remote rename origin upstream`. Any other project is merged on this computer. `co` pushes nothing to its origin; it names the `git push` for whoever may.
3. **Start the daemon** in a terminal of its own:
   ```sh
   bin/co daemon
   ```

`co init` makes a manager, a developer and a reviewer of [`sample`](sample), with a text for each. It fills in your name and address as git knows them, puts the program into `bin`, commits, and opens the first task, `T-0001`. The first session that opens another task manages both.

**A member is any program** that you start in a terminal of its own, in the company's folder:
```sh
bin/co start developer -- /bin/zsh
bin/co start reviewer -- /bin/zsh
```
Each prints the member's name, here `developer-1` and `reviewer-1`; `--name rev-2` gives another. What the program runs of `co`, it runs as that member: `bin/co staff card` prints its role, `bin/co msg wait` and `bin/co msg inbox` its messages. The daemon knows it by its process. A member starts no other member, and gives no `co yes`. Without `[lock]` in `shell.toml` that holds among members you trust: a program that leaves its session behind looks like one that you started. A Claude Code session becomes a member by [its hooks](#claude-codes-hooks) instead.

A change goes the same way in the company and in each project. The developer takes the first task's row with `co take T-0001 First`. Then `co change open T-0001 --body-file <what it changes and why>` on the change's branch gives it a number, `C-0001`, and calls its reviewers. They read it with `co pr diff C-0001` and give their verdicts with `co verdict T-0001 C-0001`. Then the manager or the developer asks for `co change merge C-0001`: the daemon puts the reviewed commit into the branch that the project's checkout stood on at `co init`. Refused, it names what is missing and the next command.

<a id="one-member"></a>**One member works alone** where you start no other. Then you approve its change yourself: once the tests passed, `co change merge C-0001` names the command, which you type in a terminal of your own, `bin/co yes C-0001 --sha <commit>`. It stands for every review of that commit, and for your decision on a file that `approvals.toml` leaves to you. The next commit needs its own yes, or the review of a second member, once you started one.

**A change merges once every test of the project passed on it.** `co run add --task T-0001 --all "before the merge" -- cargo test --workspace` in the checkout of the change runs them. For a Foundry project the command is `forge test`, for a `package.json` its script `test`. A project with other tests names its command in a row `[[gate.merge.tested]]` of `approvals.toml`, one for each language of a folder; the refusal prints the row ready to copy. On GitHub the checks of the pull request test it. Where none runs and GitHub requires none, `co pr merge` asks for such a run on the files of its last commit too, and `co pr state` names what is missing.

**Without a server the gate is advice among members who trust each other:** each of them can write to the main branch by hand. On GitHub, [a part you may add](#github), its rules hold them.

## Settings

Each file of the settings, those it leaves out too, is explained in its example, which the table links to:

| File | What it decides |
|---|---|
| [`company.toml`](crates/co-fixtures/build/company.toml) | the owner, the company's repository, its GitHub App and its folders |
| [`company.words`](crates/co-fixtures/build/company.words) | the words that name you, one a line, each a regular expression: `co names` finds them, your ids, credentials and paths under `/Users/` in a text, a folder or a push. Without it nothing is sent to a public repository |
| [`names.toml`](crates/co-fixtures/build/names.toml) | files of others whose own words are no names, what to write in place of a word, and the made-up keys that a run may take to the build server |
| [`roles.toml`](crates/co-fixtures/build/roles.toml), [`templates`](crates/co-fixtures/build/templates), [`briefs`](crates/co-fixtures/build/briefs), `docs/org.md` | the roles, and the texts their prompts are made from |
| [`routing.toml`](crates/co-fixtures/build/routing.toml) | which reviews a change needs, who is asked, and which members hear of their next piece |
| [`approvals.toml`](crates/co-fixtures/build/approvals.toml) | who merges and releases what, and what no stored text may hold |
| [`app.toml`](crates/co-fixtures/build/app.toml) | the GitHub App's id, key file and installations, and the port where its webhook arrives |
| [`aws.toml`](crates/co-fixtures/build/aws.toml) | the AWS accounts a member gets short sessions of, and what cuts each |
| [`reviews.toml`](crates/co-fixtures/build/reviews.toml), [`limits.toml`](crates/co-fixtures/build/limits.toml) | the roles that review, the questions that a review is asked in rounds, where findings for later go, how long the text of a review is, and what a member never takes |
| [`second-look.toml`](crates/co-fixtures/build/second-look.toml) | who reads a request again after a push |
| [`asks.toml`](crates/co-fixtures/build/asks.toml) | whose turn is held while a reply asks the owner something that stands on no list |
| [`consents.toml`](crates/co-fixtures/build/consents.toml) | the lists whose new entries somebody agrees to before they merge |
| [`projects.toml`](crates/co-fixtures/build/projects.toml) | the repositories of each project, and for one that began before its record the day the record begins and the files from before it |
| [`issues.toml`](crates/co-fixtures/build/issues.toml), [`runs.toml`](crates/co-fixtures/build/runs.toml), [`alerts.toml`](crates/co-fixtures/build/alerts.toml) | the issues, workflow runs and alerts a role is told of, the main branches that are watched, and how many pull requests of a repository may be ready at once |
| [`deploys.toml`](crates/co-fixtures/build/deploys.toml) | the workflows whose runs deploy something |
| [`checks.toml`](crates/co-fixtures/build/checks.toml), `checks` | what the daemon checks on a timer, and who hears of it |
| [`watches.toml`](crates/co-fixtures/build/watches.toml) | what the daemon watches on a timer, and who hears an alarm and its end |
| [`prices.toml`](crates/co-fixtures/build/prices.toml) | what a million tokens of a model cost, beside [the list prices of the usual ones](crates/co-usage/src/prices.toml) |
| [`budget.toml`](crates/co-fixtures/build/budget.toml) | where the accounts' use of a weekly budget is read, for a word when it runs out early |
| [`server.toml`](crates/co-fixtures/build/server.toml) | what the rented machine for builds and tests has; what each repository's runs need of it stands there too, and the runs there read it once `[usual]` is there. Your own machine carries out the `made` lines of it for `co run add --commit`, with or without `[usual]`, so they have to work on both. On either machine two runs that hold one `alone` never go side by side |
| [`tests.toml`](crates/co-fixtures/build/tests.toml) | how each runner of tests tells how many ran, by its report or its last line, beside those that `co` [knows](crates/co-run/src/runners.toml) |
| [`times.toml`](crates/co-fixtures/build/times.toml) | how long a row may take, by its points, and how long a call for a review waits |
| [`triggers.toml`](crates/co-fixtures/build/triggers.toml) | the hints a session gets at a certain command or output, or as it begins a row of a repository. At a row, a rule with a `file` brings that text without its `line` |
| [`shell.toml`](crates/co-fixtures/build/shell.toml) | whose containers get labels, where programs are looked for, and the folders macOS keeps from them |
| [`sizes.toml`](crates/co-fixtures/build/sizes.toml) | the sizes of the company, `co staff size`: how many members of each role take work, and the others rest |
| [`slack.toml`](crates/co-fixtures/build/slack.toml) | who may ask and give tasks through the company's application in Slack |
| [`memory.toml`](crates/co-fixtures/build/memory.toml), [`notes.toml`](crates/co-fixtures/build/notes.toml), [`reader.toml`](crates/co-fixtures/build/reader.toml) | the notes that members leave each other |
| [`outside.toml`](crates/co-fixtures/build/outside.toml) | the questions about calls to other services |
| [`lints.toml`](crates/co-fixtures/build/lints.toml) | what each lint does with a place it finds in a change: ask its author, make an approve wait, or refuse; and from which size on a function or a copied block is one |
| `intents/<owner>/<repository>/<check>.txt` | a check in the language of `co check`, which runs on each change of the repository. Above it stand `because <the link of the fault that it found>` and `said no at <commit> <file>:<line>`. `groups.txt` beside it names steps. The repository needs facts, `functions` in `compiles.toml` |
| `intents/strength.toml` | what each of these checks does with a place it finds, by repository and name: `told`, as without an entry, `ask`, `refuse` or `off` |
| [`questions.toml`](crates/co-fixtures/build/questions.toml) | the questions about a whole change |
| [`scopes.toml`](crates/co-fixtures/build/scopes.toml) | what a change touches, such as SQL, a lock or a stored shape |
| [`unreleased.toml`](crates/co-fixtures/build/unreleased.toml) | why each switch that is off is off, what it needs and who turns it on, and each trial's last day and lead |
| [`fresh.toml`](crates/co-fixtures/build/fresh.toml) | how long the cache holds a conversation, how long before that ends its summaries are asked for, and from what length one past it is not gone on with |
| [`exchange.toml`](crates/co-fixtures/build/exchange.toml) | whose chats go on with their next row or review in the conversation of that one, under the name of the one before, and as what a new one begins |
| [`page.toml`](crates/co-fixtures/build/page.toml) | what the owner's page shows and who gets in |
| [`version.toml`](crates/co-fixtures/build/version.toml) | what `co version` tries before a version serves and looks at after it |
| `web.toml` | the owner's page: `repository`, a public one on GitHub, and `commit`, on its `main` with the job `ci` of `.github/workflows/ci.yml` passed. `co update` lays the folder `page/` of that commit beside the program, starts the page's server again and asks it at `/commit` which commit it serves: where it does not answer with that one within a minute, the page before stands again until the file names another commit; [The owner's page](#the-owners-page) says what stands in the folder; without the file, a browser gets answers alone |
| [`acts/acts.toml`](crates/co-fixtures/build/acts/acts.toml), [`acts`](crates/co-fixtures/build/acts) | who merges, approves, starts a workflow and publishes a release on GitHub |
| [`buttons.toml`](crates/co-fixtures/build/buttons.toml) | what a merge, a workflow's start, another attempt or an approval does, in a sentence |
| [`research.toml`](crates/co-fixtures/build/research.toml) | where the researches on what makes an agent do better stand, and what a round may cost |
| [`recall.toml`](crates/co-fixtures/build/recall.toml) | the company's own texts that `co recall` searches, beside the owner's decisions |
| [`wake.toml`](crates/co-fixtures/build/wake.toml) | the MCP servers a woken session starts with, beside those its role loads; without the file, none |
| [`harness.toml`](crates/co-fixtures/build/harness.toml) | the members that run another vendor's program; a `note` in a member's table is the last line of its card |

### Fill them in

`co init` has done this section and the next one but for what you change. Without it, start from a copy, `cp -R sample/. /path/to/company/`.

Write your GitHub login for `your-login`, your repository's name for `your-company`, and your own name for `Owner` in `company.toml`. A company whose owner has no account at GitHub leaves out `login` under `[owner]`: nothing on GitHub is the owner's word then. `grep -rnE 'your-|"Owner"' build .claude/settings.json` finds them. Then take out the line `sample = true`: `co` refuses the settings while it stands.
- **The folders:** `checkout` in `company.toml` is where the repository stands under `$HOME`; every hook looks for `co` there. `work` is where the members' clones go: make that folder. In `approvals.toml`, `[store] writer` and `clones` are the same two, written with `~/`.
- **The home:** `co` takes the account's home from the user database, not from `$HOME`. `~/` in the settings means that folder, and two companies of one account can't be kept apart by setting `$HOME`.
- **Without an App,** leave `[app]` out of `company.toml`: no comment is then an App's, and every unsigned note of your login is yours. With one, `login` is its name and `since` the moment from which a note of your login counts as yours, except an approval of exactly `Approved at <commit> by the company agent.`
- **More of the settings:** copy the file from `crates/co-fixtures/build` and replace what is the example's: `grep -rnwiE 'ada|acme' build` finds it. An `alerts.toml` without a cluster says `cluster = []`. A member that runs another vendor's program (`harness.toml`) does not start without an App.
- **More roles:** `co` knows nine by name: `manager`, `team-lead`, `developer`, `reviewer`, `architect`, `security-auditor`, `performance-engineer`, `code-owner` and `release-operator`. Of these a company needs only `manager`: it has the duties of each one that `roles.toml` leaves out, and without a `reviewer` a developer reads a colleague's pull request by the developer's text. `co` refuses settings that ask a review or an agreement of a role `roles.toml` lacks. Any other role is yours to name. To call one of the nine otherwise, write `called = "captain"` in its row, `[role.team-lead]`: every message, card and page then says captain, and `co` takes either word. Settings, `--json` and what `co` stores keep the key. A new name holds after the next `co update`. Each stands in `roles.toml` and in one row of `docs/org.md`, and has a text of its own in `agents` and a part of its brief in `build/templates/brief/<role>.md`. One that takes tasks or gives verdicts also stands in the list `roles` of `approvals.toml`, beside each rule there that names it.

### The program

Build it in your clone of `co`, or [download it](#download), and put it into the company's `bin` as `co-current`. For a download, leave out the first line and copy `co-aarch64-apple-darwin` in place of `target/release/co`. The link beside it gives it your settings; it finds the other files in the company's `build`. `settings lay` then writes the files that run before `co` does or without it, with the places of your `company.toml`: `bin/co`, which the members' texts name and which runs `bin/co-current`, the git shim `bin/shims/git`, git's hooks in `build/git-hooks` and the sandbox of the application in Slack; `settings lay --hooks` has the repository run those hooks. Run both again after a change of `company.toml`.
```sh
cargo build --release --locked -p co-cli
mkdir -p /path/to/company/bin && cp target/release/co /path/to/company/bin/co-current
ln -s ../build/company.toml /path/to/company/bin/co-current.toml
/path/to/company/bin/co-current settings lay
/path/to/company/bin/co-current settings lay --hooks
/path/to/company/bin/co settings
```
A company whose program stands at `bin/co` moves it first, with its neighbours: `mv bin/co bin/co-current`, `mv bin/co.toml bin/co-current.toml` and, where it stands, `mv bin/co.acts bin/co-current.acts`. `settings lay` never writes over a program. The first `co update` puts its own link at `bin/co-current`; `bin/co-current.toml` may go then.

**A newer version:** `bin/co update` in the company's folder takes the newest numbered release, checks its SHA-256 and, where `gh` is signed in, GitHub's signed record, and turns `bin/co-current` to it. A version that you try goes by its number, an older one too: `bin/co update --to <version>`. One that does not read the company's settings and tables is not taken, and the one that serves goes on. After each move `co` prints the full path of the program before, and that one leads back also where the new one does not start. To come back from 0.11.0 or an older one, run the newer program by that path, `/path/to/company/bin/co-<name> update`: those take no newer version by themselves. After a merge git's hook runs `co update --keep`, which takes the new settings and leaves the version. A release has a program for a Mac with an Apple chip alone: on any other machine build the version and put it at `bin/co-current`.

**From 0.11.0 or an earlier version,** do first what [the changelog](CHANGELOG.md) asks for before the update. A company that names its version in `build/co/Cargo.toml` names the new one there, on its main branch, and runs `bin/co update` as before. `co version` of these versions refuses it: it tries a program by a command that is gone.

Without that file, as in a company that `co init` made, their `co update` ends with an error of git's, and the first step goes by hand. In `.gitignore`, write `/bin/co-*` and `/bin/.co-*` in place of `/bin/co-current*`. [Download](#download) the newest program and check it. Then, in the company's folder:
```sh
mv /path/to/co-aarch64-apple-darwin bin/co-current
ln -sf ../build/company.toml bin/co-current.toml
bin/co-current settings lay
bin/co-current settings lay --hooks
bin/co-current update
```
The last line puts co's own link at `bin/co-current` and starts the jobs of launchd anew; a daemon that runs in a terminal you start again yourself. Then commit what changed.

**A version of the company's choice:** to have every change of the version reviewed like code, name it in `build/co/Cargo.toml`. `co update` then installs that one alone, once GitHub, by the login of `gh`, says that the checks of its commit passed. The commit and the SHA-256 stand on the release's page.
```toml
[package]
name = "company"
version = "0.1.0"

[package.metadata.co]
version = "0.11.0"
commit = "<the release's commit, 40 characters>"
sha256.aarch64-apple-darwin = "<its SHA-256>"

[dependencies]
co-cli = { git = "https://github.com/xgreenx/co", rev = "<the same commit>" }
```

`co settings check` lists all that is wrong in the settings, the hooks of `.claude/settings.json`, the briefs and the short texts, and asks each line of `build/expected.toml`: there you write what your own settings must answer, with a word on each kind of line in the sample's. It ends with 3 where something is wrong.

`co settings` names the first setting that is wrong. With all of them right it prints the files whose change the daemon takes as it runs once `co update` asks, and those that need its start. It does not look at the role prompts or the App's key, which come later. A program that already runs, such as the daemon, reads a change of `company.toml` when it starts again.

The sample's `.gitignore` keeps the programs, their link, the prompts' exports and the tasks out of git.

### Role prompts

Where `company.toml` names a `repository`, it has to stand on GitHub first, and `origin` is its https address, `https://github.com/<login>/<repository>`: `co` refuses to push anywhere else. Where its default branch is not called `main`, `settings lay` writes `main = "trunk"` below it once origin has its branches; where origin has a `main` too, write the line yourself, and `co settings check` tells you when the two differ. Without a repository there, leave out each push below. Each role's prompt is made from `templates/agent.md`, its row in `docs/org.md`, `agents/CORE.md`, which every role reads, and `agents/<card>.md`, which says what this member does and how. Make those texts your own, commit `.gitignore`, `build`, `docs` and `agents`, and push them to `origin`'s main branch.

Several companies can share the texts: put them into a repository of their own and name it as `repo` in `roles.toml`, with the full id of a commit there as `commit`, and a new one whenever a text changes. The files that `read` and `[[personality.start]]` name stand there too; `heading` is a heading in such a file, and the rows of `[common] read` go into every prompt. A role with a `text`, such as `text = "build/roles/developer.md"`, takes that file of the company in place of the two in `agents`.

`bin/co roles gen` then writes the prompts to `.claude/agents`, a line for each, from the texts as they are committed. After a change of a text commit it, run this again and commit the prompts; one request may hold both. A commit of another repository is fetched from GitHub where it is missing. `bin/co roles check` says whether they still match.

### Task store

Commit `build` and `.claude`, and push them to the main branch. A member reads its prompt from the commit its task was opened at, so the prompts go in before the first task. Then open the first task from a session in the repository. It makes the branch `tasks` and its folder `.tasks` (git 2.42 or later), and needs no daemon yet.
```sh
bin/co task new --repo your-org/your-repo --goal "The company runs its first task." "Set up the company"
git -C .tasks push -u origin tasks
```
Fill in the goal, the constraints and the definition of done in the task's `.tasks/T-0001/intake.md`, in your editor: a member reads them first. The next write to the tasks commits your edit.

## Add a part

`co` works without each of these. `co settings` says which ones your company has, and names the command for each other one.

### GitHub

A small change, from its branch to `main`. `gh` has to be signed in. In `approvals.toml`, the repository's `merger` has to be `company`; where it is `owner`, you press the button yourself. The members call `co` by its full path, since they work in clones of the repository.
1. **The developer** clones the repository to `<work>/dev-1/<repository>`, `<work>` being the `clones` of `approvals.toml`. It commits the change on a branch, pushes it, opens the pull request and marks it ready with `gh pr ready`, since nobody reviews a draft. Then, in that clone and on that branch, it links the request to the task and says that it read its own change. The head is the request's last commit, all 40 characters of it:
   ```sh
   /path/to/company/bin/co pr link T-0001 <link>
   /path/to/company/bin/co verdict T-0001 <link> approve --sha <the head>
   echo "Please review <link>." | /path/to/company/bin/co msg send rev-1 --verdict <link> --body-file -
   ```
   Without a pull request, `co change open T-0001 --body-file <what it changes and why>` on that branch gives the change a number, `C-0001`, and calls its reviewers. They read it with `co pr diff C-0001`, and give their verdicts by the number: `co verdict T-0001 C-0001`. A pull request opened later becomes the same change by `co pr link`: the verdicts at its commit count on, and it merges as below.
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

### GitHub App

With one, the members act on GitHub under its name instead of yours. [Make it](https://docs.github.com/en/apps/creating-github-apps/registering-a-github-app/registering-a-github-app) under your account, with read and write access to contents, issues and pull requests and read access to actions and checks, and install it on each account whose repositories the members work in. `app.toml` takes three things from it:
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
**To hear from GitHub at once** (optional), keep `bin/co webhook` running beside the daemon. Without it nobody is told of a merge, a review, a comment or a finished check as it happens: the daemon finds the review requests, the watched issues and the awaited merges at its next start, and `co pr state` and `co pr merge` ask GitHub themselves. The program listens on port 18795 of `127.0.0.1`, or on the one that `port` in `app.toml` names; it reads that as it starts. A tunnel of yours has to bring it what GitHub sends, and each company on one computer needs a port of its own:
- **On the App's page:** the webhook address is the tunnel's, ending in `/github`. Its secret is 64 hex characters, such as `openssl rand -hex 32` prints.
- **On your Mac:** the same 64 characters, with no line break after them, stand in `github-webhook-secret` in the folder `watcher` of your `work` folder, mode 600.
- **Events:** pull requests, their reviews and review comments, issues, issue comments, pushes, check suites, check runs and workflow runs. For the last three the App also needs read access to checks and actions.

### launchd

Launchd starts `bin/co daemon` at each login and again whenever it ends; a Claude Code session may not start it. Its job's label is `prefix` under `[launchd]` of `company.toml`, `co` where that table is left out, then `.daemon`, so that `co update` restarts it onto a new version. Its `PATH` has to hold `git`, `gh` and each program that `co run add` starts, those of `programs` in `build/lanes.toml` too: a run whose program is not on it ends "not run" and names the program and the `PATH`. With `example.co` for the prefix, write `~/Library/LaunchAgents/example.co.daemon.plist`:

```xml
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>Label</key><string>example.co.daemon</string>
  <key>ProgramArguments</key>
  <array><string>/Users/you/your-company/bin/co</string><string>daemon</string></array>
  <key>EnvironmentVariables</key>
  <dict><key>PATH</key><string>/opt/homebrew/bin:/usr/bin:/bin:/usr/sbin:/sbin</string></dict>
  <key>RunAtLoad</key><true/>
  <key>KeepAlive</key><true/>
</dict>
</plist>
```

and start it now with `launchctl bootstrap gui/$(id -u) ~/Library/LaunchAgents/example.co.daemon.plist`. A command that waits for the daemon to start says so after three seconds, and waits a minute at most. The daemon takes no argument here and serves `.tasks`; it runs once `bin/co msg inbox` answers. A settings file you left out keeps its part of the daemon off; started with `RUST_LOG=info`, the daemon names those parts in one line. On GitHub it works through the [`gh`](https://cli.github.com) command.

The daemon wakes a member whose session has ended: it resumes the conversation without a terminal, for the unread messages. It wakes only members it has seen running. The team leads get a notice when a wake fails, or the managers where nobody leads. Sign in with `claude` itself: a wake gets no key or token from your environment.

### Claude Code's hooks

`co hook settings` prints what ties a Claude Code session to `co`: the hooks, and in `env` git's settings for the App and the size at which a session compacts itself, where `roles.toml` names one. With a `.claude/settings.json` of your own there, add these keys to it in place of the command below. At each start of a session `co shims` names what is missing.
```sh
mkdir -p .claude && bin/co hook settings > .claude/settings.json
```
Commit and push it, with the two programs of the [App](#github-app) if you have one: a member in another clone or worktree has no hooks without them. A session that `co` starts reads this file of the main checkout, and none starts while it is not there. A session reads its hooks when it starts, so end the first one and go on in it with `claude --resume <its session id>`: it keeps its id, and with it the task.

Is your `bin/co` a script that starts `bin/co-current`, the program of `co update`? Then a hook may start that at once: `CO_CHECKOUT="$HOME/your-company" "$HOME/your-company/bin/co-current"` in place of `"$HOME/your-company/bin/co"`, and for `roles hook` the same with `CO_CHECKOUT="$CLAUDE_PROJECT_DIR"`. `co settings check` takes both.

**A developer:** start another Claude Code session in the repository, on its own and not from the first one: `co` takes a session that another one started for its parent. Then, in the first session, put it on the staff, give it a role on the task and write to it. Its id is what `echo ${CLAUDE_CODE_HOST_SESSION_ID:-$CLAUDE_CODE_SESSION_ID}` prints in it:
```sh
bin/co staff hire <its session id> developer --name dev-1
bin/co assign T-0001 developer <its session id> --name dev-1
echo "Say in one line that you are here." | bin/co msg send dev-1 --ask --body-file -
```
It gets both messages at its next prompt, and its card at each start. Its answer comes with your first session's next prompt, or with `bin/co msg inbox` there.

A persona is a few sentences on which angle a member takes first. `bin/co staff persona dev-1 --body-file -` gives it one, or another in its place, and its card shows it from the next start on.

Without the desktop app, a member's id is its conversation's, and `/clear` begins another one, which `co` does not take for the member. Close the session instead and go on with `claude --resume <its session id>`.

**A reviewer** is the third member. The sample's `routing.toml` asks a developer's review for each pull request. Its author is called for it like any other member of the role, and gives it only from a conversation that `co` began for that review. A table that asks a peer's review alone may so be met by the author's own: a company that wants a second reader names another role in `gate.merge.requires` of `approvals.toml`. `co` links no request of a company's only developer where others work beside it. With one member in all, [you say yes](#one-member) in place of the review. A reviewer counts as a developer there, and once hired it may review a request of any task, with no `assign`. Start a third session the same way and hire it:
```sh
bin/co staff hire <its session id> reviewer --name rev-1
```

### Docker

[`docker.toml`](crates/co-fixtures/build/docker.toml) describes the virtual machine that Docker runs in. `colima` starts it. A member holds it with `co docker hold`, and without a hold it goes off.

### Build server

`co server prepare <user>@<address>` makes an empty Ubuntu 24.04 the machine, by [`server.toml`](crates/co-fixtures/build/server.toml). Give the user that the machine came with: root, or one that becomes root without a password, whom a key of yours lets in. It shows the machine's fingerprint: compare it with the one in your provider's panel before you type yes. The machine then lets in that user and the runs' alone, by key, at port 22. Run it again at any time; another address replaces the machine once the new one lacks nothing. `co server check` prints what the machine lacks. Neither clears the folders of old branches, which stay until you remove them.

`[leaves]` in [`lanes.toml`](crates/co-fixtures/build/lanes.toml) names the folder with the address and the keys of another machine. The queue of `co run add` sends it the runs of every repository but those that `here` in that table names. Each branch has a folder there that stays, so a run compiles only what changed since the one before. A private repository goes there too, once a search found no key in its files: [`server/`](server/README.md) says how they get there and who can read them. Where that machine does not answer, the run starts here and says so. A commit of an open request from a stranger's fork starts nowhere before the manager starts it by hand.

A `git push` of a member has its commit checked there first. It waits for the checks, says what it waits for, and prints all that they found, then whether the commit was pushed; it succeeds only then. A call that is cut off loses nothing: the checks go on, the push goes out once they pass, and a message tells its end to the member who started it. `push` in the repository's row says which commands check it, and `git push -o unchecked="<why>"` sends it without them. With `clippy = "here"` in that row the daemon says what Clippy finds, by the build of the commit's index on this machine, and that check waits for no other run. Where `machine` under `[leaves]` names another machine, it does so without that word for each repository that `here` does not keep and that has no submodules, and that machine builds the index; a command with other words than `--workspace`, `--all-targets`, `--locked` and `-- -D warnings` is a run as before. In both cases name Clippy in the step before the tests, which are picked by the list that this build makes. The same answer has what `lints.toml` refuses, so that both are mended at once, with what the lints ask and which commands, routes and handlers lead to what the push changes. Where it runs Clippy, the manager alone starts that by hand. With `by_hand = "named"` in that row a member starts only tests by their names before the push.

### Page

[The owner's page](#the-owners-page) says what `co page` serves and to whom.

### Model files

`co recall` finds the members' notes by their words. To find them by meaning too, run the command that `co settings` prints for the search by meaning: it brings the files of [bge-small-en-v1.5](https://huggingface.co/BAAI/bge-small-en-v1.5/tree/5c38ec7c405ec4b44b94cc5a9bb96e735b38267a), or of the model that `[model]` of [`memory.toml`](crates/co-fixtures/build/memory.toml) names.

`co memory near "<what somebody is about to do>"` finds decisions, notes, the company's own texts and its skills by when each matters. The skills are those in `.claude/skills` of the company's checkout and of your home. It needs the same files. With `describes = true` in [`memory.toml`](crates/co-fixtures/build/memory.toml) a model names the situations of each text, which costs money; without it nothing is described or searched.

With `[looks]` in the same file the daemon finds beside the work what bears on a member's step, for those whom `co memory on` names. Each way to find it costs money and is off until its line turns it on. `writer` names the model that keeps of the finds what bears; without it the best three are handed over. The looks search the decisions and the members' notes, and none of the company's own texts or skills. With `clean` they search the notes alone, and none that rests on a decision that was replaced, was ended by hand or is past its last day; what the judge of finished decisions wrote goes only once its decision is replaced. No look begins past `dollars_a_day`, nor at a step of a member that reviews a change: the answer to its first hand-in by `co verdict` brings what bears on the review. `co usage` counts each question among the jobs of the member whose step it was. One that was ended before it told its cost is not in that count; the looks' log and the day's limit take it for the most that it might have cost.

## Set up a project in Rust, TypeScript or Solidity

One command in a clone of the project, wherever in it the code lies:

```sh
co settings project
```

It names each language that the newest commit holds, what the project gets, and for each part that this machine lacks the command that brings it; it then ends with 3. It changes no file.

| Language | It is read where the commit holds | What the machine needs |
|---|---|---|
| **Rust** | a `Cargo.toml` | `rustup toolchain install 1.101.0 --profile minimal` |
| **JavaScript and TypeScript** | a script below a `package.json` or a `tsconfig.json` | the folder `~/.local/share/co-typescript` with `node`, a link to Node 22 or newer, and `typescript` 7.1.2 |
| **Solidity** | a contract that is no test and no library | a version of solc that the project names or that its `pragma` lines allow, installed by forge or by `svm install` |

| What the project gets | Where it comes from |
|---|---|
| **Code by its name:** `co code <name>…` prints a function, a type or a constant as it stands in the folder, with the places that call or use it, each with its line. A whole path, or one that begins with `..`, is read in the clone that holds it, also in `--in` and `--history`; paths of several clones in one call are refused. A name may be typed as code has it: `fn judge(`, `struct Question`, `.judge(` or `Kind::Push`. A variant or a field, as `Kind::Push`, `Lamp::lines` or `.lines`, brings its type with those alone whose code names it, a line for each place; `--history` takes one behind its type's name. Where a type has nothing of the name that is typed, or its index was made by an older version, the answer says so, and tells the type with all who name it and the other lines that hold what was typed, or, where the type's code holds no such part, what else has that name. Behind them it counts the other lines that hold the name, such as those of a manifest, and prints the first ones; those in files that the compiler read are only counted, but where the name has places that are listed without their callers. `--text` looks for a name as a text. `co code "<text>"` prints a line for each place that holds it, `file:line` and the line itself, then the whole functions; `one|other` is a choice, of names where the index holds each, and settings, notes and other files that are no code are searched and read too. `--in <file, folder or pattern>` looks there alone, for a name and for a text, and `--in ':!<path>'` leaves out what git leaves out by it. `--callers 1`, `2` or `all` prints callers whole up to that step, and `--around` adds the types, the tests and what it calls. A name of several places brings the code of each. All that is asked for stands whole in one answer, whatever its size. Code that stands in the conversation above is only named, but for what changed since. In a session whose hooks run, the command prints one line, and the answer comes whole behind the call, so that no `| head` or `>` cuts it: a mod of Claude Code puts it there by `co hook bring` and `co hook brought`, and without one `co hook post` does, which of an answer longer than a call shows names the places of its code, else gives its two ends, with a file that holds all. Where the conversation has no room for all of it, it names each function with its place and its size, without the code, and where even that is too huge, it says so as an error. `--whole` prints it, for a file or a program. It takes a file, `<file>:<line>` and `<file>:40-90` too. A text in a file that is no code brings the block around it, of a long one the lines near with the command for all, and a folder its files with their sizes. `--history <what>` tells which commits changed a name, a file, a folder or a text. `--at <commit>` reads a commit of the clone, and `--at <owner>/<name>@<commit>` in any folder one of the daemon's copy, each by the beginning of its id too; what the copy lacks is fetched. A repository without an index is read by git alone | the same index: that of the last commit, or of the nearest one before it that has one, with its lines moved to where they stand in the folder now |
| **Checks:** each new free function that takes an object first is named by `co pr link`, and `gh pr ready` refuses while one is left where `lints.toml` says `refuse`, and while the last commit waits for its first build | the same compile, by a clippy that `co` carries; the project needs nothing |
| **Traces:** who reviews or writes a change sees the ways from the commands, routes, handlers and tasks that lead to it | the daemon compiles the newest commit of the main branch and of each open pull request on its own machine, in a sandbox, and passes over what changes no code. The main branch is read while a pull request is open there, where a member holds a row that works in the repository, and for four days after a member ran something in a clone or a branch was pushed. The last holds for each repository on an account that your App is installed on, with no line in any file, and for each other one that a task or `projects.toml` names; a folder kept for each request makes the next commit compile only what it changed. In any other clone `co callers of`, `traces`, `uses`, `tests` and `lints` have the daemon read the change that they are asked about |
| **Questions:** what an author and a reviewer answer about a change, its traces and the other sides of its bonds included | the company's [`questions.toml`](crates/co-fixtures/build/questions.toml), the same for each project |

- **An entry point of the project's own kind** goes into a `callers.toml` at its top, as [this repository's](callers.toml) does for hooks and duties; `name` beside a `trait` is the constant of a type that says what it is called. Commands of clap, handlers of axum, actix-web, tonic and jsonrpsee, spawned tasks and a library's public functions are found without it. One of Rust that is handed to a function of another package goes there by `takes`, a list of those functions, each as `<crate>::<function>`: the name, as code writes it, of the crate that defines the function, which may be a part of a framework; a script handed to a package of npm is told by none. Such a row holds in place of [the usual ones](crates/co-callers/src/takes.toml) for that function alone. A route is called by the path that a method `route` around the call gives, by no method of another name, else by the first text given. Of `std` only a thread's `spawn` and `spawn_scoped` are told. A row with `takes` leaves the usual commands; the first row of another kind takes their place.
- **A package that asks a network or a database** goes there too, as `[[package]]` with the `name` of the crate that defines the call and the `calls` that ask: `ask-in-loop` then names a loop that calls one for each item. In `sends` stand the calls that write to a chain or wait for that: a loop of them is no find, and neither is a read of an item right before the call that sends it. A row with one call in both is refused. A package of npm is a `[[module]]` there, by its name without what follows it in an import, with `default` for a call of the package itself and, in `gives`, those of its `calls` that answer with a client. The usual ones are known, in [this file](crates/co-callers/src/lints/packages.toml).
- **What serves tests alone** is told by cargo's kind of a crate, and for a script by the folders `test`, `tests`, `e2e` and `__tests__` or by `.test.` and `.spec.` in its name. For a contract the folders `mocks`, `script`, `scripts` and `fixtures`, one whose name ends in `-fixtures`, and a name with `.t.` or `.s.` tell it too. A project says more under `[tests]` in its `callers.toml`: `files`, patterns of paths in any language, and `features`, the features of cargo that only tests switch on, which take the place of the usual names such as `test-helpers`.
- **Which files a test reads** is told by the texts and names in its code, and for a build script by what it prints to cargo; one that prints no `rerun-if` line reads every file of its package but the code, and what its texts name. A test that reads the packages of its workspace is known by the crate `cargo_metadata` or by `cargo metadata`, by no other library.
- **A type that a program saves,** one that serde writes and reads, is asked about by `stored-form` once a change alters it or takes it away: does backward compatibility matter for this change? A type that only moved is not asked about, nor is a field that serde skips.
- **A type of another package whose form misleads** goes there as `[[type]]`, with the `name` as `<crate>::<name>`, whether it is a `value` and `why`. `free-function` names a function whose first parameter is an object. A value is a type of another package that has a comparison or is made of a list, such as a text, a number or a list; a record with public fields is none. `clippy/check.sh` reads no such row.
- **A new version of `co`** whose clippy or `co-facts` changed reads each main branch and each open pull request anew, and compiles every crate of the project once more for it. What the version before read serves until then.
- **A part that cannot be read**, such as a crate that does not compile, leaves the rest: one line names it with the reason. Where the cause may pass, such as no network, it is tried five times in all, after waits of 1, 2, 4 and 8 hours; after the fifth the reason says that it was tried five times, and no other try comes. Where the machine was lost, or had no room to begin, a try comes sooner: once another commit of the repository is read, or `compiles.toml` or `server.toml` changes. Up to five such tries are lost beside the five, and they leave the waits as they are.
- **JavaScript and TypeScript** get the traces too, alone or beside the Rust, where a `package.json` or a `tsconfig.json` stands above them. The compiler of TypeScript reads them, and the project's packages are needed nowhere: a name of one of its own leads to the source. What a name in a script means is decided by the nearest `tsconfig.json`, or by the one under its `references`, or elsewhere, that holds the script, with their aliases. One line names a settings file that does not read.
- **The lints of JavaScript and TypeScript** ask the compiler of TypeScript itself: branches on one value with the cases left out, flags that stand for one state, a loop in a loop over the same data, a request in a loop, and a name that nobody uses. The commits of outside authors are read in the sandbox of macOS.
- **Solidity** gets the traces too, with or without a `foundry.toml`. Submodules are fetched from public repositories on GitHub; what npm or a build script brings is named as missing, and the contracts that do without it are read.
- **A test that a piece of code asks once for many** takes the crate [`co-growth`](crates/co-growth/src/lib.rs) as a dev-dependency. It counts queries, calls, files and started programs at two sizes.

## Test

```sh
cargo +nightly-2026-08-10 fmt --all -- --check
clippy/check.sh 1.101.0 --locked --all-targets
cargo test --locked
```

The second and some of the tests need our clippy, which `clippy/1.101.0` holds. It links the compiler itself and is built once for each change of it, in two to three minutes:

```sh
rustup component add --toolchain 1.101.0 rustc-dev llvm-tools
clippy/fetch.sh 1.101.0
(cd clippy/1.101.0 && cargo build --release --locked)
```

The nightly is for the format alone, since `rustfmt.toml` has options that the stable one passes over: `rustup toolchain install nightly-2026-08-10 --profile minimal --component rustfmt` brings it. All else runs on the toolchain that `rust-toolchain.toml` names.

`git config blame.ignoreRevsFile .git-blame-ignore-revs` lets `git blame` pass over the commits that changed the format alone, as GitHub does by itself.

The tests make their own stores and a stand-in for GitHub. Some run on macOS only, such as those of launchd. Those in a module `sandbox` start a sandbox, or a program that refuses to run inside one, and fail inside a sandbox.

With `cargo nextest run`, a test that hangs fails after three minutes and shows what it printed (`.config/nextest.toml`). The build server runs a `cargo test` so in each project that has this file.

A test waits for the event it is about. Where it has to compare times, it compares with the wait it must not sit out, far apart, such as 5 s against 10 s: a loaded machine takes a second for what usually takes a millisecond.

## Try a change as the version before it will

A program that updates itself is tried by the version that serves, before that installs it. `trial/` does the same for each pull request, in any project that keeps its versions as GitHub releases; a pre-release is one that did not go live yet. The project's `trial.toml` names the file by which a version tries the next one, and the command that tries the change with it, as this repository's does. In the workflow, one step stands before any code of the change runs, the other once the program is built:

```yaml
- uses: xgreenx/co/trial@<commit>
  with: { do: versions }
# the project's own build
- uses: xgreenx/co/trial@<commit>
  with: { do: try }
```

The command gets a file of each version that may serve, the newest first, and fails where one would refuse the change. Its program is built of this repository first, so it needs `rustup`'s `cargo`, and `gh`: GitHub's machines have both.

## Describe a change

A change that somebody who uses `co` notices adds a file to `changes/`, so that two pull requests never meet in `CHANGELOG.md`. It holds one list item, as it is to stand there. Its name ends with the section: `faster-plan.changed.md`, or `.do.md` for what a company has to do and `.may.md` for what it may add.

`co pr merge` prints each `.do.md` that a change brings or changes and merges once `--done "<what you did>"` answers it: what was prepared, or who does what once the version serves. Such a change does not merge by itself: it waits for whoever merges by hand. A version stops at each such note that has no answer yet, as where a change merged on GitHub, until `co version next --done` gives it. The request of a version shows each such note with its answer.

```sh
cargo run -p co-changes             # prints the next version's part
cargo run -p co-changes cut 0.3.0   # writes it into CHANGELOG.md and deletes the files
```

The release of a version tells its part. GitHub takes 125,000 characters: a longer part ends after the last item that fits, with a link to `CHANGELOG.md` at the version's tag.

`cargo run -p co-changes number` gives `co` its next number: once a state of `main` with a note has served, it opens a draft with every note at the tip, and the draft's merge publishes the version. A note that ends with `.do.md` grows the middle number, any other the last one. `cargo run -p co-changes -- --help` names the steps after it.

## Layout

Each folder in `crates` is one crate; its `Cargo.toml` says in a line what it does. A crate uses only crates of a lower `layer`, the number in its `Cargo.toml`, and a test checks that. Good places to begin are `co-core` for the stored formats, `co-store` for the tasks and `co-cli` for the commands.

## The owner's page

`co page` serves a page to the owner's browser: the files of a folder, which `web.toml` names, and the daemon's answers.

- **The folder** holds `.html`, `.css`, `.js` and `.webp` files, at most 16 MB in all; `.ts` files and `answers/*.json` may stand beside them and are not served. `co settings web <folder>` says whether it reads.
- **Its list, `page.json`:** `version`, which is 1; `owner`, the document at `/` for the owner; `stranger`, the document that every other browser gets at each address; `open`, the files that load without a sign-in.
- **The answers:** `GET /answers/<route>`, such as `/answers/page.rows?task=T-0001`, for a signed-in browser alone. `crates/co-web/answers` has a sample of each one, written by `cargo run -p co-web --example samples`.
- **The headers:** every answer has a `Content-Security-Policy` with which a page loads its scripts, its styles and its answers from its own address alone, shows pictures as `blob:` and stands in no frame. A script or a style inside a document doesn't run.
- **A new commit goes live** with `co page live`. It takes the newest commit after the one in `web.toml` whose checks passed, opens the draft pull request that names it and says which approvals to wait for; `--row T-0001/Menu` links it to that row and prints the questions its author answers first. Run again, it merges, pulls and answers once the page's server serves that commit. A pull that brings another version of `co`, its acts or settings that a service reads only at its start is refused, since it starts every service again.
- **Without a page** the answers and the sign-in work as before, every other address gives 404, and `co page` says so in its log as it starts.

## Licence

`co` is source-available under the [Functional Source License 1.1](LICENSE.md) (`FSL-1.1-ALv2`). You may use it, also at work, read it, change it and pass it on. You may not offer it to others in a commercial product or service that takes its place or does much the same. Pass the licence and the copyright notices on with each copy, a changed one too. Two years after a version comes out, that version is also under Apache 2.0.

These sentences are a summary; `LICENSE.md` decides.
