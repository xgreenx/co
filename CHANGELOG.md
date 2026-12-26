# Changes

What each version changes for a company, and what the company has to do. `co --version` prints the number of yours, and `python3 -I changes/changes.py` what `main` has and no version yet.

The middle number grows when a company has to do something: a settings file, a command or a stored line it relies on has changed or gone. The last one grows for all else.

## 0.9.0

**What you have to do**

- **Add `build/templates/card/compacted.md`:** what a member reads after a compaction, such as where to go on. `sample/`
  holds one, and `co settings check` calls a checkout without it wrong.
- **`co update name` is gone:** only the hook after a merge asked it. A script of yours that runs it reads
  `readlink bin/co-current` in its place, once `co update` ended. `co settings lay` writes the hook without it.
- **The bar `daemon_cost` in `checks.toml` is `thousand_commands = "25s"` in place of `percent`:** the daemon's processor time for each thousand commands. A share of a core rises with each member. `percent` still reads and judges nothing, so set the new one.
- **Some files of members' commands moved out of the daemon's folder:** `co agent`'s jobs, the look at what a reply asks,
  the log of a command's `co publish` and the indexes of `co callers keep` go to `~/.local/state/co/members/<id>`. Your
  `[lock]` leaves that folder open. The daemon writes `draft-words` and `indexes` in its own, `~/.local/state/co/<id>`:
  name them in `kept` and lay the lock before you take this version. Name `publish.log` there once it serves. Go on naming
  single places, not the whole folder: `co tell --file` and `co msg send --file` keep their files in its `words`, and
  `co pr merge` uses its `acts` and `copies`. `early`, `callers` and `judge` there are read no more: delete them.
- **Take `by_lot` and `both_halves` out of `questions.toml` before the update:** this version refuses a file that names
  them. The author of each change is asked the sets that fit it, and `co pr halves` is gone.
- **The daemon's copies of the repositories lie in one folder,** `copies` in its state, `~/.local/state/co/<id>`, and are
  fetched anew there. Where `kept` of your `[lock]` names `mirrors`, `program-mirrors`, `pressed-mirrors`,
  `traced-mirrors`, `compared`, `run-heads` or `reverts`, name `copies` too and lay the lock before you take this
  version. Once it serves, nothing reads those seven folders: delete them, and take their names out.
- **The daemon keeps where merged pull requests stand** in `merged` in its state, `~/.local/state/co/<id>`. Name `merged`
  in `kept` of your `[lock]` and lay the lock before you take this version.
- **The daemon keeps how far each row was when it was last told** in `last-stages.json` in its state, `~/.local/state/co/<id>`.
  Name `last-stages.json` in `kept` of your `[lock]` and lay the lock before you take this version.
- **Give each path of `[lock]` in `build/shell.toml` its rule in `permissions.deny` of `.claude/settings.json`:** one of `places`
  needs a `Read` rule, one of `kept` an `Edit` rule or a `Read` rule, and a `Write` rule needs an `Edit` rule for the same path
  beside it. `co settings check` of this version calls a path without its rule a fault and names the line to add, so a trial that
  runs the check stops there. A place that stood when the lock was laid and is gone is a fault too.

**What you may add**

- **No place is kept for a finished branch that another open request took in:** it leaves the line for a place at once, and the
  request with its commits can go ready. `co pr join` names such a branch in the request's text.
- **`co`'s own commands read GitHub without the owner's login.** `co pr link`, `co pr diff`, `co pr join`, `co pr state`,
  `co verdict`, `co finish` and the stop before a push read as the App; what the App isn't shown whole, the daemon reads
  for them, in the repositories that a member's `gh` may read too. Where no daemon answers, a command goes on by itself
  only while the login is open to it, and else says so in one line.
- **A branch that is deleted at GitHub gives up its place in the line at once,** also where its author was called, and the
  next one hears of it.
- **A member's `gh` read on the owner's login runs in the daemon.** `pr view`, `pr checks`, `pr list`, `issue`, `release` and
  `repo` reads and a `gh api` GET of a repository or of its parts by name get their text from there, so
  `~/.config/gh/hosts.yml` can be closed to every other program. It reads the accounts that the App is on, and public
  repositories; `gh` runs every other read itself, with the App's token once the login is closed to it.
- **`co github` shows the reads of each member on the owner's login,** as `member <name>` beside the daemon's own parts.
- **`co pr first <branch> --because "<why>"` puts a finished branch first in the line for a place,** on a team lead's word. Those
  it goes past read the reason, and a push to the branch keeps the word for a day. A branch whose row the owner cancelled
  leaves the line.
- **`co pr push`:** an owner of `[gate.push]` pushes a reviewed commit that its author cannot push, such as a change of
  a workflow, from the account gh is signed in as. It lands only as a fast-forward on a branch that is neither the
  default nor guarded, and pushes on a second call that names the digest of the change the first one printed. Any
  member of the task may make the first call: it prints the commits, the change and each commit's own change of a
  file below `.github/` that several touch, with hidden signs written out, and what the push still lacks. It needs
  the author's approve at that commit and the approves of others that `[gate.push]` and the paths ask for. A file
  below `.github/` needs the approve that its row of the new `[[gate.push.asked]]` asks for, such as a security
  auditor's that carries `not-critical`, at that commit and from a member who neither wrote nor pushes it; without
  it, or without a row, it needs `--decision`, a decision that names the commit or the push.
- **`page.notes` says what each note rests on and where it was learned:** a link to the pull request, or to the file as it
  was when the note was written, or the id of the decision.
- **`co callers` follows a change of JavaScript or TypeScript up to the buttons of the page,** from an index of
  scip-typescript. A button is named by its words, also where a function of the page makes it and hands the listener on to
  `addEventListener`; one without words, and any other listener, by its event and its function. What stands at the top of a
  script counts as code of that script.
- **A request may repair a merged one without a row of its own,** by `co pr link <task> <link> --mends <merged>`. It is then
  for the rows of the merged one, ended or not, whose author hears of it, and whoever reviewed that one is asked first.
- **A program may be tried with the made-up GitHub of another version,** by `co update try <program> --github <file>`: with
  that of the version that serves, a question it has no answer to shows before the install.
- **The daemon answers commands on Linux 6.5 and later too.** Until now it named its callers on macOS alone.
- **A reviewer can be asked about each trace from a command, a route or a duty to a function that the change touches.** With
  `[traces]` in `questions.toml`, `co pr diff` and `co verdict` without a decision print the traces and one question about
  each, at most `most` of them, the functions with few entry points first. Two reviewers get different ones while there are
  some left. The findings file answers under `traces`, and a later head asks again only where the function's own code is
  new.
- **The author says which functions got stricter:** `co pr link` lists the changed functions that something reaches and takes
  `"stricter"` beside `"answers"`; the traces then lead to those alone.
- **With `[ways]` the author is asked about the shortest ways up that no test goes through.** Both need the index that
  `co callers` reads; without it nothing is asked. An older `co` refuses both keys: add them once every machine runs this one.
- **`co leave T-0001/Row --back "<why>"` gives a row back** with one sentence: no question, no summary. It is offered at once
  to others than the one who gave it back, and the next member reads why.
- **`--request <member>` names who is to go on with your open request** for the row alone. That member gets a message.
  Whoever takes the row gets the request with it, but for one who reviewed it, who can't take the row. Without the name
  such a row is not given back. A request that is for other rows of yours too stays yours.
- **Who wrote a part of a request holds no review seat of it.**
- **A row that the plan meant for you** is free for your role once you gave it back, and it is not offered to you again.
- **`co settings project` sets a Rust repository up for co:** it lays the workflow that makes the index of who calls whom,
  and says what is missing of the checks, the traces and the questions. The README has a short guide.
- **`co aws session <profile>` prints a short session of an AWS account, for `credential_process` in `~/.aws/config`.** The
  daemon signs in, so the key can stay closed to every other program. `build/aws.toml` names the accounts, the role of each
  and the policies that cut it; without the file no session is handed out.
- **`[lock.vars]` in `shell.toml` names variables that a locked command starts with, each a path:** with `AWS_CONFIG_FILE`
  there, members' programs read a config of their own, and everybody else keeps `~/.aws/config`.
- **The table says of each stopped piece how it stood,** as something past: "Stopped by you. Before that it was being
  written", in place of "Before that: is being written".
- **Any Rust project can have its pull requests tried as the version that serves would try them,** by the action `trial/` and a
  `trial.toml` that names the command and the file that a version brings for it.
- **`co msg move M-…`** gives an ask of yours that its reader has not begun to a free member of the same role. The word that an
  ask has no answer after ten minutes names who is free. An ask that holds one of the words of `alone` in `limits.toml` is
  offered to nobody else; without that line `co`'s own words hold: funds, credential, password, passkey, secret, private key.
- **Another reviewer of the same role may end a `changes`,** once their review of a later commit judges each of its findings: `"lifts": [{"by": "<name>", "given": "<when>", "prior": […]}]` in the file of `co verdict --findings`. `co pr diff` shows the findings. Nobody with a part in the change may, and the manager's `changes` ends with its giver alone.
- **`co callers` finds the entry points of any Rust program without a file:** what axum, actix-web and jsonrpsee are
  given to answer, the handlers that utoipa describes, the servers of tonic, spawned tasks and threads, handlers of
  messages and events, functions open to other languages by `extern` or wasm-bindgen, and the public functions of a
  library that no program of the repository uses. `callers.toml` tells what a repository has beyond them, as before.
- **`closed_actions` in `aws.toml` names what no session of AWS does, whatever its policy allows:** a policy that only looks
  still reads the variables and the start scripts that settings hold, such as those `lambda:ListFunctions` prints.
- **`co docker` takes docker's own words,** such as `co docker run --rm postgres:18`, and becomes docker. A container that a
  member starts gets a name and the labels of `[container]` in `shell.toml`, with its member and task: the task of their
  hold, else of the row they took last. What the words say themselves holds.
- **It refuses** a mount that no container would see, one to write where containers only read, Docker's own socket, and an
  option that leads to another Docker. What `docker compose` and test libraries start gets no label.
- **`co run hand <script> …` starts a script that `by_hand` of `lanes.toml` names,** here and with the real programs on
  PATH past the stand-ins, for a script that writes what it builds into the clone. Any other is refused.
- **`co costs` says what joining pull requests spared** in the last seven days, a line for each repository: how many requests
  took how many pieces in, and how many reviews and runs of ci those did not have.
- **`co callers traces` prints every trace** between what a change changes and the commands, hooks, duties, routes and files
  that reach it, one on a line, with how many there are. Past ten it prints the shortest from each entry point and the
  command for the rest. Names that call each other in a circle stand below.
- **The daemon keeps the traces of each request under review,** once its head has an index, also after the merge.
  `co callers traces <link>` prints them.
- **`co callers of` leaves no changed name out for want of time,** and follows a call that the change adds between two
  functions it leaves as they are.
- **The daemon keeps the indexes of each repository** whose workflow `callers.yml` ran, and takes none from a run of a fork.
- **A repository has at most five open requests that are ready or finished:** the next `gh pr create`, a draft too, and the
  next `gh pr ready` are refused with the name of the open request that lies nearest, its author and the files both
  change. A draft is finished once its tests passed and its last commit is ten minutes old. Only a request that a member
  goes on with counts. `most_ready` of the repository's `[[main]]` row in `runs.toml` sets another number.
- **`co pr join <link>` puts the commits of your branch onto the branch of another request,** each with its author. The
  request's text lists the piece, its author is told, your own request is closed with a link and its rows go along. A
  conflict pushes nothing and names the files.
- **One that has to stand alone says why** in a line of its text: `Alone: <why>`. It joins no other, and waits for a place like the rest.
- **Where a repository has more already, the authors of the youngest hear which older one to join,** once for each request,
  with the command.
- **A Rust project may test that a piece of it asks once for many things,** with the crate `co-growth`: it counts queries that
  sqlx sends to Postgres, calls over HTTP or whatever the project names, at two sizes, and holds them against a line that
  says what may grow.
- **A review may be asked half of its role's questions,** by `review = "half"` of `asked_at_once` in `questions.toml`. Those
  that fit the change come first, and one that does not says so.
- **A question may be asked at every review of a role,** by `each_review = true` of its set. A set that names no
  role is then asked at every review.
- **Code that a change adds has its traces too.** Where the index is of an earlier commit, `co callers` reads each file that
  differs since then, whoever changed it, and follows a new function through them to the first caller that the index knows.
- **A name that the code has twice** gets the traces of each, told apart by the path before the call, by the type or the
  module that the file names, or, where nothing tells, as unsure. One that only a test has besides counts once.
- **A name without a trace says why:** that it is newer than the index and no call of it was found, or which name above it is.
- **`co callers traces --all` prints 10,000 traces or 16 MiB at the most** and says how many it left out.
- **A page may ask `page.stream` with `by_topic=true`:** the answer then has each topic by itself, so another view brings
  only the topics that the page did not hold. The decisions and the open requests of a task are entries of their own
  there, `decided` and `requests`, and a row that moves no longer sends them again. The sample is
  `page.stream.by_topic.json`. Without the word the answer stays as it was.
- **The index of who calls whom can come from the compiler:** `co-callers compile <folder> <commit> <index>` builds a Rust
  repository and has the compiler write down each function's calls, constants and types. Tests are built too, so that an
  entry point is told as tested by real calls. The folder keeps the build, and the next commit builds again what it
  reaches.
- **`co callers of` and `co callers traces` tell what is missing:** a file that does not parse, tests that do not compile,
  and code for another system, whose callers are not known.
- **The daemon brings each new version of `co` by itself** once `version.toml` names a row for it: `[next]` with `row =
  "T-0001/Menu"`. It calls `co version next`, links the request to that row in its own name and opens it to the reviewers.
  With every review in, it merges the request, but only the very commit that passed its trial, that changes the pin alone,
  and whose checks, checksum and signed record are right at that moment. `co pr hold`, a `changes` or a stop keeps it. A
  team lead hears what stops it. Each version that passes its look says how long its changes waited since their merge.
- **The company's main checkout may follow main by itself,** by `follow = true` in `version.toml`. After each merge the daemon
  moves it forward. It waits while a version is on its way. It stays where it is, and a team lead hears why once, where a
  new commit is not a merge with passed checks and every review in, where the settings check finds a new fault, where a
  file was changed by hand, or where a commit's message has a line that begins with `Not yet:`.
- **The table tells the owner in plain words why a piece stands still:** a stopped one reads "Stopped by you. Before that it
  waited for" what it names, and one in its steps "is being written, step 3 of 7". What a member has to do about it stays
  with the members.
- **A version is built with a third less compiler work on co's own crates:** link-time optimisation is off. The program is
  about 20 MB larger.
- **`settings_check = true` in `[gate.merge.self]` of `approvals.toml`** lets the company's own repository, once `repos`
  names it, merge complete lines by itself without a job on GitHub. Where GitHub requires no check there, the settings
  check of the merge stands for it, made on the newest `main` just before. A fault keeps the request, and so does a check
  that can't run. For any other repository the key changes nothing: its files are not checked.
- **Who reviews or wrote a change is told why callers of it may be missing,** beside the traces and also where there is none: its crate is outside the workspace, its file is in no crate that was compiled, or its function is compiled for another system. `co callers` names a crate outside the workspace only to a change in it.
- **`co callers of` prints where a person or a program comes in to what a change changes:** each command, hook, duty, route
  and file once, with its shortest trace to each changed function. `--names` prints each changed function with all that
  call it. Commands that clap reads are known by themselves; `callers.toml` at the top of a repository tells the rest.
