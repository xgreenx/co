# Changes

What each version changes for a company, and what the company has to do. `co --version` prints the number of yours.

The middle number grows when a company has to do something: a settings file, a command or a stored line it relies on has changed or gone. The last one grows for all else.

## Not released yet

What `main` has and no version yet.

**What you have to do**

- **Write your sessions' settings anew if you have an App:** `bin/co hook settings`, for `env` in `.claude/settings.json`, and `bin/co hook clones > build/git-hooks/public.config`. A clone of `co`'s own repository takes its git settings from `build/git-hooks/program/config` through that file, and `co shims` says at a session's start when it isn't right. A push to one of `public` gets the App's login only in a clone whose `core.hooksPath` is `build/git-hooks/program`, with a `pre-push` there.

- **Name your page if you use the owner's page:** the program holds none any more. Write `build/web.toml` with the `repository` of your page and `commit`, the full id of a commit on its `main`, and `co update` lays it beside the program. Without the file `co page` gives answers and no page.

- **Change scripts that call `co run hold`:** `--until <moment>` is gone. `--front <reason>` names a reason of `lanes.toml` that goes alone, and `--for 20m` counts from the hold's turn on, so one that waited loses nothing.
- **Push a draft before a whole test run.** Where `lanes.toml` names a repository's `ci`, `co run add` takes a command that `covers` lists only once GitHub answered or failed it. A test you name, a run in front and one for another machine start as before.

**What you may add**

- A column `after` in a plan's tables, with the rows a row comes after, of another task's plan as well: `Mark, T-0002 Runs`. A pull request's link stands there until it is merged, the link of a release's page or `release:owner/name@tag` until GitHub shows it published, a day such as `2026-12-31` until it begins. A row in the state `waiting` can start once these have come.
- **A question about a new licence comes while its request is open.** `build/consents.toml` names the lists whose new entries somebody agrees to. Who links or pushes a pull request that adds one gets the finished `co ask` command then, not at the merge.
- A line in your members' cards that a row ends with `co finish <task> <row>`.
- **The page knows what the owner has read.** `page.mail` names each open task where an answer, a note, a question or a merge is unread, with how many. The page marks a talk as read up to the newest entry it showed, and the mark holds on every device. All that was said before the update counts as read. `page.talk` also shows the questions that wait on the owner, and what merged, one line a day.
- **`co tell <task> --body-file -` writes a note to the owner** into the task's talk on the page, with `--file <path>` once for each picture, PDF or other file. Any member of an open task may write one.
- `public` under `[company]` in `company.toml`: your repositories that strangers read. What is sent there with `gh` is searched first, as for `co`'s own repository, and their clones take the same git settings. After a change, write `build/git-hooks/public.config` anew.
- `[[gate.merge.pins]]` in `approvals.toml`, for a file with one line that names a commit of another repository, such as `build/web.toml`: `repo`, `path`, `key`, `of` (the other repository) and `requires`, the roles of which one must approve a move of that line, in place of all other reviews. That counts only where the pull request changes that line alone and the new commit is on `main`, follows the old one and has passed `ci`. An older program leaves every merge to the owner once this row stands, so add it after the update.
- **Files with an answer to the owner:** `co msg send owner --re <id> --file <path>`, up to 10 files of 50 MB. The page shows them beside the answer. They come from the member's own work folder. A text goes only where the page may show what it says; in pictures and other files nobody looks for a key.
- `only_co_merges` under `[act]` in `acts/acts.toml`: repositories where a member merges with `co pr merge` alone. A merge by `gh pr merge`, `gh api` or GraphQL is refused there before it runs.
- Leave `members` out of `shell.toml`: with `on = true` it then serves every standing member and the manager. A list still serves those it names alone, now a manager who is not on the staff too.