- **The daemon keeps the index it reads,** of the newest state of main and of each open request that is no draft, once a
  workflow `callers.yml` of the repository made them. `co callers keep` makes one by hand from a SCIP file, such as
  `rust-analyzer scip` writes: it answers the session that made it, where the daemon has none.
- **Who takes away or alters a command, an option or a field that is read hears where else it is used:** in the scripts,
  the workflows, the texts and the settings of its repository and of the project's others (`projects.toml`). `co callers uses` prints
  each place, and with `[uses]` in `questions.toml` the author and each reviewer
  of a change are told the first ones.

**Changed**

- **A request with a workflow file merges once its required checks passed:** GitHub calls it blocked to an App that may
  not write workflows. `co pr merge` and the merge by itself now ask at the start with the login that merges, and
  `co pr state` says so.
- **A run of the queue compiles in no cache that macOS keeps on the slow cores.** Where the server on `SCCACHE_SERVER_PORT`
  was started in the background class, the run takes the next free port, and a team lead hears which process it is.
- **Whose run takes three times its usual time hears of it once,** from ten minutes on, with the load of the machine.
- **A decision on a feature that a finished row built names that row, and asks for no new one.** `co decision add` and
  `co decision work` said that no open row builds it.
- **`co docker run` waits up to 60 seconds for docker's own help,** where a busy Mac took longer than 10 and the container
  did not start.
- **`co settings lay --lock` counts the open places where nobody can tell who asks.** It refused, after the lock was laid.
- **Whoever is told of a free place keeps it for its 15 minutes,** through a push, and from `gh pr create --draft` until
  `gh pr ready`. Both gave the place away, and the change stood at the end of the line again.
- **A finished branch that waits for a place keeps its author from no other row,** also where they had several rows without
  a request as it joined the line: its row is known once no other is left that it may be for.
- **A check that the branch's rules do not require holds back no merge by itself,** neither while it runs nor once it failed, where the required ones passed. The author hears that every review is in at that moment too. Whoever merges by hand still reads which checks failed or run.
- **A command of a hired member learns the caller's name from the staff's log alone.** It read the log of every task for
  that; `co gripe` read 304 files at 300 tasks, and reads 1.
- **`co update` names only what proves a commit.** It no longer tells how the checks of `co` on macOS went, which never
  held an update back.
- **A daemon over a copy of a store takes the settings as it runs,** as the company's own does. It watches nothing of
  `runs.toml` and answered each change with the wish to start anew.
- **Whether a decision holds is told from the task that is kept,** by a look at its log's time. It read the whole log at each ask.
- **`co pr diff` reads the change once.** It asked git for the same diff, the same files and the same commits a second time
  for what it prints above the change.
- **The warning that GitHub's limit runs out comes again.** Its record from the version before did not read, so that part of the daemon failed at every turn.
- **A job of the daemon that fails waits a minute at least:** one whose next look had passed meanwhile ran again without
  a pause.
- **A change of a file's kind calls its reviewers again:** one approved as a program that becomes a link, or any such
  change, is read anew by whoever approved it.
- **A service starts anew for its own settings alone:** what it read in a folder that is gone, as where it checks a
  commit's settings, is no change.
- **A copy of a repository whose removal broke off is made again.** Every compare in it failed until somebody deleted the
  folder.
- **A hold that stands for another member's finding ends by that member's word:** `co pr hold <PR> --reason "<why>" --for <member
  or message>` keeps whose finding it is. `co pr unhold` then takes `--yes <the number of that member's message>` from whoever
  set the hold: a message to them from after it that links the pull request, or answers one of theirs that does. The member
  ends it without one, and a manager any, as before. `co pr state`, a refused merge and the note on a merge line name who
  has to speak.
- **The merge line of a joint request names the reviews that this request lacks,** as its merge asks them, and none of the
  requests it joins: a draft among them can have no review.
- **A kept token of the App is read without a program.** `co` asks git's credential cache on its socket, in a tenth of a millisecond; it started `git credential-cache` each time, about 35 ms, and the daemon did so several times a second.
- **A write that landed is no longer told as failed** where git ended badly after it and the branch could not be read just then. Its caller might have written the same again.
- **`co pr merge <link> --at <head>` merges a joint request by a merge commit** where the merge line at that head says
  `--joint`. It merged as the repository's method has it, and the requests that the joint one held stayed open.
- **A request of the company's own repository reaches the owner's list by the settings check alone,** where GitHub
  requires no check, `settings_check` of `[gate.merge.self]` is on and `[[gate.merge.tested]]` asks for no run. It needed
  a row there before.
- **`co wait list --follow` is gone,** and so is the daemon's answer `wait.follow`. `co wait list --json` prints the list once.
- **Whether a base branch holds what a pull request merged is told by the daemon's own copy of the repository.** GitHub was
  asked at each start, and again after each push to the branch where the answer was no. A merge still asks GitHub.
- **A live row whose look waits for an open step costs no read of its task's log.** The daemon read the whole log at each
  change of a task.
- **What mends a red main branch goes first in line for a place,** where `stops_merges` lets nothing else merge there: its
  text names the red run, `Mends: <its link>`. While all places are taken, a team lead is asked once to make room.
- **The company's main checkout follows a merge as soon as the look for a next version has ended.** Both start at the same
  push, and the checkout, held back by a look that found nothing, was moved only five minutes later.
- **A merge is tried once for each pair of commits:** the daemon keeps which base and head it tried for an open request,
  passes over the same two at the next event, and tries all others of a repository with one git instead of one for each.
- **A request that merges while its merge line is judged brings no notice** that the line does not merge by itself.
- **`co pr state` of a merged pull request answers from the disk:** the daemon asks GitHub once from an hour after the merge
  on, once its checks ended, and puts the reviewers' verdicts in as the store has them. It answers so for a request that a
  task links, and names the request's page for what people wrote there.
- **`co pr join <link> --row <row>` takes a merged request too,** where it brought work of yours in: it records that the
  request is for those rows, and writes nothing else. A take that is refused for a piece in work names the command.
- **The leads hear when the App's key file is missing,** and a refusal is kept until its message is out.
- **`co pr push` takes a new branch once `main` moved:** it reads `main` from the repository, where it refused a branch
  made before.
- **`co decision add --features` writes a new row's plain words:** `what`, `why` and `gives`, in a plan that has a column
  for them, which refused each such row. The file that the command prints reads as it stands.
- **A member of another harness takes a row that names it alone,** `only <name>`, and no other.
- **A version passes the trial of the one before it again.** It names the first file it asks GitHub for as earlier versions do,
  so the made-up GitHub of their trial answers it.
- **24 asks of `page.stream` may wait at once**, not 8. A page keeps two, and one that it broke off keeps its place for up to a minute, so a page hidden and shown a few times in a row was refused.
- **A piece goes only to a member who has nothing to write.** `co take` refuses one while another is in work, no offer reaches such a member, and a plan that names it is refused with the names of those who are free. What waits for a review, a check, a merge or a version does not count; what a review sent back does. A part split off the piece in hand since its take goes through, and so does the mend of a live fault: `co take <task> <row> --mend "<what broke>"`.
- **The main checkout follows a merge that moved a pinned line on no review:** it asks of a merge what the merge itself
  asked, so none of them waits for a pull by hand.
- **A place in a repository that is not listed as public says so itself,** in what the author and the reviewers of a change
  are told of its names and in `co callers uses`: a thread of the change then tells the name alone.
- **`co pr push --decision` takes a standing decision:** one that names neither the commit nor the push counts once an
  architect and a security auditor each name it in their approve of that commit, `--checks covers:P-…`.
- **`co pr push` prints one digest for one change.** It shortened the files' ids by the size of the repository, so two
  members who read the same change could see two digests.
- **`co git` holds a push against a stop by each address it goes to:** those of the remote named, or of the one that git
  chooses. A push to a remote other than `origin` went with a word on standard error.
- **Where `co git` can't ask whether a stop holds a push, it refuses the push of a member whose own work in that repository
  is held,** and says what to do. Such a push went with a warning. Every other push goes with it as before, and so does one
  whose answer only takes too long.
- **`co git` asks GitHub about a push only where the stop holds something that the push can be for.**
- **A question ended with an item of the owner's list (`co answer --same-as`) holds what waits for it** until that item is
  answered. A row let go with such a question was offered again at once.
- **A merge that GitHub refused is told to the sender of the line it was started on,** and the second try waits its
  minute, whatever happens meanwhile. A cause that is back after a start is told again.
- **Another machine that refuses the sign-in is told apart from one that is down:** the run's output says so, and a team
  lead hears of it once, until a run goes over again.
- **`co take` asks for an empty conversation only of a member that `co` begins one for.** A member whose other rows wait
  for a review, a version or a last look was refused, and nothing began the conversation it was told to wait for.
- **A row let go before anything was written for it** asks for no empty conversation.
- **The report of pinned versions works for any two places:** `places = ["staging", "production"]` under `[versions]` in
  `page.toml` names them. Without it they stay `testnet` and `mainnet`, and `versions.read` answers with their names.
- **A pull request of up to 250 commits is judged like any other,** where a hundred were the most: `co` reads all pages
  of them. GitHub lists no more than 250, so a longer one is refused as before, and so is one with a page missing or a
  push between two pages.
- **`co pr state` answers sooner:** the daemon names who holds a request from the members it keeps, and no longer reads
  every task for it.
- **A review no longer stops at a commit that the clone lacks:** `co pr diff` and `co verdict` read it in a repository of their own beside the clone, which `co` fills from GitHub. `co verdict` measures a read since the last verdict in the current directory where nobody names a `--clone`.
- **A verdict that is refused because the change moved on,** or has to be read whole again, prints what is unread above the refusal.
- **A command whose reader closes its output early,** as `head` does, still does all of its work, and says nothing of it. A message printed to it stays unread.
- **An answer to `co pr link` names the commit it led to by its first seven digits or more,** among the commits of that pull request.
- **A review goes to whoever of its role is free.** Each of them hears of an open review at once, and one at work as its
  turn ends; `co pr take` gives it to the first, for 15 minutes and once for 15 more. Without a verdict it is open to the
  role again. After a push the last reader has it first, while free.
- **`co pr state` and `co verdict` print what `co settings check` finds at a request's merge with main**, for a request
  into the company's own repository that changes a file the check reads. Until now it showed at the merge alone.
- **An ask to a role that nobody began in ten minutes moves to a free member of it,** as a review does. It stays while its
  reader has read it and is at work, and while nobody else is free.
- **`co staff let --decision` takes only a decision that holds** and that was said after the stop. The stop counts from when
  it was said, not from when it was written down.
- **A row is done once somebody saw it work, not before:** the message after a merge no longer says that a row ends all the
  same where it shows itself over days. It stays open, and once `co remind add <day> … --row <task>/<row>` is set for the
  day there is something to see, nobody asks for the look before that day.
- **`co plan steps <task>/<row> --open <number>` takes the step `live:` too:** a row that was done is open again with it.
- **A rule that lists members takes a role too:** `next_piece`, `news` and `fresh_start` of `routing.toml`, `for` of
  `fresh.toml`, and `only` and `all-but` of the lock in `shell.toml`.
- **`co run add` looks once where it looked two and three times:** one list of the clone's branches where the run is of a
  branch's last commit, and one read of the queue's folder while it holds the queue.
- **`co run add` answers sooner.** It asks GitHub what it shows while it reads the clone's files, and searches for the company's names
  in the files alone that differ from `main` as last fetched. `co costs` lists it now, as it does `co run list`, `out` and `hold`.
- **A look at the queue takes as long as its open runs need:** it looks for each run by its number, from the first that
  is not over, and no longer goes through the files of every run of a week.
- **A run reaches the other machine from inside a sandbox too,** such as macOS's lock on a member's commands. `co` packs the
  commit in an empty repository of its own that borrows the clone's objects, so no program that the clone names starts.
- **A run reaches the other machine through the daemon,** which starts the call for the installed `co`. The run's own
  process needs neither ssh nor the machine's key.
- **The end of a run looks at the callers' index of its own repository alone,** and all of them are looked at every 15
  minutes. Which repositories have no such workflow is kept across starts of the daemon.
- **A change of a setting that the daemon reads at each use no longer starts it anew:** `co update` leaves it running for the questions, the scopes, the labels of `shell.toml`, the times and the others of that kind.
- **`co cargo`, `co forge` and `co playwright` take `--stand-in`,** for a stand-in of the program on PATH that hands its
  words over: a run put into the queue then ends with exit code 75 and says that no result is there yet, so that
  `cargo test && git push` stops; a light command keeps the program's own code.
- **A stand-in's call that the queue does not take starts the real program at once,** as it did before the stand-in:
  `cargo update`, `cargo clean`, `forge fmt` and the like; the owner's commands stay refused. `co cargo` typed by hand
  still refuses what is neither queued nor light. `co playwright` has npx install no Playwright for a light command:
  it starts the project's own, or one from npx's cache or a global install.
- **A session's start is shorter.** The line of the owner's stop counts the single rows that go on where there are
  several, and `co next` names them. How a message is answered stands beside each message, `--notice` and `--ask` with it.
- **While the owner's stop stands, a start lists the decisions for the rows that go on,** and names the member's rows that
  are stopped. Their decisions come once they go on again.
- **A new version of `co` reads on where the last one stopped.** The count of usage and the marks taken of transcripts
  stay kept as long as what is read of a line stays the same. Before, a field that went or any change beside the reading
  had every transcript read again from its start.
- **A start of the daemon says once how many open requests GitHub has not told of yet, and once that it told of each.** It
  logged the same warning for each of them at every ask. One that a look leaves untold has a line of its own.
- **`co pr state` right after a push names the new head and says what is not told of it yet.** It printed the head before
  until the daemon and GitHub had heard of the push, or refused where GitHub named two heads. A merge refuses there as
  before.
- **A task's `status.md` is written once before each push**, not with each event. A store that publishes nothing gets it with
  each write as before.
- **A stop that lets some work go on no longer holds the review of a request from outside the company.** Such a review is
  called for, offered and taken as usual, and the runs of its row go. A row is one where its files cell ends with `none, a
  review`; the request is the first that its label links. The merge of the request, and a change of ours in it, wait as
  before.
- **`co run stop` ends a run only of a workflow the company names:** each `[[stops]]` row in `runs.toml` gives a
  repository and its workflows by file name, such as `repo = "acme/site"` and `workflows = ["ci.yml"]`. A repository
  named nowhere is refused before GitHub is asked; a run of a workflow not named, a release's say, is refused before
  anything is cancelled. `co run again` is unchanged.
- **The table of all unfinished work costs about an eighth of what it did:** how far a row is was worked out by a search
  through the whole log of its task, once for each row. A task now knows the requests and the events of each row as its log
  is read.
- **A task's log is read whole where it is kept in parts,** `events-0001.jsonl` and on, before `events.jsonl`. No log is
  cut yet.
- **A task's log past 256 kB is closed as a part,** `events-0001.jsonl` and on, by the write that adds the next line, in the
  same commit. That line begins the new `events.jsonl`. Each line stays, and each write stores a short file again, not
  the whole history. A `co` from before logs in parts reads only the newest file.
- **A `[[text]]` of `build/expected.toml` can forbid a pattern:** `lacks-like` holds regular expressions that no line of the
  text has, and `of = { tables-but = [files] }` asks every table of `build/` but those. So `co settings check` finds a member's
  name where the settings mean a role.
- **`co callers` names the right line where its index is older than the change's base,** in files too that the change
  leaves alone. A call that has gone since is told as gone.
- **A transcript is read backwards a chunk at a time, and each chunk once.** Each line back read 64 KB anew, at the end of
  every turn too.
- **`co update try` passes inside a sandbox,** where none starts for the duties, and says that it read no record.
- **`co self-merge try` answers at once from the daemon,** with the time of the judgement: of the last one that a merge line
  got, else of a first one. Where something changed since, it says so and judges anew beside the answer. A merge asks
  GitHub anew as before.
- **An account whose GitHub limit is used up holds up its own pull requests alone.** A read of several accounts'
  requests told nothing of any of them once one limit ran out. What reads many now takes those that were read, and asks
  about the others again; `co needs` and `co next` say what they could not read, and a merge still waits for all of it.
- **`co verdict` takes from the daemon which earlier verdicts count,** and asks GitHub for the request itself and its files.
  It asked eight times, one after another.
- **`co version` and `co update` find cargo where rustup puts it,** `~/.cargo/bin` or `$CARGO_HOME/bin`, also where launchd
  started them: the `PATH` of its jobs has no such folder.
- **A version that lays another text in the company's checkout, such as `bin/co`, brings it in its own request:** before, its
  trial stopped at the settings check. The daemon leaves the merge of such a request to a manager.
- **The check before a merge lets such a text pass in the very commit that the version's trial on this machine passed.** In any
  other request a text that differs from co's stays a fault.
- **The trial of a version reads the records of the one before.** The daemon that serves writes its duties' records over a store of made-up content, and the daemon under trial has to read them. The trial says how many there were, or which duty can't read its own and why. `co update try` does the same where a program serves at `bin/co-current`.
- **A version of `co` that starts while the main checkout moves waits for it.** It ended without a word, and the next look came
  with the next push, or an hour later.
- **`co needs` writes the wait of an approved request as other times:** `2 h`, no more `2 h 0 min`. A member whose name on
  a task is empty shows by the staff's name, or by its session.
- **A row that waits says who ends the wait** where `co` does not see it happen: its owner tells it, or the team lead mends the plan. It read "co cannot follow that".
- **`page.table` lists what a waiting row waits for** as `waits`: a row, a request, a question, a release or a run, each
  in plain words and with whether it can still come. The words of a next step are whole: "is being written", "is
  approved, is merged next".
- **A write to the store asks git its three questions at the same time.** They ran in turn under the store's lock, which each
  other writer waits for: 98 ms, now 65, on a store of some 8,000 files.
- **A write of the task store that meets no other starts one git while it holds the store's lock:** `git fast-import`,
  which commits what the write holds. Seven started under it. Whether an edit waits is asked before the lock, and the
  index follows the branch after it. A write that waited for another's lock asks that once more under it, before it commits.
- **An edit made to a file while a write commits stays on the disk until the next write,** which commits a person's and
  drops one to a log. A write that such an edit met at each of three tries failed.
- **A command that writes takes the tasks and plans as the store keeps them,** and reads again only those it changes itself.
  `co finish` read nine files for each task of the store and reads four now, `co take` four and now two.
- **`co verdict` refuses an approve that lacks a check which the merge asks of the reviewer's role,** as `[[gate.merge.asked]]`
  of `approvals.toml` names it, and names the files. The reviewer adds the check to `--checks`, or says with
  `--critical "<why>"` why the merge stays the owner's: the task's team lead gets the sentence.
- **An event of GitHub has only those merge states asked again that it can move:** of the request or the commit it names, of
  the requests into a branch that was pushed to, and of all of a repository where one opened, closed or merged.
- **The reviews of a task are read anew only once its request, or the branch that one merges into, moved:** each push and
  each request that opened or changed had those of every task of the repository read.
- **An event of a request sends an open page its time alone:** `page.stream` sent the task's whole entry again, with all
  its decisions, since the request's `since` stood in it and moved with each event. `since` is null now, in `page.tasks`
  too.
- **An index of callers says who made it.** One that `co callers keep` keeps is a member's own: the one of a run that
  passed goes before it, and an answer by a member's index says so.
- **A reply that asks what an item of the owner's list asks already holds no turn, and the judge names the item.** It read
  only an item's title; now it reads the task, where that stands, what the owner does, the answers and the link.
- **An offer and the next piece begin with why their reader is free,** "You are free: your 2 open pieces wait for others (Fee for its review, Menu for a version).", and end with what goes first when a review sends one back.
- **A request that `co version next` opened, and ended before it told the daemon,** is offered to its reviewers at the next
  call, a version's and a number's.
- **`co pr diff` of a request from outside ends with what the lint finds:** the free functions for a type that its Rust
  adds, each with its line, read in the reviewer's own clone, to post with the review. A file the lint cannot read is
  named and the rest still reads.
- **`co update` names the file for which a service starts anew.** Beside "the settings … read changed" it says for each service which file no longer reads as it did, that a file's text could not be told, or that the service has no notes.
- **The questions and answers on a pull request are kept in a file of its own,** `answers/<owner>-<repo>-<n>.jsonl` in
  its task's folder, so that a write for one request no longer rewrites those of all others. `answers.jsonl` of a task
  is still read for a request without its own file, and the first new line for one brings its older lines along.
- **`callers.yml` makes the index of who calls whom out of the compiler's calls,** and reads the code with rust-analyzer
  where it does not compile. `main` keeps the first build of the day, which each later run begins from.
- **The index of calls reads each Rust workspace of a repository,** wherever its folder lies: one for each `Cargo.toml`
  with a `Cargo.lock` beside it. It names a workspace below the top that does not compile, and reads the others.
- **The daemon asks GitHub again only for the checks of a request that may have moved:** an event names it, or it read
  them five minutes ago.
- **A take, a link and the daemon's duties** ask for the time of a task's log once. `co next` reads a task's plan only
  for its lead, and `co run add` reads no task for a row that a stop lets go on.
- **`co disk` lists the same from inside a sandbox,** such as macOS's lock on a member's commands. A clone that does not read
  stands among what stays, with why.
- **`co take` without words asks the daemon for the free rows and answers in 0.3 s in place of 1.7 s** on a store of some
  hundred tasks. It starts no program, and without a daemon it says that none answers.
- **An offer of free rows costs the daemon one read of the plans and one commit,** however many rows and members it names. It was one of each for every row, and a read of all plans for every member.
- **How far the rows are is told without reading the tasks' logs again.**
- **`co disk --stays` names the container** that keeps an image or a folder. One that `co docker` started has its member and task in the name.
- The message of a full disk costs the daemon about half as much: it looks at files only in folders that something entered or left within the last day. A file written in place in any other folder counts nothing.
- **`co costs` names nearly all of the daemon's processor time.** What a thread does outside its turns counts for the part
  that the thread's name says, and the sending of an answer counts for its route. New among the parts: `connection`, and
  `news` of each duty that waits for a change.
- **Finished work that the limit of ready requests keeps out waits in line,** and its author takes another piece meanwhile.
  The first in line hears as soon as a place is free, and the next one after 15 minutes. A draft waits once its author
  approved it at its last commit; a push takes a branch out of the line.
- **A row whose change another member took into a request of theirs leaves its own member free,** also while that is a draft,
  has a red check or has changes asked for.
- **`co` reads GitHub where `gh`'s login file is closed to it:** `co verdict`, `co git`, `co pr state`, `link`, `diff` and
  `join` give the `gh` that they start an empty settings folder there.
- **The daemon reads GitHub over connections it keeps open**, as the App, in place of a `gh` for each read. Reads on your own
  login, writes, job logs and artifacts still go through `gh`, and every read does where `HTTPS_PROXY` is set. Where the App
  gives no token for an account, the daemon's log says so once.
- **After a used-up limit the reads wait until the time GitHub names**, an hour at most, in place of a minute.
- **All merge lines that may merge by themselves are read together:** the daemon asks for the checks of 25 requests and the
  state of 5 in one call each, and once for all how the default branch stands. What merges is still read once more right
  before.
- **`co needs` answers at once:** the daemon keeps what it asks GitHub for, reads it again once an event of GitHub names it,
  and all of it after five minutes. The command asks the daemon alone, so it needs one that runs; in the first moments after
  its start it says that GitHub has not told yet.
- **A pull request that adds a free function for a type stays a draft:** `co pr link` names each such function with its
  line, `gh pr ready` refuses while one is left, and the author of a ready one hears of it after a push. It works in
  every repository that has Rust, wherever its code lies, and needs nothing set up there.
- **Nobody reviews a draft.** `co` refuses a verdict on one but for its author's; the words of that verdict are kept, and
  `co verdict` prints them once the request is ready. Who asks for a review of a draft is told that it is one. `co queue`
  lists no draft.
- **A command under the lock signs in to its own machine over none of its addresses,** and starts no `ssh` connection over IPv6. One to another machine goes over IPv4.
- **`co version` no longer starts the rehearsal of the watcher's duties.** `co update duties <program>` starts one and
  prints what it found; it takes the program alone, and tells no team lead.
- **The daemon no longer reads `drill/history.txt` in the work folder:** no notice comes of a nightly drill that failed or
  left no line. `co version` tries each program before it serves.
- **The daemon asks GitHub for the bases of all requests in one call** where it looks for approved requests, for those that wait for a team lead's approve and for those whose author is gone. It asked for each by a call of its own.
- **At the level `debug` its log says what each turn of a duty asked of the system:** the programs started, the store's files read with their bytes, and the files looked at.
- **A free place among the ready requests goes to one of them:** a request that was let in keeps its place until GitHub
  shows it as ready. The next in line was called for the same place in between, and then refused.
- **The daemon asks GitHub once for all open requests** where it asked for each of them: the base, the parents of the last commit and the changed files of a request were a call each when it looked for whom to call to a review, and the parents a call where it looked for approved requests, for those that wait for a team lead and for those whose author is gone. A request that renames a file, or changes more than a hundred, still has its files read by a call of its own.
- **`co pr join` names your commits alone** under "Joined": those that came to your branch from the base are left out.
- **`co settings check` calls rules of Claude Code that do not read a fault,** such as a `permissions.deny` that is no list. It passed
  them over without a word.
- **`co settings check` tells each member that `build/limits.toml` or a `[[limits]]` case of `build/expected.toml` names
  and the staff lacks:** `<file>: <name> is no member of the staff`. It refuses nothing: no merge, and the main checkout
  follows main. A team lead hears each such name on main once. Mend it by hiring the member or taking the name out.
- **`co github` prints what the co daemon asked of GitHub in the last hour,** `--day` in the last 24: each login's calls by
  the part of the daemon that made them and by route, beside what GitHub says is used of its limits. A developer is told
  when a limit would be used up within half an hour, with the part that asks most, or that others on
  the login used it.
- **The daemon goes on after a `co version` typed by hand,** where it brings the versions: it links and offers a request that
  the call opened without `--row`, and looks for the next version once one is live. Before, it waited for other news.
- **`co version next --again`** tries a version once more whose trial failed, or that the company went back from, once the
  cause is mended elsewhere; `--done` passes it over, as before.
- **`co self-merge try` says of a version's own request what the daemon does with it.**
- **A member's `git` and `gh` get the App's token from the daemon,** which logs who asked for which repository. The
  token may do what the call needs and no more: a push writes code, a comment writes on issues and pull requests.
- **`co gh-app token` is gone.** `gh` and `git` take their token themselves.
- **The daemon says whether one more request opens,** from a list it keeps of each repository's open ones: it asks GitHub
  again only once an event of that repository came, and for a draft that is to be ready. Without a daemon that answers,
  `gh` runs, and standard error says so.
- **The nearest request is one where a join holds up least:** first one that nobody reads and that has under 500 changed
  lines, then a larger one that nobody reads, then the one with the fewest verdicts. Only where each says why it stands
  alone does the refusal say to wait.
- **`co pr join` takes a request of any size,** and refuses `--row` where the branch has a request, whose rows go along.
- **`co pr join` from a branch without a request** is for your open row there, or for those `--row` names. The author's
  later `co pr link --row` keeps the rows that others joined.
- **A file that goes with a text is stored by the daemon:** `co tell --file` and `co msg send --file` lay it in the folder of
  the members' commands, and the daemon takes a copy from there. What was laid goes at once, or after an hour where the
  command was stopped.
- **The daemon takes a change of `approvals.toml`, `limits.toml` and `routing.toml` as it runs.** `co update` asks it to: it reads and checks all of them with `roles.toml` first, and goes by all or by none. Where one does not read, the update stops, the managers hear of it, and the daemon goes on by what it had. Another `writer` under `[store]`, and each file that `co settings` prints beside these three and `runs.toml`, still start it anew.
- **The daemon alone works out which earlier approvals still count, and every command asks it.** A merge, a merge by itself
  and a button of the page are refused while it gives no answer; they read GitHub themselves before. `co verdict`,
  `co pr link` and `co pr tag` go on under a warning, and a merge asks again. A session can't start the company's daemon:
  `co daemon` there takes `--tasks <folder>`, a copy of the store.
- **The hook after a merge starts `co update` at once,** also where the pin names no release and the program is built. It
  runs `build/lane/turn.py` no more, so a company may delete that script. `co settings lay` writes the new hook.
- **The daemon takes GitHub's limits from the head of each answer,** those that `gh` carries too. It asks for them only
  where no answer told of one for ten minutes, in place of once a minute for each login.
- **`co settings check` no longer goes through every file of the places that the lock closes,** which took seconds. It still
  compares the lock's laid files and the places themselves with the table.
- **`co lock check` prints what reads under the lock all the same:** a file in a closed place with a second name, or a link
  that leads out of one. `co lock on` and `co settings lay --lock` print it too. The daemon looks once a day and after each
  change of the lock. The look tells a count, and `co lock check` prints the places to a lead.
- **`co settings check` refuses a word of the lock that is neither a role nor a member:** in `only` or `all-but` of `[lock]`
  in `shell.toml`. It tells of one who left the staff.
- **The owner's page is told what changed, not to read again:** `page.stream` gives the table of all unfinished work,
  with all that `page.tasks` says of a task or a row, the staff, the tests, the holds and merges, the unread counts, what
  waits for the owner, and the disk: whole at first, then each row, epic, order, member, request, run, hold, merge, count,
  item or kind of what could go that changed alone. An item that was put off comes back at its time. Whoever was away
  names the state it holds and gets what it missed; `topics` names what a caller wants, the table where it names none, and
  only that is worked out. With `anew=true` it is worked out after the ask came and answered at once, for a page whose
  owner just pressed a button. A topic that does not read is called unread, and the others go on.
- **The owner's page can show what cost the members time:** the route `page.gripes` answers what `co gripes --all` prints, less what
  `page.toml` keeps off the page.
- **`co settings check` and `co update` read a page's files with one start of git,** not one for each file.
- **The application in Slack reaches no server of its own Mac on port 443,** and others over IPv4 alone. `co settings lay` lays its new `build/slack/sandbox`.
- **The daemon takes less of the processor:** it reads the staff's log again only once that changed, and the duties that
  look for runs which are over and at the week's budget rest ten seconds after a pass.
- **The table keeps the stage of each row through a start of the daemon.** What was last told is kept on the disk, and stands,
  marked as last known, until GitHub is read anew: in `page.table` as `last_known`, in `co order` and `co task show` in words.
  Before, a row with a request had no stage until all requests were read. Nothing is decided by a stage that is last known.
- **A change of `runs.toml` is taken as the daemon runs,** as one of routing, approvals or limits is: the daemon starts anew for
  it no more, except where it left a part of the file off at its start.
- **`co task list` asks GitHub nothing.** It prints a pull request merged or closed as the daemon recorded it, which it does
  as soon as GitHub tells it.