- `asks.toml` with `holds = ["manager"]`: a manager's turn then goes on until what a reply asks of the owner stands on the owner's list, the acts as well as the questions. A judge without tools reads each reply. The same reply again ends the turn, and so does the fourth reply in a row that leaves something open. Each one is a line in `asks.jsonl` in the state folder, with its price and without its words. Write your sessions' settings anew with `bin/co hook settings`: the hook gets 30 seconds.
- `co wait add` without `--recommend` and `--choice`: an act alone, which the owner ends with `done`.
- `co page live` brings the page's newest commit whose checks passed live: it opens the pull request that names it in `web.toml`, and run again once the approvals are in, it merges, pulls and asks the page's server for it. A pull that brings more than the page is refused.
- **A second machine for your tests:** `away = "<script>"` under a repository in `lanes.toml`. A run then goes to that script first, in a lane of its own that takes no turn here; the script has the other machine run the command. Exit code 75 says that the machine did not take it, or that its files may not go there, and the run waits for its turn here, with its number. `away = 4` at the top of the file lets four go at once. A measurement and a run with `--mac` stay here.
- `cargo build --profile work`: an optimised build for working on `co`, which after a changed line compiles again only what it reaches.
- **`co leave <task>/<row> "<question>"` lets a row go** that its member cannot finish: with `--why`, what is done and left, what was tried, what is known and what each answer changes, and the clone of the pushed work (`--clone`) or `--no-clone`. The row is free again and waits for the answer. `co take` shows the next member all of it with the answer's words, and the row is offered first to who let it go. A row's `Q-0012 yes` waits for that answer: another one, a question taken back, or an answer without words keeps it waiting, and its lead hears which.

- **Measurements in parts:** `part = "20m"` under a reason in `lanes.toml` that goes alone. A run past it is ended with all it started, and a hold ends there. Whoever needs longer adds the next part while the one before it runs: the runs that wait go between the two. The owner of a hold hears when it begins.
- `[mac] reasons = ["macos"]` in `lanes.toml`: the reasons `co run add --mac` takes. Without the list it takes any text.

**Changed**