- **A fetch of main begins again where another one moved `origin/main` under it:** `co version`, the merge of a request,
  the main checkout that follows main and the pin of a task no longer stop at git's "cannot lock ref".
- **The usage of the accounts takes less of the daemon:** a folder of transcripts that did not change is not listed
  again, and a subagent's transcript is looked at once, not twice.
- **The daemon goes through the verdicts on a request once for each look at it.** It did so up to five times to learn whether the request waits for its lead alone.
- **A look for rows that nobody works on reads the queue's runs from the newest back to the row's take,** and none where every row shows work. It read each run that the queue holds. A run from before the take is no sign of work on the row.
- **The daemon asks its own copy whether a base holds a commit,** to tell which reviews still count: a start asked GitHub
  for that again, once for each review's base. Where a merge is judged, GitHub is asked as before.
- **A start of the daemon no longer uses up GitHub's hourly limit.** Whether the program that serves holds each merge was one call for each of them, twice over. The daemon's own copy of the repository now answers for all.
- **`co costs` shows what co itself costs,** for the last full hour of the version that serves: the daemon by part, with its processor time, the programs it started and the bytes read, and each command's middle and slowest time. A version's first full hour is set against that of the version before, and whoever changed a part that costs clearly more hears of it with both numbers.
- **A plan is read once per change of its file:** the daemon's duties, the page and the commands take the parsed plan from
  the store, and one row is found without building all of them again.
- **The questions on a request read all changed files in one call to GitHub,** not one call for each file: 23 files take
  under two seconds instead of 25.
- **The task store's commits go to GitHub together:** the next push waits until 30 seconds after the one before and takes
  along what was written meanwhile. git's upkeep of the store runs once in 20 pushes, and a write starts no publisher while
  one is at work.
- **`co task list` names commits that wait** only once the oldest waited a minute.
- **Which reviews still count at a new commit is worked out from the daemon's own copy of the repository,** not asked of GitHub. A review of a change of more than 300 files, or of a very long one, now counts at the next commit too, where GitHub's list was cut short. A command asks the daemon, and GitHub only where no daemon answers.
- A write of the store that fails at one file leaves nothing of itself in the others. A file it could not open kept it from taking them back.

## 0.8.0

**What you have to do**

- **The settings that a new company begins with know every kind of key** that the day's reader had in a list of its own. Copy `[threads]` and `[notes]` of `sample/build/approvals.toml` into yours, or its day's reader stops at fewer of them than before.
- **What `[lock]` closes is held before it is there,** so nothing is made there under the lock, and by its real path where a folder above it is a link.
  Look through the paths of your `[lock]`: a program that makes one of them under the lock is refused now.
- **Notes and hints look for plain words in a command.** Words count where they stand on a line, quoted or not. A file counts as written when Claude's own tool wrote it. In `triggers.toml` the kinds `command` and `hidden_exit` are gone: write a `call` pattern. The cost of a review comes from the verdict that was recorded.

**What you may add**

- **`co` tells that a copy of files differs from them:** a row of `checks.toml` with
  `same_copy = { folder = "settings-copy", run = ["bash", "sync.sh", "--dry-run"], same = "Nothing changed", mend = "…" }`
  runs your program in a folder of the home. Whoever `to` names hears what it prints, but for `same`; of a program that
  fails they hear only that, since it may have printed a key.
- **`co update try <program>` tries another program of `co`** as `co version` does, on a store of its own, and names the step
  that fails. Run the version that serves over a new build with it, and you know before its release whether it goes live.
- **`co version` rehearses the duties of each version:** `co update duties` serves a copy of the store by the new program
  for about 13 minutes, beside the version's request. A team lead hears where it floods, tells one thing three times,
  finds no rest, or leaves a duty out. The copy lies in a sandbox with no network, and goes a week after a failure.
- **The word of the owner's stop holds only the steps it is about.** A step goes on over `co`'s own notice of a stop where the
  stop that stands excepts each row of the step.
- **A second `co msg wait`** says that one runs already and ends with 0.
- **An unread message that a step prints to its errors,** as its output runs into a pipe, stays unread and comes again.
- **`co run` sends a run to another machine itself and reads its end,** for each repository that `repositories` in `[leaves]` of `lanes.toml` names. `machine` there names the folder with the machine's address, its host key and the key that hands in jobs. A repository's `away` script goes on for those that the list leaves out. `crates/co-fixtures/build/lanes.toml` shows both keys.
- **More runs go to another machine:** a check of a change that has code for macOS goes too, and its end names the files that
  nothing built there. A new file goes too, before `git add`, and
  `co run add` says which.
- **`co self-merge hand` lists the merge lines left to a person.** Each line that will not merge by itself stands
  either among the ready ones, gathered into one `co pr merge` command, or with the one thing it still misses first.
- **`co roles card` serves your own role card** at main's head and prints its path. A standing member's start can say
  `$co roles card` in `templates/card/read.md` in place of `$co roles sync --pin $pin --task $name`.
- **`co version next` finds the version that comes next:** an open request first, then a look that has not passed, else
  the newest version that is out. It waits for `--done "<what you did>"` where a trial failed, where the company went
  back from a version or closed its request, and where a `do` note asks something of the company. Right before a version
  merges, its checks, its checksum and its signed record are read again.
- **The table of all work counts what was said at each row:** `page.table` gives each row `comments`, those the owner wrote
  at it, and `unseen`, the answers to them that the owner has not read.
- **A task takes another title:** `co task title <task> "<title>"`, for its manager or team lead.

**Changed**

- **The git by which `co` looks into members' clones starts no program that a clone names,** be it a file monitor, a hook or a filter: when the daemon looks for work in them, when `co disk` looks for packages to clear and when a member's folder is removed. It reads such a clone in a sandbox that starts git alone, or not at all: a clone whose filter is `required` does not read, nor does any on Linux or for a `co` that itself runs in a sandbox. Its files stay, and its member keeps the row.
- **The git of a run's copy is laid anew for each run, but for its index,** so settings, attributes or a link that a command left there reach no later run.
- **A write of the store that fails leaves no file behind.** Its new file stayed beside the old one when it could not take
  its place.
- **A merge into the company's repository reaches the owner's list only once `co settings check` passes the tree it
  makes.** A fault that main lacks goes back to the line's author, once; main's own faults stand below the button.
- **A message of an old record that names its recipient, not their session,** is shown with the member who has that name
  now. Where nobody on the staff has it, the daemon's log says so once for the name, and what to do.
- **The owner cancels a row on the page and takes that back:** the press writes `dropped` into the plan, and its undo the state
  that stood there. Whoever took the row and the team lead of its task hear it. A row with an open request is refused with its
  link. `page.table` lists the cancelled rows of each task in `cancelled`.
- **The owner's presses that put a task or a subtask at a place write the order at once.** Before, each was a message to the
  manager, who ran `co order`. A press made from an older order is refused, as the command is.
- **A merge by itself that GitHub refuses starts once more** where a new look finds nothing missing, as when `main` moved in that moment. A second refusal is told to the managers and to the line's sender.
- **A run that a person stopped no longer counts as a red main branch,** and holds no merge: it says nothing of its commit. A job that its time limit cut off still does.
- **`co task show` and `co order` answer from the daemon,** which keeps every task read, so a page starts no git and asks GitHub nothing. Without a daemon the command reads the store itself. The page shows the plan as its file stands, as `co order` does, and a request as ended once the task's log says so.
- **A word that is no credential hides none that begins inside it,** as in `secret=the-password: <value>`: in a message, a note and the search before a push.
- **A changed row of a plan reaches its owner by its changed cells alone**, one line each (`A, points: 5`). A row that was
  closed before the change is not told.
- **The guard of closed paths judges a command inside a line,** as in `x=$(find .)`, in each folder the line goes to, and a function's commands too. The folder the session stands in counts no more once a line begins with a `cd` and moves by whole paths alone, so `cd A; x=$(find .); cd B` is no search of that folder.
- **The daemon takes less of the processor:** a duty that reads the tasks rests ten seconds after a pass, and one pass
  answers all that changed meanwhile. An offer, a call for a review or the end of a run comes up to ten seconds later
  while the tasks change often, and at once in a quiet time.
- **`co names tree` passes over `node_modules`,** as it does over `target`: a clone where a page's packages are installed
  is searched for its own files alone.
- **Under the lock nothing signs in to this machine by `ssh`:** the shell it would get stands outside the lock.
- **The day's reader stops at the credentials that `[threads]` and `[notes]` of `approvals.toml` list,** and has no list of its own. The day's file names the shape and its line.
- **A new kind of the owner's word is entered in one list.** What it names, whether it can be taken back and what it
  changes are read from there.
- **The buttons of the owner's list and the open presses go by what the daemon keeps of the open requests.** Each asked
  GitHub on a clock of its own before. A button is judged again when its request moved, and an open press asks GitHub only
  then. A press still reads GitHub itself before it starts.
- **The leads hear when the daemon reads GitHub on the owner's own login,** because the App gave no reading token for an
  account it is installed on: once a day at most for an account, with the reason.
- **`co recall` answers sooner.** It weighs the records while the model that searches the notes starts, and weighs each
  record with less work.
- **A merge into the company's own repository first asks the `co` that runs whether it takes the settings**, also where the
  request merges by itself. One that brings a key of a later version waits, says which version refuses it, and merges as
  a version that takes it starts.
- **A path of `[lock]` in `shell.toml` takes a `*` in any name.**
- **`harmless` of `[lock]`** names files and links that somebody looked at: `co settings lay --lock` and `co settings check` say nothing of them. Of the others each file with a second name is named, not the first alone.
- **`who` of `[lock]` alone says whom the lock holds, a manager too:** one named under `all-but` runs free.
- **`co queue` answers at once.** The daemon tells it from its last look at GitHub and asks GitHub nothing for it. Where that
  look is old, or the first one after a start still runs, a line says so, and `behind` in `--json`.
- **`co hook write` changes no line for zsh any more.** A command with `$REV:crates/a.rs`, `echo ====` or
  `git grep x -- 'crates/*/src'` runs as it was written. `on` and `members` in `shell.toml` say whose containers get the
  labels of `[container]`. `~/.local/state/co/lines-repaired.jsonl` holds the lines whose containers got one.
- **A new row says in plain words what it does:** where the table of a plan has the columns `what`, `why` and `gives`, `co plan`
  refuses a new open row with an empty `what`, and a table that loses the column.
- **Under the lock a command runs in the shell of its session again,** not in `sh`: what zsh alone reads broke. Hooks and tool servers keep `sh`.

## 0.7.0

**What you have to do**

- **A row waits for something that `co` sees come, never for a day.** `co plan` refuses a day in an `after` cell, and a hold
  that names no request, release, run or question. It tells the managers once of each row that is held so already: name what
  it waits for, or open it. `due 2026-12-24` in a row's text rings nobody any more: keep such a day with `co remind`.

**What you may add**

- **`[silent]` in `lanes.toml` ends a run that hangs:** with `after = "10m"` one whose output stands still that long ends
  with all it started, and its owner hears its last line. `but` lists programs that work long without a word, such as
  `["tamarin-prover"]`. A run that `[quiet]` slows goes on.
- **`page.table`:** the page reads all unfinished work as one table: each open task in its order with its open rows, and for
  each row its places, points, stage, next step, owner and requests. A plan's table may have the columns `what`, `why` and
  `gives`, which say in plain words what a row is.
- **A row that serves is asked about until it ends.** Once the running `co` holds each merge of a row, its member is asked for
  one look of 15 minutes, and again each hour while no other step of the row is open. `co finish --seen` ends it. A row marked
  `[no build]` is ended without a look.
- **`co staff let T-0001/Row --decision P-0001` lets one row go on under a stop** that lets others go on, without the whole
  list again. The manager alone runs it, on words the owner said after the stop: a decision's, a word from the page
  (`--word`) or the whole message (`--body-file`). The row's owner reads its name alone. The next stop ends it, and
  an older `co` keeps the row stopped.
- **`co task show` says how much of its time each row in work has used,** beside its stage: `40 min of 55 min used, 15 min
  left`. The time stops with the last merge. Without `times.toml` nothing of it is shown.

**Changed**

- **A stop said again with another list of rows is told only to the members whose rows it starts or stops.** The others
  read the list where they need it: at a take, at the start of a session and in `co next`. A first stop, a stop of
  every turn and the lift still reach everybody.
- **The owner comments at one row of a plan:** the page's word about a task takes a `row`. The managers get it as an ask that
  names the row, their answer stands under it in `page.talk`, which answers for one row too, and each row keeps how far the
  owner read it.
- **A comment at a row that nobody answers in ten minutes** is told to the managers once more, also to one at work in a long
  turn.
- **A free row reaches every idle member who can take it at the same moment**, the one with the fewest open points named
  first, and the first take gets it: until now one member heard of it, and the next ten minutes later. When nobody takes it
  in three minutes, the task's lead hears who heard of it and why each left it, as they said with
  `co take <task> <row> --not "<why>"`.
- **What keeps a merge line with `--by-itself` from merging is told to its sender alone,** once for each cause while that
  stands, also at a later head. What merges by hand waits for a line without the flag. The managers hear of neither that
  nor of a merge that went as started, but still of one that did not merge and of the switch going off.
- **`co decision list`, `co decision show` and `co gripes` answer sooner.** They read who the members of every task are
  only where a task's texts stay with its members.
- **`co memory propose` keeps a note only with the event that brings it:** a command's answer, a written or new file, or
  a call. A live note without one is shown to nobody until `co note moment` gives it one, and lists such notes. A
  reader who finds the event poor sends the note back.
- **`git grep` with a quoted `'crates/*/src'` after `--` also searches `'crates/*/src/*'`,** since git finds no file by
  the first. The member is told of it.
- **`co run add` answers in seconds in a clone made with `--filter`.** It took two minutes there and said that git ran past
  its time, since git fetched the head of each branch and pull request that the clone lacks.
- **A run that somebody takes out is told as taken out.** Now and then it read "failed, ended by a signal", and its place
  went to the next run while a server it had started went on.
- **`co msg list` reads the log from its end and stops once it has enough,** in place of the whole log, twice, at each call.
  With `--since` it also stops at the first message more than an hour older. It says that there are older ones, and no more
  how many.
- **A subtask's stage follows its steps, its open requests and the owner's stop.** Once all that merged serves and a step before the last is open, it reads `working` and names that step. One that waits for something else reads what its open request needs. One that the owner's stop holds reads `stopped` even where it also waits, and says both.
- **The check `daemon_cost` judges the daemon ten minutes after its start,** not after an hour: one that started again within
  each hour was never judged. The work of a start alone breaks no bar.
- **An approve that names no `back` is taken where `co` has no files to offer:** any change brings the request back to its
  reviewer, as before 0.6.0. 0.6.0 refused it, and so the trial of 0.5.0 refused 0.6.0: go from 0.5.0 to the version after 0.6.0.
- **Run ends that come within a minute are one message,** while the member has other runs open. With none open, an end is
  told at once.
- **"CI passed" goes to an author who has something to do:** a draft to make ready, or the merge line to send. While a
  review is still to come, or once the merge line was sent, the author hears nothing of it.
- **Passed runs of one clone come in one message.** A run that passed while others of the same member in the same
  clone are not over is told with the last of them, or at once with the first that did not pass.
- **`co verdict` asks a reviewer what its earlier reviews missed:** another reviewer of its role found something real at a
  commit it had approved, or it took its own yes back at the same commit. `co` prints at most three after a verdict is
  recorded. The next verdict answers each with `--met`: by a note the member wrote, a fault for the list of `co gripes`, or
  why it was a single case. Nothing of a task whose words stay with its members is asked.
- **The daemon raises its own limit of open files to 4,096 at its start:** the 256 that macOS gives it ran out in the first
  minutes after a restart, and calls of `git` and `gh` failed.
- **`co run list` opens the files of the runs that wait or go on alone,** and so does each run that looks for its turn: `settled`, in the queue's folder, holds the number below which every run is over. Until now each look opened the files of every run of the last seven days.

## 0.6.0

**What you have to do**

- **An ask is parked until something that `co` sees come, never for a time:** `co msg park --until` takes a message, a pull
  request, a row, a question, a release or a run, and refuses a moment or a day. An ask that was parked for a time stands
  in its member's queue again: answer it, hand it on or name what it waits for.

**What you may add**

- **A build server of your own,** in `server/`: a rented Ubuntu machine that runs each job of a public repository in a
  throwaway virtual machine without network, with its limits, its images kept fresh, and a door that only hands jobs
  in. Its README says how to set it up and add a repository.
- **`wait = "5m"` in `[gate.merge.self]` of `approvals.toml`:** a complete line merges by itself no sooner than that after it
  was sent and after the last verdict on its request, so that a member can still hold it with `co pr hold`. Without it such
  a line merges at once.
- **`asks_steps = true` in `routing.toml`** refuses a new row of a plan without the steps in which it is built, and offers a
  row without them to nobody: a free one's lead is asked for them once. Write those of the open rows first, with
  `co plan steps <task>/<row> --body-file -`.
- **A pin may name a state of `main` between two numbers:** `co version main-1a2b3c4d` brings it live as it does a numbered
  version, with its checksum and its signed record. The releases of `xgreenx/co` list the states; each stands for a day.
- **A row and a parked ask can wait for a run of the queue:** `run 128` in the `after` cell, or `co msg park M-… --until "run
  128"`. Its end offers the row and brings the ask back. An older `co` reads it as the name of a row that no plan has.
- **A member whose row used up its time is asked what held it up,** and at half of it too while no request is open. The text
  says how long reviews and queues took, and names `co gripe` for the rest. The owner's holds do not count as time used.
  Without `times.toml` nobody is asked.
- **A row closes once it is seen working; whether it still works after days is a later look.** `co remind add 2026-01-31 "<what
  to see, and the number to compare>" --row T-0001/Menu` holds no row open. From its day on `co` asks the member who wrote it
  each day, or one of their role once they are gone. `co remind done <id>` ends it with `--seen "<what it showed>"`, or with
  `--fails "<finding>"`, which the lead of the task hears. `co task show` lists both.
- **`co page door` says who gets in at the owner's page.** It asks the page's socket as the owner, a stranger and the
  open internet would, the socket for the internet where the page has an address there, and with `--address` the address too, through the proxy. Each line begins with `ok` or `WRONG`,
  and it exits 0 where only the owner got in and no data came out.

**Changed**

- **A merge line with `--by-itself` may be sent as soon as its request is ready.** While a review is missing or asks for
  changes, or after a push, it waits and nobody is told. `wait` in `[gate.merge.self]` gives its author time to read the
  last review.
- **A pruned folder's name counts as named wherever folders go on to a program,** also where a `find` starts that program
  itself. A `find` that shows files alone and starts none keeps its pattern.
- **`co` works out whom a push concerns,** by the files that each approve names: whoever named a changed file; everybody for a new file and for those in `all_read`; and one reviewer for a file that nobody named, whoever last asked for a change, else a team lead. Each push is written to `watch-told/recalls.jsonl` in the daemon's state. Every reviewer is still called; `enforce_reviews = false` in `build/second-look.toml` calls those alone, and the approves of the others count at the merge.
- **A row ends while a request that somebody outside the company opened is still open,** where its owner linked that request
  for no row, only to review it.
- **An approve stands after a merge of the base with a conflict in it,** where the author changed no line of the pull request to solve it: each line it adds or takes out is the one its reviewer read, at its old place or where the base's own change moved it. Until now each reviewer was asked again.
- **An approve names the files that bring the pull request back to its reviewer,** as `back` in the findings file: paths, folders (`src/**`) or patterns, `"**"` for every file. `co pr diff` offers the files of the reviewer's own findings and the paths that ask for the role; an approve without a list is refused where `co` calls the reviewers. The list stands in the thread and in `co pr state`. Each reviewer is still called after each push.
- **An ask has the time of one point in `times.toml`,** from its first read or from the end of its park. At the end of it
  its member is asked once what holds it up. Larger work gets a row of a plan. Without `times.toml` nobody is asked.
- **`co pr state` answers at once for an open request** from what the daemon keeps of it, with the time at which GitHub
  told it, at most five minutes ago. It asks GitHub itself for a draft, for one that ended, and where the daemon does not
  keep all of it. A merge still reads GitHub.

## 0.5.0

**What you have to do**

- **A merge by a decision that does not name the request waits for two names:** `co pr merge --decision P-…` merges it once
  an architect and a security auditor beside its author each approve that very commit with `--checks covers:P-…`. Otherwise it says who
  names what. A company without one of the two roles needs the other alone. Have both name the decision before such a
  merge; the owner's yes to one named request merges as before.
- **The program stands at `bin/co-current`, and `bin/co` runs it.** A company whose program stands at `bin/co` moves it there with its neighbours: `mv bin/co bin/co-current`, `mv bin/co.toml bin/co-current.toml`, and `mv bin/co.acts bin/co-current.acts` where it stands. Then `bin/co-current settings lay`.

**What you may add**

- **`co daemon --tasks <copy> --rehearse`** runs the daemon's duties over a copy of a store, so a new version shows
  what it would tell before it serves. It reads no GitHub, fetches nothing, starts no model and merges nothing. It needs
  a `HOME` that the company does not live in, and a copy whose links stay inside it.
- **`[lock]` in `shell.toml` keeps members' commands out of folders you name,** by the lock of macOS, however a command spells the path. `places` are the folders, `who = { only = [..] }` or `{ all-but = [..] }` the members, `kept` what a locked command never writes, `outside` the programs it does not start, `free_programs` those that start without the lock, and `steered` the applications, by their bundle identifiers, that it may steer with Apple Events. An older `co` refuses the table: take it out before a way back.
- **`co settings lay --lock` writes the lock's files** into `~/.local/state/co/lock`, closes a place behind a symbolic link by both paths, and leaves out one that is not there. It names each of these, and says so where the lock holds nobody. Where something can still be read, by a file's second name or by a link that leads out of a place, it ends with 1 and `co settings check` counts it as wrong. `co settings check` tells what differs. `co lock off` ends it from the next command on, and `co lock on` puts it back.
- **The look at a new version names a known fault that got worse,** and goes on: one with a new cause at least three
  times, or one more than three times as often as in the busiest stretch as long before the install.
- **`co task show` and `co order` say how far each subtask is.** The stage is worked out from the plan, the requests, their approves and checks, and from what the running program holds: stopped, waiting, not started, working, in review, ready to merge, merged and waiting for a version, merged where nothing tells whether it serves, live. Beside it stands what comes next, the last change and the links; `co task show` counts a task's subtasks by stage. Nobody types a stage.
- **`co settings lay` writes the files that run before `co` does, or without it:** `bin/co`, the git shim `bin/shims/git`, git's hooks and their settings in `build/git-hooks`, and the sandbox of the application in Slack in `build/slack/sandbox`, each with the places of `company.toml`. It writes over none that is a program. `--hooks` lays the hooks git runs in the checkout's repository instead, and leaves somebody's own; `co update` does that at each update.
- **`co settings check` lists each of those files that is missing, is another text or can't be run,** and each hook git runs there that is missing or somebody's own.
- **`company.toml` names the address of your commits:** `email` under `[owner]`, which git's settings in the clones of `public` give each commit, such as GitHub's `<id>+<login>@users.noreply.github.com`. Without it `co` runs as before, and lays every file but `build/git-hooks/program/config`, which `co settings check` names as not laid.
- **`[day]` in `reader.toml` has a session without a tool read once a day what the owner, the manager and the team leads said,** as the day ends at 05:00 UTC. It lists where time is lost and what a program could do by itself, in a file for each day. A key's shape in the text stops the day before the session starts; a turn beside a word for a secret stays out, and so does what `page.toml` never shows.
- **A reviewer's conversation can end after a number of reviews:** a file `fresh.toml` with `for = ["ada-1"]`, `after = 7` and
  `latest = 10` begins an empty one for those of `fresh_start` it names, once they judged seven requests of others. A row
  they still write keeps the memory. A call they have read and another round of a request they judged do too, up to the
  latest number. Without the file nothing changes.
- **The text that opens an empty conversation names the member's unanswered asks and the pull requests it holds.**
- **`co gripe "The queue for tests is long" --lost 40m`** names what cost a member time or was bad. Where others are near it, `co` shows them and records nothing until the member says `--same G-0001` or `--new`. `co gripes` lists the open ones, the dearest first, with who named each, how often and the time lost. The manager ends one with `co gripes end G-0001` and `--subtask T-0001/Menu`, which holds once that is done, `--decision P-0001`, or `--no "<reason>"`, which each member who named it is told.
- **The manager hears once a day of the five gripes that cost most and that nobody answered,** with its next wake. One that stays open for a week stands in `co needs`, for the owner.
- **A hook in `.claude/settings.json` may start `bin/co-current` at once,** where your `bin/co` is a script before it: `CO_CHECKOUT="$HOME/your-company" "$HOME/your-company/bin/co-current" hook write || true`. `co settings check` takes this line and the one that `co hook settings` prints. Each hook then starts one program fewer.
- **`both_halves = true`** on a set in `questions.toml` asks its questions of every change it fits, also of the half that `by_lot` asks one question in place of the sets.
- **`[copies.room]` in `lanes.toml` keeps the disk from filling up:** with fewer than `least_gb` free no run over a copy starts. `main`, `beside` and `short` say when the build output at that place goes: from `most_gb` of it on, or with fewer than `clear_under_gb` free, before a run and after it.
- **`[quiet]` in `lanes.toml` says how a run goes while the file `quiet` of `page.toml` stands:** `before` holds the words that start it in the background, such as `["taskpolicy", "-b"]`, and `env` its variables. One run goes at a time then, with one job and one test thread, and `co run list` calls it quiet.
- **`copy = true` under a `[repo]` of `lanes.toml`** has `co run` keep a copy of the repository's files and a build output for each place of a lane, in place of a script of yours. A run there takes the files as they were when it was added, and cargo builds again only what changed. `[copies]` says how it builds: `jobs`, variables in `env`, and settings of cargo under `[copies.cargo]`. Where the repository is public, a whole run over files that name your company is refused before it waits, as the push would.
- **`co take` prints the row's steps,** or asks for them where it has none. `co plan steps T-0001/Menu --open 2` takes back a mark, and `co plan … --steps-file` names each done step that a new list drops.
- **A row's points can give it a time:** a file `times.toml` with a line such as `5 = "1h30m"` under `[points]`. `co take` then
  tells whoever takes a row how long they have; rows taken together add up. Without the file nothing changes.
- **The weekly run's text counts the rows that ended,** by their points: the time given and used, and how much of it went to
  work, to reviews and to queues.
- **`co run add` itself says which run may go to another machine.** With `[leaves]` in `lanes.toml`, a run goes there only with the files of a commit that GitHub shows to a stranger, or with changes on one that the search before a push passes, and only for a command that `programs` names. It stays for a branch that `unseen` names, for code that macOS alone compiles, and for other packages than those of `main`. `crates/co-fixtures/build/lanes.toml` shows each key.

**Changed**

- **`co memory propose` works after a `/clear`:** a session keeps the flags it started with, so until now `co` found no
  conversation for a cleared one and refused each note. Now it takes the one that Claude Code's record of the session and
  the staff log both name.
- **A request whose base branch was deleted holds up no other:** the daemon still tries the merges of every other request
  of that repository at once. Until now one such branch failed the look at all of them, with a warning in the log.
- **The warnings of a duty that fails name it in their words,** `the turn of checks failed`, no more in a field, so
  the look at a new version stops at a duty that failed first with that version, also where another failed before.
- **The team leads hear of a member that cannot be woken:** when the Claude that `co msg ring` starts for its messages
  fails, a notice names the member, once for one reason while wakes go on failing for it. Until now only the ringer's log held it.
- **The pattern of a `find` that stops at a folder and shows files alone names no closed path:** `cd work; find . -name
  target -prune -o -type f -print` runs also where `work/target` is closed. A `find` that hands folders on keeps its
  pattern.
- **A member hears that its run may hang** once it has had the short lane for five minutes, or a quiet one for twenty, and how many wait behind it.
- **`co pr diff` tells a reviewer what the change is for:** before the change stand the size, as what the reviewer reads it
  and for which files, the task with its aim, the row, the files outside that row, and the owner's decisions that hold for
  them. The request's title and description stay out, and its author reads the change alone, as before.
- **`co verdict` shows what other reviewers still ask to change,** once the verdict is recorded and not before, and asks
  whether it stands.
- **A `request:` or `merged:` step of a row counts no request that was over before the row's first list of steps.** A step may name its request by the link, and then waits for that one alone. For one from before the list, `co plan steps T-0001/Menu --done 2` marks the step by hand, and `co plan steps` says how many there are; `--open` says why a mark of `co`'s stays.
- **A trial of `co version` that fails says why:** the last 20 lines of the command on either output, and of the trial's
  own daemon and ringer. Until now a script that told its reason on its standard output left none.
- **The trial's checkout has GitHub's newest `main` as its `origin/main`,** also where the main checkout is behind.
- **The look of `co version` waits for the services that start anew:** a command of it that fails is tried again for a
  minute. Then the look stops and names the command with its last lines.
- **The trial runs with the git that `co version` finds on its `PATH`,** no longer with the system's own, which on
  macOS 15 is too old for `co`.
- **`co version` and `co page live` open their request as a draft.** `--row T-0001/Menu` links it to that row, with its
  caller as the author, and prints the questions they answer first; without it, the call says how to link it. Until now
  a member's call was refused at this step, for a member's request starts as a draft.
- **The look of `co version` knows a warning by its words:** the fields after them, such as `route=msg.post`, no longer
  make it a new fault. An error and a panic still count by their whole line.
- **`co next` answers at once:** the daemon keeps what GitHub last told of the open requests and reads it anew in the background, after each event of GitHub and each change of the tasks. The command waits for no network. Where the last whole read is six minutes old or more, a line says how old.
- **An `away` script is no longer called with `--ask`.** Without `[leaves]` in `lanes.toml` it says no at the run's turn, with exit code 75 or 77 as before.
- **`co pr state` waits less for GitHub:** it asks for a pull request's files beside its head and its checks, and whether a
  merge took the base in beside the lines of that merge. The checks of a merge read the files after the head, as before.
- **`co push-stop` is gone:** a git shim of your own that still asks it takes the one `co settings lay` writes at `bin/shims/git`, whose `co git` asks the stop itself.
- **The git shim that `co settings lay` writes at `bin/shims/git` finds the real git however `PATH` spells its own folder:** with a slash at the end it called itself without end. Lay it anew with `co settings lay`.
- **The git shim answers more reads without `co`:** also those behind `-C <folder>` and `--no-replace-objects`. On macOS it and `co git` start the git of the developer tools and not the system's stub, which takes twice as long. `co settings lay` lays it.
- **`co finish` asks a row's owner about what went wrong on the way,** at most five things by `co`'s own records, the dearest
  first: a reviewer's changes that took half an hour or came with three findings, a yes taken back, one whole command that
  ended red five times, and red runs of half an hour together. Each is answered with `--met`: by a note the member wrote, by
  a fault for the list of `co gripes`, or by why it was a single case. A row with none of these ends as before.