- **A write of `plan.md` answers in seconds on a store with a long history.** One search of the history finds the plans of all tasks, where each open task had one of its own, and the service goes on from the last commit it read.
- **Git and gh start faster out of the background service,** which no longer copies its memory's tables for each start: 6 ms a start in place of 32 with 300 MB held.
- **A press on Merge waits for what can pass:** a conflict, a rule that binds the owner's account too, such as a check that runs, or a GitHub that gives no answer. The daemon merges once that has passed, and the card says what the press waits for. A conflict closes no button any more: it is a note there, with who fixes it. While GitHub gives no answer a merge can be pressed too, with the passkey, and an approval that comes first waits like the merge. What waits can be taken back with one click. It ends after seven days, when all work is stopped, when the browser that pressed is no longer signed in, a day after its last use at the latest, when the pull request has a commit that does more than merge the base and mend its conflicts, and with the daemon: then the button is there again. A stop that was lifted again counts, for a pressed list too. A commit that does no more is merged by the same press, with the owner's approval given anew where the press gives one.
- **`co finish <task> <row>` ends a plan row.** Its owner calls it, or the task's lead or manager. It takes as the proof the merged pull requests linked for the row, or what `--result` names. The owners of the rows that waited hear what came, a free one is offered, and the task's lead hears it. `--drop --because` gives a row up: what waited for it waits on, and its lead is asked. After the update each lead gets one list of the rows whose wait is over.
- **A page that does not answer gives way to the one before.** After `co update` laid a new page, it asks the page's server which commit it serves, at `/commit`, which answers on this machine and in the owner's network. Without the right answer within a minute the page before stands again, the managers are told, and the page stays away until `web.toml` names another commit.
- `co plan` offers no free row that still waits for another. It is offered when that ends.
- **The notice that CI passed names the one step left:** `gh pr ready` for a draft, the changes somebody asked for, the reviews still missing, or the merge line with its full commit. A commit is told once, whatever is left later.
- **`co take` with no row names up to three merged pull requests to read,** after the free rows: merged in the last seven days, with no verdict since from a member who had not seen them. Those that needed the most review groups come first, then the oldest. A member whose last row ends hears them when no row is free. A verdict at the merged head takes one off the list.
- A merge line sent after its pull request merged or closed is answered at once, and its author hears how it ended.
- **A press on Merge asks GitHub past a rule of the branch,** such as a missing approval, from the owner's account and for that pull request alone. The rule stands as a note beside the button. A merge that nobody pressed still stops at it. A check that a rule asks of everybody still stops the press, with GitHub's answer on the card.
- **A linked pull request knows its row of the plan:** `co pr link` records the member's only open row, or the one that `--row` names. The other open rows then count as work to start.
- **A member begins the row that names it:** `co take` gives a row whose owner cell holds one name, or `only` and one name, to that member. `co pr link` takes the row nobody has begun with it, and refuses one that another member took; where the take is refused, the link stands and says why. `co take` refuses a row that waits, with what it waits for.
- **A named row can be open to the whole role:** from the moment in `named_rows_free` of `routing.toml`, `co take` gives a row that names a member who has not begun it to any other of that role too, and tells the one it named. `co take` without a task and the next piece show such rows after the free ones. A row for one member alone says `only <name>`. Without the line, every named row stays with its member.
- **A member at rest hears of its next piece:** as a turn ends, the Stop hook names one row that nothing holds, its own first, then a free one it may take, and the turn goes on with it. `co finish` prints it too. Each row is named to a member once a day. `next_piece` in `routing.toml` says for whom: a list of names or `"all"`; without it, for nobody.
- The page's server writes each refused press to its log, with the reason.
- The machine of `docker.toml`: nothing renews its kernel by itself. Once Docker has named the same one for more than 45 days, `co docker` says so and the team lead hears it once.
- **What the owner types to an item of their list closes it only where it is one of the item's answers.** Anything else, such as a question back, stands under the item, which stays open, and goes to who asked it. Where the words do decide it, `co answer <question> --word <W-…>` ends it with them, for its asker or a manager.
- A merge on the owner's list opens with what gets better and for whom, and says what follows the press. The sentence is the merge line's own, behind `What:`. A line without it joins no list, and its author is told what to send. What follows comes from `buttons.toml`.
- A word of the owner's gets one answer. The managers' copy says who answers, and `co msg send owner --re` on it is refused while that member is there.
- **A member whose limit keeps it from reviews fills no review seat.** Its verdict on another's pull request is recorded and shown as one beside the seats: its approve leaves the place open and its `changes` holds no merge. Its card says so. What was recorded before stays as it is.
- A row that turns free is offered to a member at rest too, whatever rows it has open. Before, one open row kept the offer from it, also one that waited for a review.
- The hook for closed paths no longer takes a bare `/**`, the end of many a pattern, for a path. A search of `/**` is still refused.
- **A push to a public repository needs its search.** git's helper gives no login where the clone runs other hooks than the company's, or none.
- **A merge that the owner didn't press needs each check that the branch requires:** `co` reads them right before the merge, whoever does it, and starts none past one that failed, still runs or never ran. GitHub's own call merges past them from an account that the rule doesn't bind.
- **`co pr merge … --reverts <link> --decision P-…` merges a revert past a red check,** by the owner's recorded word. git tells whether it is one: it has to leave the very files that git's own revert of the named merge does. Two are refused: a word that links the undone request alone and was recorded before that one merged, since it was the yes to the merge; and a request of several commits that were pushed to the branch as they are.
- The page over a copy of a store takes files too. Before, it answered each with an error.
- **A message to a role passes over a standing member of another role,** and so does a question to one that nobody of its task has. Before, it could go to whoever one open task had given the role. Where nobody else has it, that member still gets the message.

## 0.2.0

The first version with a number of its own. "Before" means a program built from the source before this version.

**What you have to do**