- **`co finish` counts what the row's runs waited for their turn** on one gripe that `co` itself keeps, and prints after each
  end how to name what was bad or slow.

## 0.4.0

**What you have to do**

- **`co git` runs the real git for a shim before it.** It refuses a push that skips its search or that the owner's stop holds, and in the company's checkout what would change its settings or push to another address.
- **`co` itself searches what your members send to repositories that strangers read.** It takes the place of your `build/names.sh`, which `co` starts no more. Write the words that name you into `build/company.words`, one a line, each a regular expression: without that file, or with a blank line in it, `co` sends no `gh` call to a public repository, and `co settings check` says so. `build/names.toml` may list files of others and what to write in place of a word. In git's `pre-push` hook of your public clones, `co names push "$1"` searches what a push sends; `co names text` reads a text and `co names tree <folder>` a folder.

**What you may add**

- **`co` marks a step by itself** where it begins with `request:`, `merged:` or `live:`: the first `merged:` with the row's first merged request, the second with the next, `live:` with `co finish --seen`. A member's own step before such a marked one counts as done too.
- **`from T-0001/Page`** in place of a list of steps gives a row the steps and marks it had under another name or in another task: in `co plan steps`, in `--steps-file` and in a feature file. The requests linked to it there still count.
- **`co plan steps T-0001/Menu --body-file -`** writes in which steps a row of a plan is built, a line each: 3 to 7, or 1 for a row of 0 or 1 point. The row's owner, the team lead and the manager write them. `--done 2` marks one as done, and without either the command prints them: `T-0001/Menu: 1 of 3 steps done`. A new list keeps the marks of the steps whose text stays.
- **`--steps-file`** gives a new row its steps in the write that opens it: `co plan row … --below …` takes a line for each, `co plan` each row's name with its steps below it, and a row in `--features` takes `steps = ["…"]`. A write that takes an open row's name out of the plan prints the steps it leaves behind.

**Changed**

- **A duty that the daemon stops leaves no warning** that its news is heard no more, so a look at a new version does not stop there.
- **`co version` tries a released program itself before it opens the request:** on a store of its own a manager and two
  members send, wait, read and answer, the gate holds a take and the end of a turn, a request gets its verdict, and the
  ringer ticks. No Claude starts and GitHub is not asked. The first step that fails is named, and its folder stays in
  `~/.cache/co-trial`. The trials of `version.toml` run after it.
- **On a full disk the oldest programs that the queue built go first,** one run's after another until there is room again. Those of the last two hours stay, so whoever built one can start it.

## 0.3.3

**What you may add**

- **`co pr merge` can approve and merge in one step where GitHub requires no check:** `[act.passed_checks]` in `acts/acts.toml` names, by repository, the checks from GitHub Actions that must have passed at that commit, such as `"acme/site" = ["Rust"]`. A required check that was skipped counts there too. In every repository that `approves_as_owner` names, a check that failed or still runs now stops the approval, also one the merger has read.
- **Three more checks of `co`'s own for `checks.toml`:** `role_pin` tells that the commit your roles are written from trails its branch, `[check.mcp_server]` that a session which starts now does not get an MCP server of this machine, and `[check.deployed_image]` that a deployment does not run its newest image, or that the image falls behind its base.

**Changed**

- **`co run add` says what a waiting run needs of its folder:** one that a repository's script starts takes the files as
  they are now, and any other starts in the folder itself, so an edit there before its turn keeps it from starting. The
  folder of each stays until its run ends.
- **The daemon takes less memory for each message and each transcript entry:** what the usage count knows of a message,
  the place of its line in the log, and the ids of a transcript's entries stand in lists by their ids, without spare
  room.
- `co hook write` now also puts right two more forms zsh misreads where the meaning is certain: an unquoted word or assignment value starting with `=` that cannot be a command name (`echo ====`, `[ "$a" == "$b" ]`, `SEP=====`) is escaped (`\====`, `\==`), and a `for x in $LIST` loop over a literal multi-word scalar assigned in the same line runs with `${=LIST}`. Ambiguous forms such as command-like `=git`, `==`/`=~` inside `[[ … ]]`, process substitution `=(…)`, arrays and command output stay untouched.

## 0.3.2

**What you may add**

- **`co version <number>` brings a version live.** It fetches the program with its signed record, tries it in a checkout of its own with the commands of `version.toml`, and opens the request that names it. Run again once the approvals are in, it merges the request, updates, looks at what serves and names the new faults of the daemon's log; `--seen "<why>"` goes on once you looked at them. It stops at the first step that fails and says which.
- **`co version back`** goes back to the version before in the same way.
- **`co settings check [<folder>]` lists all that is wrong in a company's settings and texts.** It holds the hooks of `.claude/settings.json` and the list of public clones against what `co` prints, reads each table, brief and short text, and asks the page that the settings name. `build/expected.toml` says what your own settings must answer: which command a hint comes on, which path stays closed, which text counts as a secret, whose approve a change needs, who merges it. The sample's explains its eight kinds of line. It needs one line of each kind, so without that file the command says that it is missing.
- **`co` removes what tests of closed tasks left in Docker:** a row of `checks.toml` with
  `docker_tests = { closed_for = "24h", removes = true }` in place of `run`. A stopped container whose label names such a
  task goes, by its id, and is told. One that runs, one with the label `keep`, one whose label came with its image, one of
  an open or unknown task, and every volume stay. `removes = false` only says what would go. The labels are those of
  `[container]` in `shell.toml`.
- **`co` looks at what its own daemon costs:** a row of `checks.toml` with
  `daemon_cost = { mb = 250, percent = 3 }` in place of `run`. It tells once that the daemon holds over `mb` MB of
  1,048,576 bytes or uses over `percent` of one processor core, and once more when it is under that bar again. Neither
  figure has a default.

**Changed**

- **A program of `co` that the queue built starts by its path** where it reads the settings: the queue leaves a note of the place it was built in beside it.
- **`env` under `[claude]` in `company.toml` takes a proxy's variables alone:** `HTTPS_PROXY`, `HTTP_PROXY`, `NO_PROXY`, `NODE_EXTRA_CA_CERTS`, and `CLAUDE_CODE_OAUTH_TOKEN` with the word `placeholder`, which such a proxy replaces. Any other name, an address with a sign-in and a value that looks like a credential are refused by the variable's name.
- The hook that keeps closed folders closed reads the words of a loop as folders: in `for d in a b; do grep -r key $d; done` it looks at `a` and at `b`. A word may be quoted, and may hold the name of a variable that the line sets.
- **The daemon keeps what its checks told in `watch-told/company-checks.json`:** `checks.json` stays as 0.3.0 left it, so
  that version still reads it on a way back. After the update each row of `checks.toml` runs once, whenever it last ran.

## 0.3.1

**What you may add**

- **`co` looks at what Docker keeps on its disk:** a row of `checks.toml` with
  `docker_disk = { gb = 59.8, percent = 80 }` in place of `run`. It tells once that the bar is passed, and again only
  after it was under it. `gb` is what the disk can take, in GB of 10^9 bytes, as Docker counts. Neither figure has a
  default.
- **A member whose own command ran long in the background is asked what took so long.** `[long_run]` in `triggers.toml` names the length and the question; without it nobody is asked. A command that waits, serves or was stopped is not asked about.
- **A verdict, a merge, a link, a take, a plan's row or a record goes on over an unread message about another request or
  row:** it prints the message first. A message that names the step's own request or row, or none at all, stops it as
  before, and so do the owner's word and hold. A merge also stops for each unread message of a manager, a team lead or a
  security auditor.
- **`co` can start Claude Code with variables of yours, such as a proxy's.** `env` under `[claude]` in `company.toml` names them; `co claude …` starts Claude Code the same way by hand. A session that an API key pays for goes without them.
- **`co plan row T-0001/Menu --set points=3 --set "after=Fee"`** writes some cells of one row of a plan, by the names of their columns, and leaves the rest of the file as it stands: no copy to edit, and no write of another member in the way. `--add "<text>"` puts more text behind the row's own, and `--below <row> --add "<text>"` writes a new row. The checks of the whole file hold, `--split-file` included.

**Changed**

- **A passed run no longer wakes its owner while another run of theirs is open:** its message comes with the next one. A
  failed run and the last one wake as before.
- **The next piece leaves out a row whose owner waits for an answer.** A member that took a row and asked somebody since is not told to start that row until the answer is there: it hears of its next one. A question it asked counts too, as it did already for the rows that `co` calls quiet.
- **A setting can stand in its file before the version of co that knows it serves.** A table `[newer]` names the key by its path and gives the time of the commit that brings it, as `git show -s --format=%cI <commit>` prints it: `"hint.once" = 2026-01-31T12:00:00Z`. An older version leaves the key out and reads the rest; from that version on, a key it does not know is refused as before.
- `co settings` names each key it passes over and each line that has done its work, and the daemon tells the manager and a team lead once of each key that the serving version passes over. Files that guard something hold no such table, but for a `true` or `false` at the top of `routing.toml` and `shell.toml`.
- The hourly walk for the closed places opens only the folders that changed since the last one, and takes a fraction of the time.

## 0.3.0

**What you have to do**

- **Write your sessions' settings anew if you have an App:** `bin/co hook settings`, for `env` in `.claude/settings.json`, and `bin/co hook clones > build/git-hooks/public.config`. A clone of `co`'s own repository takes its git settings from `build/git-hooks/program/config` through that file, and `co shims` says at a session's start when it isn't right. A push to one of `public` gets the App's login only in a clone whose `core.hooksPath` is `build/git-hooks/program`, with a `pre-push` there.

- **Name your page if you use the owner's page:** the program holds none any more. Write `build/web.toml` with the `repository` of your page and `commit`, the full id of a commit on its `main`, and `co update` lays it beside the program. Without the file `co page` gives answers and no page.

- **Change scripts that call `co run hold`:** `--until <moment>` is gone. `--front <reason>` names a reason of `lanes.toml` that goes alone, and `--for 20m` counts from the hold's turn on, so one that waited loses nothing.
- **Push a draft before a whole test run.** Where `lanes.toml` names a repository's `ci`, `co run add` takes a command that `covers` lists only once GitHub answered or failed it. A test you name, a run in front and one for another machine start as before.
- **Take `ask_waits` out of `routing.toml`.** `co` refuses the file while it stands there: `asks_split` asks its question too, beside its own and at the save. Put that key in once the new `co` is installed, since an older one refuses it.
- **`co` can call the reviewers of a pull request by itself.** Set `reviewers_called = "<time>"` in `build/routing.toml`: each
  pull request linked from then on has every open seat of its route called once it is no draft, and again at a
  push past a verdict. Its author's own new ask of such a seat is refused; a question about a call goes with `--re`.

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
- `co page live` brings the page's newest commit whose checks passed live: it opens the pull request that names it in `web.toml`, and run again once the approvals are in, it merges, pulls and asks the page's server for it. A pull that brings another version of `co`, its acts or settings that a service reads only at its start is refused.
- **A second machine for your tests:** `away = "<script>"` under a repository in `lanes.toml`. A run then goes to that script first, in a lane of its own that takes no turn here; the script has the other machine run the command. Exit code 75 says that the machine did not take it, or that its files may not go there, and the run waits for its turn here, with its number. `away = 4` at the top of the file lets four go at once. A measurement and a run with `--mac` stay here.
- `cargo build --profile work`: an optimised build for working on `co`, which after a changed line compiles again only what it reaches.
- **`co leave <task>/<row> "<question>"` lets a row go** that its member cannot finish: with `--why`, what is done and left, what was tried, what is known and what each answer changes, and the clone of the pushed work (`--clone`) or `--no-clone`. The row is free again and waits for the answer. `co take` shows the next member all of it with the answer's words, and the row is offered first to who let it go. A row's `Q-0012 yes` waits for that answer: another one, a question taken back, or an answer without words keeps it waiting, and its lead hears which.

- **Measurements in parts:** `part = "20m"` under a reason in `lanes.toml` that goes alone. A run past it is ended with all it started, and a hold ends there. Whoever needs longer adds the next part while the one before it runs: the runs that wait go between the two. The owner of a hold hears when it begins.
- `[mac] reasons = ["macos"]` in `lanes.toml`: the reasons `co run add --mac` takes. Without the list it takes any text.
- **A build in the queue ends with the path of each program it made.** `co run add -- cargo build …` runs on this machine, keeps the programs beside the run's output and names them there and in the message of its end. They stay until the same clone builds them again, for a day at the most. Whoever needs no program queues `cargo check`, which another machine may take.
- **A member can begin an empty conversation once a row of its own has ended,** in place of carrying the memory of finished work into the next row. Name members in `fresh_start` of `routing.toml`, or `"all"`; without the line nothing changes. The turn's end then asks for a note, `next.md` in the member's work folder, with its duties, limits, promises and open work, and `co msg prompt --clears <conversation>` answers a mod that can clear the conversation with the text that opens the next one. `co staff card --hook` writes down which conversation began, and a wake never resumes one that was left. A member whose mod never asks that way goes on as before.
- `refuse_crashed = true` in `build/shell.toml` refuses a command whose check by `co hook write` crashes, and says that the check is at fault, not the command.
- **A member that runs another vendor's program may have a line of its own:** `note` in its table of `harness.toml` is the last line of its card. A new note starts one new conversation for it.
- **The owner's page may tell of its own faults:** a signed-in browser sends an error, a failed promise, a lost drawing of the space or a slow answer to a press to `/stumble`, as names, places and numbers alone. Each is a line in the log of `co page`. `stumbles` in `page.toml`, if set, names the member or the role that is told once of each new place.
- **A page may hide its microphone where nobody writes down what it hears:** without a `[speech]` in `page.toml`, `co page` sends `Speech: none` with each answer of a route.
- **`co plan` can ask whether another split of the work would deliver sooner.** `asks_split = true` in `routing.toml`: a write that opens a row, or changes a row's owner, files, `after` or points, is refused until `--split-file <file>` says it in three lines: `first = "…"`, the shared part, `beside = "…"`, what then runs side by side, and `tests = "…"`, who tests meanwhile. The refusal shows what `co` counts in the plan. `co task show` prints the last answer. `co decision add --features` records the owner's words without it; the plan's next write answers.
- **A task that nothing moves is asked about:** after five days its lead reads one ask, whether it is still needed. `co task needed T-0001 --because "<why>"` spares it for two weeks. With `--unsure`, or without an answer in a day, the owner is asked, for three tasks at a time at most; a no goes to the managers, who close it. The hours of a stop don't count, and a task that stands, is paused, was moved to later, waits for a day or for the owner is left alone. `co task quiet` prints how each open task stands.
- **A red main branch can stop the next merge onto it.** Where a `[[main]]` row of `runs.toml` says `stops_merges = true`, `co pr merge` refuses while the newest run there that passed or failed is red; one that was cancelled or still goes on doesn't count. `--mends "<what is red>"` lets the mend itself through and stands in its thread. The owner's own press isn't stopped. Update each `co` before you set the key: an older one doesn't read the file with it.
- **Each review of a plan's row can ask a reviewer other questions than the reviews before it.** `co verdict <task> <link>` without a decision counts over the pull requests of the row, or over one that is of no row, what the reviewers in a role were asked, and picks what nobody was asked yet, first what fits the lines changed since the role last looked. Once all were asked, the one asked longest ago comes first. A question that led to a finding comes back at the next head and names it. A head left without a verdict uses up no question. In `build/questions.toml`, `asked_at_once.first` says how many of a role's first questions open its first review of a row, and `closing` holds the one that ends every review; an older `co` refuses both keys, so add them once every machine runs this one.
- **Each reviewer can be asked questions of its role before its verdict.** In `build/questions.toml` a `[[set]]` with a `role`, such as `role = "security-auditor"`, is put to the reviewers in that role. `co verdict <task> <link>` without a decision prints those that fit the change, at most `asked_at_once.review`, and records no verdict; the findings file answers them under `own`, with the number of the finding an answer led to. A verdict without the answers stands, and names the open ones. The answers are kept in the task's `answers.jsonl`. Without such a set nothing changes.
- **A row of a task's plan stands on an orbit of its own.** `co task move T-0001/Menu later` places it, and so does the owner's word from the page. Free rows are offered and listed by the orbit of their task, then by their own, then as the plan has them; an offer says where its row was placed. The plan keeps its text. Whoever has begun a moved row keeps it, and hears of the move with the team lead.
- **`co plan` tells of a row that names a repository its task does not have,** with the open task that has it, where one alone does. It is told once and stops nothing.
- **`co run add` says before it queues a run what holds it off the other machine:** an `away` script of `lanes.toml` is called with `--ask` before the words of the run, and with the run as JSON on its standard input. It ends with 77 and a line for a run that whoever adds it has to mend, which is not queued, with 75 and a line for one that runs on this machine, and with 0 for one that goes. A script that doesn't know `--ask` and ends with another code changes nothing.
- **A stop of all work lets a whole task go on:** `co staff hold --except T-0001`, beside `--except T-0001/Row`. Rows
  written into that task later go on too, without another word of the owner's.