- **Read the licence.** `co` is source-available under the [Functional Source License 1.1](https://github.com/xgreenx/co/blob/0.2.0/LICENSE.md). You may use it, also at work, change it and pass it on. You may not offer it to others in a commercial product or service that takes its place, or that of another product we make with it, or does much the same. Two years after a version comes out, that version is also under Apache 2.0.
- **Put your settings beside the program.** `co` reads them when it starts, from the file that has its name and `.toml`; before, they were built in. In your company's folder: `ln -s ../build/company.toml bin/co.toml`, then `bin/co settings`, which names the first setting that is wrong.
- **Give these settings their new names,** or `co` refuses the file:
  - `approvals.toml`: `positions` is now `roles`
  - `reviews.toml`: `seats` is now `roles`
  - `memory.toml`: the table `[intake]` is gone, and its switch `only_way` stands at the top; without it `co` refuses the file, and a write into a memory folder with it
  - `approvals.toml` and `routing.toml`: the owner is `owner`, not a name
- **Raise `disk_under` in `triggers.toml` by 7 %.** It counts in GB of a thousand MB, as `co disk` and `co update` do; before, in GiB. What was 40 is 43.
- **Look for slips in `routing.toml`.** `co` refuses the file for a key it does not know. `co settings` names each switch that a file leaves out, `ask_waits` there and `on` and `closed` in `shell.toml`: it is off.
- **Say in `roles.toml` what a role may do.** `records = true` for each role that writes a knowledge record, `effort` where `medium` is not enough, `user_servers = true` for a role whose sessions load your own MCP servers.
- **Keep `[role.manager]` in `roles.toml`.** `co` refuses a file without it. Every other role may go: the manager has the duties of each of `co`'s own that the file leaves out, and a developer those of a missing `reviewer`.
- **Ask reviews only of roles you have.** `co` refuses a review or an agreement in `routing.toml`, or a gate in `approvals.toml`, that no role of `roles.toml` can give. `co settings` names the first.
- **Place your tasks anew.** `co task rank` is gone, and old ranks are read no more. A task stands on one of three orbits: `co task move <task> now|next|later`. In `co task list --json`, `orbit` and `placed` stand in place of `rank`.
- **Write `co block` as you write `co ask`.** A blocker is a question that holds its task: give the situation as `--why` and each answer as `--choice "yes: <what it settles>"`. `--option` is gone, and `--recommend` asks for `--because`. End one with `co answer <Q-id>`; `co resolve` ends those from before.
- **End an item of the owner's list with `co answer`** where it has an open task and neither a link nor a button: it is a question of that task, which doesn't close before it. `co wait done` refuses it and names the way.
- **Read a task's blockers with `co task show`,** not in its `status.md`.
- **Leave these commands out of your scripts,** they are gone: `co fidelity`, `co check`, `co live`, `co lessons`, `co curate`, `co pr untag`, `co knowledge status`, `co roles lessons`, `co roles outdated`, and of `co memory`: `queue`, `store`, `write`, `check`, `flag` and `flags`. `co memory propose` takes a lesson. `live.toml` is read no more.
- **Change scripts that read an exit code.** 3 now says that the answer is no, or that nothing came. `co cut`, `co knowledge check` and `co roles check` ended with 1 for a no, and `co msg wait` with 2 when its time ran out. 1 still says that `co` refused or failed, and 2 that the call was wrong.
- **Name what must stop a merge.** `co pr merge` names a missing review and merges all the same. Where one may not be missing, write a row of `[[gate.merge.asked]]` in `approvals.toml`, with `globs`, or with an `importance` of `routing.toml`.
- **Expect more of `co pr hold`.** It stops `co pr merge` for that pull request, at its later heads too, until `co pr unhold` ends it. The holder or the manager may end it, and `co pr state` names each hold. On the owner's page it closes the merge's button; a press that came before the hold counts. A hold also stops a joint request that joins the held one: its description has to link each request it joins.
- **Lift your stop of all work before a merge.** While it stands (`co staff hold`), `co pr merge` merges nothing and says since when. `co staff lift` ends it.
- **Merge a change of `[gate.merge]` before you rely on it.** `co pr merge` reads that table of `build/approvals.toml` from `main` on `origin`, not from your folder, and from `build/routing.toml` there the paths of an `importance` and which reviews an author's own approve may stand for. The reviews a pull request needs are those its last verdict recorded, by the tables `co verdict` read. It refuses when `origin` does not answer or `main` lacks one of the two files.
- **Delete two prompts from your `build` folder,** nothing uses them now: `templates/shared/lessons.md` and `templates/task/lessons.md`.

**What you may add,** each with an example in the sample's `build` folder

- `[[gate.merge.marked]]`, `[[gate.merge.asked]]` and `[[gate.merge.reasons]]` in `approvals.toml`: which files the owner merges and which the company does, after whose check.
- `[gate.merge.self]` in `approvals.toml`: which merge lines could merge by themselves, and which importances and paths stay a person's. `co self-merge try <link>` says what keeps a pull request from it, one without a merge line too, and merges nothing. `co self-merge on` and `off` keep the switch: a manager turns it on, any member off. While it is on, the daemon merges each complete line, one at a time in a repository, and tells the managers of each merge and of what somebody has to clear first. Such a line to a manager then rings nobody; whoever turns the switch off leaves the managers one message with the lines still open. `co self-merge list` tells what merged so, by day. A merge that ends otherwise than it was started turns the switch off. Turn it off before you go back to an older version. A pull request goes to a person while a check on the default branch is red, and where no `[[main]]` row of `runs.toml` names those checks. A row of `after_merge` in it names jobs that run on the default branch alone, with the files they test: red, they keep only a pull request of these files. A `co` from before this version leaves every merge to the owner while the table stands: update each first.
- `[gate.merge.own_checks]` in `approvals.toml`: the tasks in which an author's own approve is enough where no path and no tag asks for more.
- In `build/co/Cargo.toml`, the program GitHub built, which `co update` then installs with no build. Where `commit` is not the `rev` of `co-cli`, where no line holds your platform's checksum, or where the file cannot be fetched, it builds here. A program of another checksum is never installed: the update stops, and the running program stays.

  ```toml
  [package.metadata.co]
  version = "0.2.0"
  commit = "<the 40 characters>"
  sha256.aarch64-apple-darwin = "<the 64 characters>"
  ```
- `wake.toml`: the MCP servers a woken session starts with.
- `budget.toml`: where `co` reads how much of the weekly budget is used, so that the manager hears when it runs out early.
- `deploys.toml`: the workflows whose runs deploy something. `co` writes how each run ended into its task's log.
- `page.merges`: whether complete merge lines merge by themselves, who switched it last and when, for which repositories, and the open pull requests on hold, each with who, since when and why; and what merged by itself in the last days, as `co self-merge list` tells it. The page's button turns it on, over the internet with the passkey, or off.
- `page.merge_titles`: the titles of the pull requests that `page.merges` lists, read from GitHub while the page shows them. The ask names no pull request; one that a stranger opened has no title here.
- `page.deploys`: a task's deployments that go on, each with its steps, how long each took and when it is expected to end, and the last one that ended.
- `page.steps`: the steps a task went through, each with when it began and ended, and when a blocker logged for the owner was open in it, and the steps its route still has.
- `[[main]]` in `runs.toml`: the main branches whose checks `co` watches. Who broke one hears it at once.
- No file: the author of a request hears at once when it no longer merges into its base, with the files and what brought it, and `co next` lists it until it is mended. While an open blocker of its task links the request, neither does, and the author hears once the blocker has ended. A request that an item of the owner's list has a button to merge is told and listed all the same. The daemon tries the merges in copies of your repositories, under its own state folder.
- No file: `co task merges <task> off` has the owner asked about each merge of a task, also of a request that another task links too, and of a joint request that holds one of its requests. Any member may say it. `on --by <decision>` ends it: the manager says that, by a decision of the owner for the whole task that is newer than the `off`. A task nobody has set merges as before.
- `docker.toml`: the virtual machine Docker runs in, started by `colima`. It runs only while a member holds it: `co docker hold <task> --because "<why>"` starts it, `co docker extend` and `co docker done` move and end the hold, and `co docker` says who holds it and which folders its containers see. The page shows the same in its Disk view, where the owner holds the machine with a button. Before a hold ends its holder is reminded, and without one the daemon stops the containers and then the machine, one started by hand too. It removes no container, volume or image. While the machine is off, `co disk` and the page let a folder go that is not in use, unless it touches one that containers can see at the next start. Name in `mounts` each folder your containers need: they see no other.
- `needs = "docker"` for a check in `checks.toml`: once due, it waits until Docker has answered a member's hold, so that its run is not lost on a machine that is off. Without `docker.toml` it keeps to its pace alone.
- `lanes.toml`: which builds and tests `co run` may start, one after the other for the whole Mac. `main` lets more long ones run side by side. Set it above 1 only with a script that gives each place, `CO_RUN_PLACE`, a folder and a build output of its own: in one folder two runs write over each other's files. A script that waits for a lock of its own makes the file `CO_RUN_WAITS` names and removes it once it has the lock: `co run list` calls the run waiting meanwhile.
- `shell.toml`: the members whose Bash commands are put right where zsh would misread them. `closed = true` there refuses a Bash command that names a path your `.claude/settings.json` closes.
- `slack.toml`: who may ask and who may give tasks through the company's application in Slack. `co settings` names what is wrong in it.
- `recall.toml`: the texts of your own that `co recall` searches.
- `page.toml`: what the owner's page never shows. Without it the page gets no answer. It may also hold:
  - `platforms`: sites and words beside which a person's name stands; a text with one stays off the page
  - `wishes`: the file among your tasks that lists the owner's wishes
  - `quiet`: the file that keeps this Mac's builds quiet while it stands
  - `[creatures]`, `[sigils]` and `[orbits]`: the creature and the emblem of each role on the page, and what each orbit is called
  - `[versions]`: the check that reports the versions pinned for testnet and mainnet
  - `[site]`: the page's address, its owner's login and the headers of the proxy before it; `co page` serves the page there; where launchd runs it as `<launchd_prefix>.page`, `co update` restarts it with the other services, and a change of `page.toml` does too
  - `[site.sign_in]`: how many proofs open that page and who vouches for the owner's accounts; `co page take-new` and `co page add` put the first ones on its list, by the code the page shows; with `internet`, the page's address there, `co page` also serves whoever comes over the open internet, on a socket of its own and only once signed in; the page signs a browser out, or all of them, and closes that address
- `buttons.toml`: what each button of that page does, in a sentence. A press over the open internet takes the owner's passkey, unless the entry says `passkey = false`.
- No file, but two options of a merge line: `co msg send --merge … --by-itself` says that nothing else has to happen before the merge, and `--after <link>` names a request that merges first. The line shows both above its text; `co pr merge` merges as before. Where only the owner's word is missing, the author's line puts the merge on the owner's list, in place of a member's button for an older commit.
- No file, but a command: `co msg taken <id>` says that you have a message and nothing more. It ends the ask and sends nothing; the sender finds it in `co next` for an hour.
- No file, but two commands: `co task release` lets a task be told of in a chat with people outside `co`, and `co task keep-back` ends that at once. A task with neither is not told of; `co task show` says which was last.
- No file, but an option: `co task new … --slack S-0007` opens a task that somebody gave in Slack, so that its thread hears of it.
- No file, but three commands for Slack: `co slack say <task> --body-file -` says something in the task's thread, `co slack drop S-0007` turns down a task that is not open yet, and `co slack forget <link>` deletes a message's record and the application's answer to it. A task's team lead may use the first, the manager all three.
- No file, but two commands for the company's application in Slack: `co slack key` takes its two tokens and its API key at a terminal and keeps them in `~/.config/co/slack` (an empty line keeps the one that is there), and `co slack --door <socket>` runs it. launchd starts it with `CO_GIT` and `CO_CLAUDE`, the whole paths of git and claude. `co update` restarts the job `slack` before the daemon.
- No file, but two commands: `co ask` puts a question of a task to whom the asker's role escalates to, and `co answer` ends it or passes it on. A task with an open question does not close.
- **Questions that go straight to the owner:** those on a topic whose role in `routing.toml` is `owner`, those with an answer that ends a decision, and those with `co ask --kept-by P-…`. Any member asks them so, with `--step`, `--by` and `--undo`. `co decision add --keeps "<what>"` says what a decision leaves to the owner. An answer that ends such a decision says so on the page, with what it kept. A manager may take such a question back.
- No file, but an option: a manager's `co answer <question> --up "<advice>"` puts it on the owner's list, with `--step`, `--by` and `--undo`. The owner's answer ends it, wakes who needs it and is recorded as a decision with the whole words. `--decision P-…` ends one that the owner decided elsewhere. On the page, "Ask back" beside "Send" asks who asked, and the item stays.