- **A changed list prompts only the members whose rows it starts or stops.** The others hear it with their next work.
- **The points in work are an aim:** `co take` refuses no row for its points any more. It asks, all at once and with the
  command that answers, why a member takes several rows past the `allowance` of `routing.toml` (`--because "<why>"`),
  why it stays under it while other free rows of the task fit (`--alone "<why>"`, which gives the named rows alone, or one more with `--with <row>`), and
  with `asks_split = true` why nobody else can do a part of a row of more than three points (`--whole "<why>"`). The answers are kept with the take.
- **`co take <task> <row> --with <row>`** takes several rows at once. One that is gone meanwhile is left out, and an offer
  of several rows names them all in its command.
- **A task's `spec.md` lists its features:** `co plan <task> spec.md` writes them, a line each. A row names those it
  serves in its column `feature`, and the page says of each feature whether it is done, being built or missing.
- **`--same <names>`** keeps what was built of a feature whose sentence is only worded anew.
- **`co decision add --task`** prints a line for the row that the task's plan lacks.
- **Containers a member starts can get their task's label by themselves:** name the two labels in `shell.toml`, `[container]` with `test_of` and `keep`. `docker run` and `docker create` in a Bash command then get `--label <test_of>=<task>`, the task of the open row the member took last, and the member reads so. One that names either label, and one of a member without an open row, starts as typed.
- **`co update fetch <version> <commit> <file>`** fetches the program GitHub built of a version that your pin does not name yet, checks its signed record, and prints the lines for `build/co/Cargo.toml`, so that you can try it first.
- **`co update name <checkout>`** prints the name in `bin` of the co that a checkout pins.
- `approves_as_owner` under `[act]` in `acts/acts.toml`: repositories where a manager's `co pr merge` gives the approval that GitHub still asks for from the owner's account, and merges in the same run. It does so only where that approval is all that is missing, every reviewer approved this very commit, the merge table or a decision that links the request allows the merge, and GitHub's own record shows that the company's accounts alone pushed the branch and that the required checks passed. When the merge then doesn't go through, the approval is dismissed; one that a dead run left is dismissed by the next `co pr merge`, or by the daemon within ten minutes.
- **`co run add --server "<why>"` keeps a run off this machine:** it goes to the machine that `away` in `lanes.toml` names, or waits until that one may answer again. A clone in the work folder of a member of another harness than Claude Code has this by itself. An `away` script ends with 77 for a run that may never go there, and with 75, as before, where nothing answers now.
- **A lead may hear, as its turn ends, what its tasks did that the owner has not been told:** `news` in `routing.toml` names who. One line per task: the steps it took, the rows done and what went live. A note to the owner ends that news, each piece is named once, and the lines come at most once in three hours, unless something went live. None of a task kept back, nor of one the page never shows.
- `by_hand` in `build/lanes.toml` names the programs that a member may start past the queue. With the list, `co hook write` refuses every other command that the queue starts, however the line spells it, with the `co run add` line to use; without it nothing is refused. A call for help, a version or a list of tests goes through.
- **Open the owner's page on its own computer without a certificate:** where `host` under `[site]` of `page.toml` is a `localhost` name, such as `co.localhost:8444`, the page is `http://…`. The sample company has such a page, and the README leads there from `git clone`.
- **A pinned line may ask for no review:** `requires = []` in `[[gate.merge.pins]]`. Its pull request needs no approval once five facts hold, read from GitHub and `co`'s reviews at the merge: it changes that line alone; the new commit is on main of the line's repository; it is only ahead of the old one; every check passed there; and each pull request merged between the two had the approvals it needed, so a new version follows only merges whose reviews are in. A commit pushed to main without a pull request fails the fifth. The merger writes the five answers into the pull request's thread. A fact that fails, or GitHub's silence, asks for the reviews as before, and names why. A reviewer's standing changes still stop the merge. `requires` stays required.
- **Built programs make room on a full disk.** With `programs_need_gb = <n>` in `lanes.toml`, a run that starts on this machine first removes the programs of ended runs while under that many GB are free.
- **A member at a question in its own window is `stuck`, no longer `idle`.** `co staff list` says since when, and its
  JSON has the state `stuck`. Once the question stood five minutes, who runs the member's open rows and the manager get
  one notice, with the known programs the waiting call runs, such as `git` or `cargo`, and no other word of it. Your page has
  to know the state before this version serves.
- `msg.traffic` asked with `after` lists the open asks but for the old ones, which `older` counts. A page that holds the messages of the answer before reads far less.

**Changed**

- **A write of `plan.md` answers in seconds on a store with a long history.** One search of the history finds the plans of all tasks, where each open task had one of its own, and the service goes on from the last commit it read.
- **Git and gh start faster out of the background service,** which no longer copies its memory's tables for each start: 6 ms a start in place of 32 with 300 MB held.
- **A press on Merge waits for what can pass:** a conflict, a rule that binds the owner's account too, such as a check that runs, or a GitHub that gives no answer. The daemon merges once that has passed, and the card says what the press waits for. A conflict closes no button any more: it is a note there, with who fixes it. While GitHub gives no answer a merge can be pressed too, with the passkey, and an approval that comes first waits like the merge. What waits can be taken back with one click. It ends after seven days, when all work is stopped, when the browser that pressed is no longer signed in, a day after its last use at the latest, and when the pull request has a commit that does more than merge the base and mend its conflicts: then the button is there again. A restart of the daemon ends none: `waiting.json`, beside `signed-in.json` in the store's folder of state, keeps what waits, for the daemon alone. Close both files to your members' sessions. A stop that was lifted again counts, for a pressed list too. A commit that does no more is merged by the same press, with the owner's approval given anew where the press gives one.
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
- **A row its member works on no more comes free by itself.** After a day in which its taker took no step in the task, ended no run for it and changed nothing in a clone of the row's repositories, the daemon asks the taker, and a day later it gives the row back where no answer and no work came. Where the taker is no longer on the staff, it does so within the hour. A row stays that waits for something, has an open pull request or a question nobody answered, or names a day still to come. Its member and the lead hear it, the row is offered, and `co take` shows what is known: the branch, the last run and the last step.
- A row that turns free is offered to a member at rest too, whatever rows it has open. Before, one open row kept the offer from it, also one that waited for a review.
- The hook for closed paths no longer takes a bare `/**`, the end of many a pattern, for a path. A search of `/**` is still refused.
- **A push to a public repository needs its search.** git's helper gives no login where the clone runs other hooks than the company's, or none.
- **A merge that the owner didn't press needs each check that the branch requires:** `co` reads them right before the merge, whoever does it, and starts none past one that failed, still runs or never ran. GitHub's own call merges past them from an account that the rule doesn't bind.
- **`co pr merge … --reverts <link> --decision P-…` merges a revert past a red check,** by the owner's recorded word. git tells whether it is one: it has to leave the very files that git's own revert of the named merge does. Two are refused: a word that links the undone request alone and was recorded before that one merged, since it was the yes to the merge; and a request of several commits that were pushed to the branch as they are.
- The page over a copy of a store takes files too. Before, it answered each with an error.
- **A lead is asked for the verdict that a pull request lacks alone.** Once its author approved it and nobody else is due, the watcher sends the lead, or the manager in their place, one open ask with the commit, who approved and since when. A draft counts too. Their verdict ends the ask. It ends by itself once the request waits for somebody else, merges or closes.
- `co msg send --notice` tells its writer when the text asks something: a notice holds nobody to an answer. "Until your word", "waits for your yes" and "for you to decide" count as asking.
- **A message to a role passes over a standing member of another role,** and so does a question to one that nobody of its task has. Before, it could go to whoever one open task had given the role. Where nobody else has it, that member still gets the message.
- **`co run add -- cargo run --example …` is refused** where the queue takes `cargo build`: queue the build, and start the example by the path that the message of its end names. The refusal has both lines. The example then holds no place in the queue while it runs, and starts again without a build. Take `cargo run --example` out of `programs` in `lanes.toml`.
- **A `gh api` call is read as GitHub reads it.** The shim reads its route without the query and with its escapes read, and a JSON body by its texts. A body that GitHub reads as JSON and that does not read is refused.
- **A lead is asked to decide a reviewer's changes only once they have stood for 30 minutes** with no newer commit: their author answers them first. The ask names each finding with its file and line. The ask for a verdict that a pull request lacks alone goes out at once, as before. There is nothing to set.
- **`co memory read` and `co memory propose` no longer warn of missing brief texts.** A role with a brief of its own in `roles.toml` has it whole in its card, so no template is looked for.
- **A plain `cargo run` past the queue is refused** where the queue takes `cargo build`: the refusal offers the build, and the program is started by its path.
- The hook reads a command over several lines as one, with the heredoc at its end, and an apostrophe in a comment opens no quote.
- **`co decision add` asks what the owner's words want built** and records nothing without an answer. `--feature none` says nothing, `--feature Talk,T-0002/Files` names features that stand, and `--features <file>` brings new ones, each with its work: a subtask of a task you name, or a task of its own, opened at once. The decision, the line of `spec.md`, the row of the plan and the task are written together or not at all. Whoever calls the command from a script adds `--feature none`.
- **`co plan <task> spec.md --features <file>`** writes new features with their rows for a lead.
- `co hook write` counts a deletion for the names that reach it, by a pipe, a loop, a `$(…)` or a variable. A line that searches files and then removes a file of its own runs.
- **A deletion is judged alike however it is written.** `rm -r`, `find … -delete`, `find … -exec rm` and names handed on to `rm` are refused where a folder below is closed, one closed to changes alone (`Edit(…)`) included.
- The hook reads the words behind a `$(…)` as words of the same command, and `"${list[@]}"` as the words of the list. A line that deletes and sets several names to several values each is judged with every combination.
- **A row that comes free while each member who could take it is at work** is no longer kept back and offered to the first one that rests. Each of them hears of its next piece as its own turn ends, where `next_piece` in `routing.toml` names it. A member at rest is offered the row at once, as before.
- **The lead hears of a row that is held for what has ended:** once every request, release, day or question that a hold names, as in `held (until <request> merges)`, has ended, `co` asks the task's lead once to open the row or to say what holds it now. A hold that names none of these, or a request that no task links, is left alone. `co plan` says so once as such a hold is written, and one that waits for the owner's answer is asked for its question's number.
- Under a stop that leaves rows out, a request merges only where the stop holds no row of another whose commits it holds. `co pr link --row` and `co leave` keep a held row in the request it is for.
- **A role other than the manager can be held for what a reply asks of the owner.** With `team-lead` in `holds` of `build/asks.toml`, the turn goes on with `co ask`, since the owner's list is the manager's alone, and a question that the member has open counts as listed.
- **`co msg list` and `co msg search` take little memory:** the daemon looks through its log itself and answers only the messages the list prints, where it collected every message of the member before.
- **A member that comes to rest is asked once what it waits for.** At the end of a turn `co hook stop` names its last message where that asks a lead or a manager something and holds nobody to an answer, and each row it took that has no open request, no run and nothing it waits for. The turn goes on once: the member sends the question as an ask, goes on with the row, or lets it go with `co leave`. There is nothing to set.
- **A member whose session lacks the tools every member is given is told to the leads once.** The servers of `wake.toml` say which tools: the daemon reads each member's transcript that grew every ten minutes, and tells of one that still lacks them a pass later.
- **A merge that asks you whether your row is done sends no notice of the same merge beside it.** The notice stays where nothing is asked, and where another head merged than the one you named.
- **A row whose requests are all merged takes no place of its owner's.** It counts neither as work nor as the next piece while its change is not live yet. Its owner is asked at the last merge whether it was seen working. While the row stands it is asked again: when the next version of `co` serves for a change of `co`, and each day for any other. It is not taken for a quiet row and given to another.
- **`co plan` refuses a table of open rows without a column `state`.** Each of its rows would be offered as open. A plan that stands so still reads, and a write that touches none of its rows goes through.
- **Rows that begin with the same word** are each compared by their whole first cell, so adding a column to a table of taken rows is no longer refused. A taken row that leaves the plan is refused also where another row begins with its word.
- **A second open row of one word:** the refusal names both rows.
- A commit that GitHub says is not in a branch is asked for once more where the branch moved less than a minute before.
- **A note says what brings it, or why nothing can.** `co note moment N-0001 --body-file -` gives a note the event that brings it by itself, once you saw where it would have come in the last days, or the reason why no program sees its moment: `unseen: …`. Its question still finds it. `co note moment` alone lists the shown notes that have neither. `co memory propose` keeps a note under a topic only with its `unseen` line.
- **An empty conversation reads its note once and looks for no message wait:** the text that asks for the note keeps it under 9 KB, the text that opens the conversation names the Read tool, and the card says that `co msg wait` itself tells of one that still runs.
- **`co plan` types nothing `co` knows of a row:** a row it adds or changes is refused, with its line as it should read, for a state other than `open`, `held (<why>)` or the one it had, a take written by hand, an `after` name no plan has, waits that come back to the row, an owner cell no offer reaches, and a second open row of the same first word.
- Before a press, the owner reads which work they stopped a merge would bring in.
- **`co update` installs a program that GitHub built only with its signed record.** Beside the checksum of `[package.metadata.co]` it now asks GitHub whether `release.yml` on `main` built that file of the pinned commit, before the file can run. Without the record the update stops, and the running program stays.
- **`co update` never builds in place of a release that the pin names.** Where the file does not come, or the release is of another commit or platform, the update stops and tells the managers. To have a version built on your machine, take `[package.metadata.co]` out of `build/co/Cargo.toml`.
- **A question belongs to a subtask, a row of its task's plan.** `co ask` and `co wait add --task` take `T-0001/Menu`; a task that has open rows is refused alone, with each of them named. A question asked before stays open and is answered as ever. What the owner decided for the whole task stands on `co task show` and comes with `co take` and the next piece. `co task show` sums the points of the open subtasks and of the done ones, `co plan` refuses an open row, new or changed, without its points, and a lead hears once of an open task that has no open subtask.
- **A row that nobody works on is free sooner:** its member is asked after 4 hours without a sign of work, and it is free again an hour later without an answer, in place of a day and a day. Only hours in which the member could work count.
- **A session that starts is seen at once, also where its record is looked at before it is written:** `co` could miss it until the session's next change.
- **A refused `co take` lists only rows that a take gives:** a free row that still waits for another, or that is held, is left out until it can start.
- **A row ends once each sentence of its text is done or has another open row.** `co finish <task> <row>` prints the sentences by number and is refused until `--part 1,3-5=done` or `--part 2=<row>` answers for each. A sentence given to a row is asked for again when that row ends. The refusal ends with the command to send, with all that was typed. Nobody judges an answer: `co task show` prints the sentences of the last five ended rows with how each stands. A merged request no longer ends the other rows it is for: `co finish` names them, and each ends with its own words.
- **A row ends with `co finish <task> <row>` alone.** `co plan` refuses a state of `done` that is typed by hand, names that command and shows the row as it should read. `dropped` may still be typed, and a row that was done before may move or change its other cells.
- **A row that changes a program ends with what was seen of it live.** `co finish <task> <row> --seen "<what, where, what it showed>"` keeps the line with the row, and `co task show` prints the last five of them. Without it `co finish` refuses and prints the command to use, with the results that were typed. A row marked `[no build]` is not asked, nor is an unmarked one that leaves only files, messages or decisions. One marked `[build]` always is.
- A free row goes to the next member ten minutes after the last one heard of it, also when that one is busy or its wake failed. Under a stop with exceptions, the pull request of an excepted row merges by itself and is offered to the owner.
- **The page says of a row what `co` says:** it is begun once a member took it and nothing it names is left to come. Before, a row that only named a member showed as begun, and so did one a closed task had left open.
- **A row says how much work it is:** in a table with the column `points`, `co plan` refuses a new row without a number of 0, 1, 2, 3, 5, 8, 13, 21, 34; `co task show` prints it, and the page is told it.
- The notice of a run's end says how many tests ran and names up to five that failed, else the compiler's first error. A run with `--front` or `--mac` tells names alone.
- **A build that a script starts past the queue is refused too.** Where a line runs a shell's script, the hook reads the script, and those it starts, and names the build it found. `by_hand` in `lanes.toml` now also takes a script's file name, for one that a member may start all the same.
- **`cargo run --example` past the queue is refused wherever the option stands** in the command.
- **The line that the refusal offers** leaves out where the output went: `cargo test > log` was offered as `cargo test '>' log`.
- **A small package of your own waits less.** In a clone without a remote, a `cargo` command for one package that takes no code but its own and the registry's goes to the short lane.
- `co pr merge` and the page's merge button: the squash of a pull request that the App opened carries the App's `Signed-off-by`, below the text GitHub writes. GitHub makes the App its author, so a check that wants each author's sign-off turned the main branch red.
- **A reply that says a piece of work rests until the owner lifts their stop no longer keeps the turn going.** One that asks the owner for a word or a choice beside it still does.
- **`co task show` lists the open subtasks in the order `co order` gives them.**
- **A verdict is recorded only once its reviewer has answered the questions of its role:** `co verdict` refuses one that leaves a question open, lists the open questions and gives the command to run again. "cannot" with its reason counts as an answer. The answers a refused verdict gave are kept, so the next one needs only the rest, and an answer given at an earlier head of the same request stands. Where the questions can't be put, the verdict goes through with a warning that says why.
- **A version is out as soon as GitHub has built it,** marked as a pre-release until somebody tried it and takes the mark off. `releases/latest` leads to the newest one without the mark.
- A run that waits in the queue wakes only at the end of a run whose place it may take, and reads a run that is over once. Each end woke all that waited, and each of them read every run of the last week again.
- A new decision of the owner's for the company, a repository or a project reaches each member it holds for, once, with its next message. Whoever recorded it hears nothing of it.
- **What a row waits for stands in the column `after` alone.** `co` reads no order any more from the column on the rows
  beside, from `waits for` or `starts after`, from an owner cell or from a sentence. `co plan` names the open rows it
  writes in a table without that column, since each may start now. `co plans-after`, which moved older plans, is gone.
- **The page says that an answer of the owner's is sent as soon as it is written down and on its way:** its decision is recorded right after, and no longer holds up the page while the store is busy. Where it can't be recorded, the managers hear of it after two minutes in place of ten.
- **The check of what the page never shows reads the log of the decisions again only once it changed.** Each route of the page asks that check, and each time it read the whole log, one after the other.
- **`co wait edit --task` names a subtask,** `T-0001/Menu`: a task with open ones is refused with their names, as `co wait add` refuses it.
- **An offer names small rows that own a folder too:** a folder no longer counts as asking for a further reviewer because a file in it does.
- **Small rows go together:** the offer of a free row names the small free ones of the same task and repository that fit in one pull request with it, at most five points in all.
- **A run for another machine alone** that is refused there hears at once of another one that ended there meanwhile. A clone stays in that lane after its member of another harness left the staff.
- An answer that a page already holds is not sent to it again, and long answers go out packed, but for those with the marks of a press.
- **The last approve is asked of the team lead with the fewest open calls, whichever task it is.** A call that a lead has not begun after ten minutes moves once to a lead with fewer. There is nothing to set.
- **What the owner's list asks already is not added again.** `co ask`, `co answer --up` and `co wait add` first show each open item that may ask the same: one about the same pull request or run, or in mostly the same words. Send it again with `--same-as <n>`, and nothing is added: that item's answer goes to you too, and so does the news that it left the list. `--unlike <n>`, once for each, adds yours as another question. `co answer Q-… --same-as <n>` ends a member's question with the item that asks it. There is nothing to set.
- **`co task new` beside a `CO_STORE` folder** takes the commit of `main` that the clone holds and fetches nothing. In a fresh clone of `co` with the sample company it was refused, since `origin` is not the sample's repository.
- The daemon takes less memory for the messages it has logged: a list by their ids holds the place of each message's line.
- `co next` shows a task's lead the features that no row builds, and the decisions from the owner's page of which nobody
  has said what they ask to be built. `co decision work P-… --feature … | --features <file>` says it.
- `co task show` and the close of a task name the features that no row builds, and `co plan` names the rows that say
  nothing of a feature.
- **More spellings of a build past the queue are refused:** one inside a quoted `$(…)`, a program named by `$(command -v …)` or `$(which …)`, a shell with `-o <option>` before its `-c`, a long option with its value apart (`timeout --signal KILL …`), and `pnpm --dir`, read as `pnpm -C`.
- **A heredoc behind a quoted `\$(` is read as text again.** Its lines counted as commands before.
- **A decision that asks for nothing to be built waits for a second person:** it counts at once, and `co decision confirm <id>` closes it, by the task's lead for a manager's word or by a manager for the lead's. Nobody confirms their own word. `co next` lists it under `confirm:` for the one who confirms.
- **A member set to off keeps no row.** Its rows are free again at the next pass, within the hour, as those of a member who left. One that stands a day at a question in its window keeps them, and the lead of each one's task hears it once.
- **A free row's offer says no more that the owner asked for it lately,** and a row that cites a decision of the last 24 hours goes before no other: `co order` alone says what comes first. A card's template `card/take.md` has the one blank `$co`.
- **A free row that only the member who lost it could take** is told to the task's lead. A member named on a row of a task that goes on hears it, also one who is not on that task.
- A free row that a member just heard of is named to nobody else for ten minutes, also when it is the only free one and several turns end at once.
- **A free row wakes one resting member, not all of its role.** The next one hears it as that member's turn ends without a take. Each further free row goes to another member. A row that a message offered is not named to the same member again at its turn's end.
- **A member's card starts no second message wait:** it says to run `co msg wait` only if none runs yet. One that began before the conversation was cleared goes on after it.
- **The manager orders the work exactly:** `co order` prints the open tasks in their order, `co order T-0001` the open rows of one, and `co order --all` all open rows in the one order they are offered in. `co order set --file <list> --base <n>` writes a whole list; one made from an older order is refused. `co order set T-0001/Menu --at 3 --base <n>` sets one row to a place among all: it stands there whatever the place of its task and moves up as work ahead of it ends, and `co order unset` takes that back.
- **Offers, `co take` and the next piece go by that one order.** Until the tasks have a first list, they go by the orbits as before; after it, by the order alone.
- **`co task move` takes `now` or `later`,** first or last; `next` is gone, since `co order set` names any place. `co task list` shows each task's place.
- A row that somebody can take now is offered by the daemon alone, once: a new one, one whose wait or hold ended, one let go, and those of a task that goes on. `co plan` and `co unassign` no longer offer rows themselves, so they return sooner.
- **The daemon asks GitHub less often for the base of a pull request.** What calls the reviewers, what asks a lead for the last verdict and what tells of the checks share one answer until an event moves it. There is nothing to set.
- **The daemon reads a run of the queue that is over once,** not at the end of every member's turn. On a real store that was two thirds of its processor time.
- A run that names its test program as `--test=<name>` or its crate as `-p=<crate>` takes the short lane and gets CI's answer, as with a space.
- The page loads faster: its files come packed, and a browser that opens it again gets only the files that changed.
- **`co msg park --until` takes all that a plan's row can wait for:** a row with its task (`T-0001 Menu`), a question or one answer to it (`Q-0001 yes`), a release and a day, beside an answer, a pull request and a moment. The ask comes back to its member's queue once that has come, or can never come, and the word says which. The member that asked hears at once why its ask waits and until when.
- **"CI passed" comes only once every workflow of a head has ended,** also one that has listed no job yet. `co pr state`, `co pr merge` and the notice to a pull request's author read the same answer, and name such a workflow as `still running: workflow <name>`. A head without any workflow counts as passed a minute after its last check.
- The daemon names a member's next piece from what it holds in memory, so the end of a turn gets it in time on a loaded machine. A piece counts as named only once the member has the line.
- What stands beside a button, and why it can't be pressed, is said in plain words: "No approval counts for this version yet." The lines that `co pr merge` and `co pr state` share with it read the same: "no approval of its newest version by …", "these checks failed: …", "still asking for changes: …".
- Why a folder or an image stays, and why a clean-up or Docker doesn't start, is said in plain words: "we couldn't install exactly the same again".
- How a press ended, why an answer or a passkey is refused, and the sentence that repeats what was pressed are said in plain words: "You approved it, but it isn't merged yet. Press again." What went wrong inside stands in the daemon's log. Sentences written before stay as they are.
- **Points in work:** a member may hold rows of 5 points together, or as many as `allowance` in `routing.toml` says. `co take` gives the row you name and the small free ones of the same task and repository that fit with it, for one pull request, and refuses a free row that doesn't fit. A row of more points goes to a member with nothing in work. A held row, one that waits and one with an open pull request don't count.
- **A free row without points:** it is offered to nobody, and the lead of its task is asked for them.
- **An author answers the questions on a change before it is open to reviewers.** Where questions are on, `gh` refuses a member a `pr create` without `--draft` in a repository of its open task. It refuses `gh pr ready` until a task links the pull request and each question at its head is answered, and prints the questions. A `gh api` call that does either names these two. A person's call, and one in another repository, runs as before.
- **`co run add` ends with the run's number and output,** below what GitHub said of the files.
- The owner's page gets its tasks, rows and roles in a fraction of the time: a text is judged once, and a commit is read once.
- **An open pull request whose author is off or has left the staff is told once to who leads its task,** where it asks something of that author: changes to answer, its self-review, a conflict, a failed check, or a draft to end.
- **The line that a member has no row left** also says, where a feature of the task has no row, how many others of its
  role rest, and names those features.
- **On another machine the runs of one clone go side by side.** Only this machine's runs share a clone's build folder, so only here do they wait for each other. A free place there goes to the member with the fewest runs going, then to the run added first, and `co run list` shows the waiting ones in that order. There is nothing to set.
- **What happened to a pull request is said once.** Its author hears that every review is in, with the merge line to send, when the last review came and its checks passed, whichever is later; no approve is told before, and the team lead hears of none. A push tells the reviewers it left behind nothing where the new head runs checks: "CI passed" does, and holds the command that shows what changed. At a head without checks they hear a minute after the push. A merge is told by the newest merge line alone. The runs of a member that ended by one look at the queue are one message. There is nothing to set.
- A rule for a closed path that has a star in it holds for searches and copies too. For a `**` the daemon walks the folders below it each hour and keeps the list of the paths it closes, for its owner alone; `target`, `node_modules` and `.git` are left out of the walk.
- **A day in which nobody works counts against no taken row.** The day of quiet until a member is asked about its row, and the day it has to answer, are 24 hours in which it could work: none counts in which nobody took a step in any task, the owner held all work, or the member was off, at its plan's limit or stuck at a question.
- **The message that starts a weekly run counts the takes of its time:** how many rows were taken, and each reason a
  member gave where `co take` asked for one.
- **The page is told which tasks can't be read whole,** not only how many: `page.tasks` names them in `unread_in`.
- **The daemon takes less memory for the tasks:** a task's list of events has no spare room, and the review groups that verdict after verdict names lie there once.
- **A verdict's checks stand beside it** in `co pr state` and in the thread file: `security-auditor ana-1: approve at this head, checks not-critical`. Where the company may merge a path only after an approve with a check, the line `missing` of `co pr state` names the path and the check until one says it.
- **A restart of the daemon no longer walks the whole work folder.** The list of closed places that the last daemon left serves until its hour is over or the settings change.
- A row of a kind that this version does not know no longer stops the decisions from being read: it is passed over with a
  warning in the log. So `co` can go back a version after a later one wrote new rows.
- **`co pr diff` ends with the questions its reader answers in the verdict.** They are recorded as asked, so `co verdict` asks the same ones and takes the answers at the first try. Its first line says that they are there. An author, and who has no role in the task, reads the change alone.
- **A built row that names another mark in its text is asked for the live look too.** The first of `[build]` and `[no build]` in a row's label is the row's own.
- **The page's answer on the open tasks carries their orders.** Each task says its place on the board, each row its place in its task and among the rows of all tasks, whether it was set there, and whether it came after the order was written. The tasks stand in the board's order. Four new words of the page ask for a place: `place_task`, `place_row`, `set_row` and `unset_row`. Each goes to the manager with the base it was read from, and `co order set` and `co order unset` write it.
- The page's answer on the open tasks gives the points of each task, open and done, and each open row's points and where it stands. A new word of the page asks to cancel a row; it goes to the manager, who gives the row up.
- `co task show` says how many of the done subtasks have no points, as it does of the open ones.
- **The refusal of `gh pr create` names the task whose row the author took** in that repository, and `<task>` where several fit alike. It named the oldest one.
- `co run`: a run that the other machine turns away lets those behind it go on at once. Some waited until that run had ended.
- `co msg send`: a text that opens as a merge line does, `merge <link>`, but goes without `--merge` says so in one line, with the command that makes it one; it is sent as it is.
- **The daemon takes less memory for the usage:** what it knows of a message lies in one place, and the entries of a log go once they are kept on disk.
- Once a day the notes that nobody judged yet, and those sent back to their reader, go to one member who wrote none of them, with the command that has each read.
- The daemon asks GitHub for a pull request's base, and whether a branch holds a commit, only once an event may have changed it, or after an hour. It asked every minute.
- **The page can tell why a member stands still:** `page.members` says of each one that does no work whether it waits, and for which run, review, answer or merge, since when and whose move it is; or why it cannot work: off, at its plan's limit, at a question in its window, or down. One that nothing holds is free.
- **Why a merge waits for the owner is said without a key of the settings:** "It changes src/pay.rs: it moves money. That always needs your yes." Members still read the rule that holds it. The item no longer says one thing twice.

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
