# Changes

What each version changes for a company, and what the company has to do. `co --version` prints the number of yours, and `cargo run -p co-changes`, in a clone of its code, what `main` has and no version yet.

The middle number grows when a company has to do something: a settings file, a command or a stored line it relies on has changed or gone. The last one grows for all else.

## 0.14.0

**What you have to do**

- **Write `co tell <task>/<row> --part <part>` where a text of yours names `co tell <task> --row <row> --part <part>`:** `--row` is
  refused. `<part>` is `work`, `reviews` or `queues`, as before.
- **Where a member runs in Antigravity, write `[launcher.adapter.antigravity.service]` into `build/harness.toml` before the update:**
  `clear`, `ports` and `ask`, each with a value. Without them the CLI does not start, and `co settings check` names the gap. The version
  before passes the table over, so it may stay there for a step back. Codex and Kimi do not start with such a table.
- **Where a member runs in Codex, install its release 0.177.4 before the update,** and name it as `executable` of
  `[launcher.adapter.codex]` in `build/harness.toml`. Any other release halts the member, and the message names the one that was found.
  `crates/co-adapters/tests/codex/RECORDING.md` says how a new release is tried.
- **A page of your own that reads `unseen` of `page.table` or `page.stream` takes `rows` of `page.mail` in its place,** with the update:
  the two no longer answer it.
- **Where you have `build/unreleased.toml`, write an entry there before the update for each of these switches that stays off:** `describes`,
  `looks.clean`, `looks.situations`, `looks.sentences`, `looks.reader`, `looks.writer`, `row_end.asks` and `row_end.drafts` of
  `memory.toml`, `decided` and `dollars_a_day` of `reader.toml`, and `asks_word` of `routing.toml`. `co settings check` fails on each
  one without an entry, where its file is there. The version before only tells of an entry whose switch it does not know.

**What you may add**

- **The card that a member reads at its start can carry a shared part on reading code.** Write it in `build/templates/shared/code.md` and name
  `$code` in `card/standing.md`, `card/contractor.md` or both. A company that names it nowhere needs no such file.
- **A check can name a group of steps, such as `outside` or `lasting write`.** The list stands in
  `intents/<owner>/<name>/groups.txt` of the company's build folder, one for each repository, and `co check` reads it by itself.
  The name then stands wherever a step does, and behind `in` where all its steps are calls. Several steps with `or` between them
  count as one without a name. A name in the list that the code no longer has is told with its group and line, and what rests on
  its absence is "can't tell". `co-intents --groups <list>` takes such a file.
- **The daemon has each of the owner's decisions judged once it is done:** one call to the model, without a tool and without the
  prompt cache, says whether somebody can use it again. `[decided]` in `build/reader.toml` turns it on, with the moment `from` which
  decisions count and the most `dollars` that one judgement may cost, out of `dollars_a_day`. Without the table none is judged.
  - One that holds until another replaces it is judged as it is recorded, any other once it is over. One that was replaced is not.
  - A yes waits as a note by `judge` for the notes' reader. A no stands in the decisions log, with its reason.
  - Members' notes go first: a decision is judged only while no note is due.
  - None of a task in `closed` of `build/notes.toml` is judged, nor one that names such a task or holds a key.
  - `co decision add`, `sort` and `end` end the note that was made of a decision they replace, change or end. So do words
    that are marked as a closed task's later. An answer on the
    owner's page that replaces a decision now sends the members' notes on it back to their reader, as `co decision add` does.
  - A version before this one refuses `reader.toml` with that table, so take it out before you go back to one. It reads the
    decisions log as before.
- **The daemon has each waiting note read by itself,** soon after it is kept, one at a time. `dollars_a_day` in `build/reader.toml`
  turns it on and is the most that the readings of a UTC day may cost; without it, `co memory read` alone reads a note.
  - A version before this one refuses `reader.toml` with that key: take it out before you go back to one.
  - Its writer hears with a later turn what the reader said, and is not woken for it.
  - A note that rests on a message is read too, whoever may open that message. The log names the message and holds no reason
    of the reader's. A text that it put right, and its topic, go in only where the writer may open the message. A writer who may not
    reads no word of the reader's.
  - A reading that fails is tried three times, then the lead of the task in `build/notes.toml` hears why, and the note is tried
    once a day. What stops every reading, such as the account's limit or a lost sign-in, counts for no note: one is tried each hour,
    and the lead hears of it once.
  - `co next` shows a team lead each note that has waited a day, or that waits because the day's dollars are spent. Nobody is asked
    any more to have the notes of others read.
- **One text on what a member keeps of what it learned can stand in each role's prompt.** Write it in
  `build/templates/shared/keep.md` and name `$keep` in `agent.md`, or in the company brief of a role that is to have it. A company that names
  it nowhere needs no such file.
- **Nothing is looked for while a member reviews a request, until its own first look is handed in.** The daemon begins no look at the
  steps of a member with a review seat, also once its time there is over and no verdict fills it. What was found before still comes.
  The answer to the first round of `co verdict` brings what the company's memory holds on the findings of the form and on the change,
  two texts at the most. Where a review has no rounds, `co verdict` prints them before it records anything, and the same call again
  records the verdict. It holds for whom `co memory on` names.
- **A review that does not fit into its chat is told.** Where `co` lays a review that fills the chat, the message that starts the
  reader gives about how many tokens it takes, what the chat held before, and the size at which Claude Code shortens a chat. The lead
  of the task hears the same.
- **A role's prompt can carry files that other roles do not get.** `carries = ["build/templates/shared/design.md"]` at a role in
  `roles.toml` puts each of them, whole, behind the role's own text or its brief. `co roles gen` writes them in. A version before
  this one refuses `roles.toml` with the key: take it out before you go back to one.
- **The owner's page can show at each row of a plan what is its own.**
  - `page.talk` asked with a `row` answers its notes, the questions about it with the owner's answers, what merged for it and its
    end too, no longer the comments alone. In the talk of the whole task each answer, note, question and end says its `row`.
  - A row's end is a new entry, `ended`: `done`, `dropped`, or `split` with the rows that go on with it, and the pull requests
    that merged for it. A row that is open again has none.
  - `page.waits` tells in `row` which row a question is about, and a task's decisions tell in `rows` which ones they hold for.
  - `page.mail` counts in `rows` what is unread at each row, those that ended too.
  - A day's merges stand at the last of them, so the day is unread again after a later one.
- **`co tell T-0001/Menu` tells the owner something about one row.** A name that the plan does not have is refused.
- **The end of a row can ask whoever did it what the next one would meet too, and count what comes of it.** It asks in one of two ways,
  where the line on a note stood: in the answer of `co finish` or in the notice of the last merge. It comes once for each row, wakes
  nobody and holds nothing back. A row that was given up asks nobody.
  - `asks` is for one sentence on what cost time or surprised there. `drafts` shows each line of the member's own summary on what was
    tried and failed, and asks nothing where there is none.
  - `co memory learned T-0001/Menu --body-file -` reads the sentence, or takes the number of a draft in place of the option, records it
    and asks what makes a note of it. `nothing` and a note's id are answers too. An answer for a row counts for its task, whose
    close then asks that member no more.
  - `[row_end]` of `build/memory.toml` says whom: `asks` and `drafts` are `"nobody"`, `"all"` or a list of names. Without it the line on
    a note stays for everybody. An older version of `co` refuses the table, so take it out before a step back.
  - `co settings check` refuses a name there that no member has.
- **The index of a repository can keep the code of each Rust function,** for checks that follow a value or the order of calls:
  `functions = ["<owner>/<name>"]` in `build/compiles.toml`. A build after a change then takes about twice as long.
  Where another machine reads the repository, those files that this machine lacks come from there with the index, and each is
  checked before it is kept. Commits that hold the same crate share its file. The files of a repository's own commits take 2 GiB at most
  beside what its open pull requests need, and so do those of the changes that commands point at, and those of each pull request
  from outside. Set the key once this version serves, and take it out before you go back: an older one reads nothing of a
  `compiles.toml` that has it.
- **`co check` asks what must hold in the code, and a program answers for each place.** It reads a check of three or four
  lines on standard input: which places it is about, and what must hold there. It answers yes, no or can't tell by what the
  compiler said of the code, and shows the code around each no. `co check --words` prints the language, with an example of each
  question: who reaches a place, what ran before or behind it, lost failures, forgotten cases, calls in a loop, and where an
  argument comes from. It reads Rust alone. `--at <commit>` asks about a commit and has it built first where that is needed; a
  commit of a stranger is not built. It ends with 0 where all hold, 1 at a no, 2 where a check does not run, and 3 where
  something stays open or code that serves was not read. An answer that is longer than the session shows leaves out first
  the lists that its flags add, then the code around each no, and one that is too long even so is refused. `functions` in `compiles.toml` names the repositories that it can read.
  `co costs` tells how the checks of the last seven days ended.
- **The daemon can look for the memories that fit a member's step while the work goes on.** `co hook post`, `failed`, `prompt` and
  `stop` tell it of each call once it has returned, of each prompt and of the last words, and a later hook hands over what a look
  found, once, with the step that it was about. Nothing waits for a look and nothing is refused.
  - It hands over a memory once to each reader, a subagent too, and says of a decision that it binds and of a note that it is a tip.
  - `co memory on <member>` turns it on for one member and `co memory on` for all, which a manager or a team lead may; `co memory off`
    ends it for all, and every member may. Both hold at once, in the sessions that run too; what waits for a member goes at its next
    step. It is off until somebody turns it on.
  - `~/.local/state/co/memory-looks.jsonl` gets one line for each look that ended: when, how, the ids of what it found, its dollars and how many
    calls later it was read. No word of a conversation stands in it.
- **The daemon can keep for each decision, note and part of the company's own texts when it matters, and finds them by it.** With
  `describes = true` in `build/memory.toml` the model for plain searches names up to four situations of each new or changed text, ten
  texts a question and five dollars a day at the most. Without that line nothing is asked and nothing is paid.
  - A version before this one refuses `memory.toml` with that line: take it out before you go back to one.
  - `co memory near "<what somebody is about to do>"` prints the nearest texts that you may read, by their situations, their writer's
    moment and their own words; `--for <member>` leaves out what that member may not read. The search's model runs in that command and
    never in the daemon, which has the vectors made by a program that ends.
  - A text holds from the moment it is recorded, whether the model answers or not. Its description goes once the text is changed, ended
    or replaced.
  - The daemon keeps the descriptions in `memory-described.json` and the vectors in the folder `memory-vectors`, both in its folder of
    the store. Where `kept` of `[lock]` in `build/shell.toml` names that folder's files one by one, name these two and lay the lock
    before you turn it on: else a member's command can write them.
- **A recorded order says what will be done otherwise, before its work starts.** With `asks_word = true` in `build/routing.toml`, each
  new order of the owner's gets a word on it: what will be otherwise, and a place for each of its sentences. Without the line
  nothing is asked, and an order recorded before it owes no word. An older version does not read a `routing.toml` with this line: add
  it once this version serves, and take it out before you go back.
  - `co decision add` takes `--otherwise "<feature or sentence>: <what instead>; why: <why>"`, or `--otherwise nothing`, and
    `--settled`, `--no-wish`, `--not-built` and `--follows` for the sentences that no feature is asked by. The first call prints them
    numbered, and a sentence without a place refuses the record.
  - `co plan row` and `co plan write` ask the same of a row that is new, or whose `feature`, `what` or `gives` changes.
  - Each difference goes to the owner as a question of its own, once. `co decision word` gives a word later, and asks again what
    was not asked. `co decision show <id> --said` prints the word and how each difference stands.
- **Work on an order of the owner's begins only once the word on it is whole.** With `asks_word = true` in `build/routing.toml`, a
  row rests while a sentence of its order has no place, while nobody said what the row does otherwise, and while the owner did not
  agree to a difference. Without the line no row rests.
  - `co take` offers no such row, and says why with the command that ends it. `co order` and the page show it as waiting, and its
    lead hears what it lacks. Whoever has such a row in work hears that it rests, and that it goes on.
  - Whoever takes a row answers before the word is shown. Where the owner agreed to a difference already, `<point>=agreed d1`
    names it, for a point that it is about, and nobody asks the owner again.
  - A request, or a change without one, can't be approved or merged while a difference on one of its rows, of any task, doesn't go
    ahead.
  - `co next` names the orders without a place for each sentence to a manager, and the resting rows to their lead. The chat of a task
    lists the sentences that got no work.
  - A difference that a write of several rows names, `--otherwise d1`, stays on the rows that it stands on. One that stands on none
    of them is refused.
- **`co costs` ends with what the daemon keeps in memory now.** It asks the daemon, which counts on demand, holding no
  lock longer than one count and telling no text of a conversation. It prints the daemon's whole footprint, a line for
  the file diffs the daemon keeps for the open requests — how many requests, how many open, the bytes and the single
  largest, whose patch text is most of them — and the bytes no table counts yet (the footprint less what is counted).
  Only the file diffs are counted so far; the other holders are added later. A daemon without the route, such as an
  older one, has the command print that the memory was not read and end well.
- **The daemon finds the memories that fit a member's step.** For whom `co memory on` names, a program reads beside the work what the
  member may read, and hands over what bears on the step. It is off until `[looks]` in
  `build/memory.toml` turns a way on and gives the day its dollars. A version before this one refuses `memory.toml` with that table:
  take it out before you go back to one.
  - `situations = true` holds the words of the step against the situations of each text, and a small model sifts the nearest twenty.
    It needs `describes = true`.
  - `sentences = true` has a small model say in sentences what the member is doing and comes to next, and looks for the texts whose
    situations are nearest to these. Three more questions leave those that change the work. It needs `describes = true` too.
  - `reader = true` has three small models read the short form of every text.
  - `clean = true` has the looks search the members' notes alone, and no decision, text of the company or skill. A note whose source
    is a decision is found no more once that is replaced, ended by hand or past its last day. One that the judge of finished
    decisions wrote is found until its decision is replaced.
  - A note whose source is a decision that stays with the members of a closed task stays with them too, here and in
    `co memory near`.
  - `dollars_a_day` is the most that the looks of a UTC day may cost; without it none begins. A look that is cut off counts as all
    that it might have cost.
  - `writer = "<model>"` names the model that reads what the ways named, six texts at the most, and keeps what bears, or nothing.
    What a page, an issue or a tool's output claims never makes it leave a text out. Without it nobody judges, and the best three
    are handed over.
  - A decision for a repository or a project, and a note for some repositories, are left out before the search where the step, or one
    of the sixteen before it, names other repositories alone: by a file, a link or `owner/name`. The repository of the folder that
    the work stands in counts beside these. A prompt that names none tells nothing. Where either side is not known, the text stays;
    the program that a command runs, a repository that no text names, and the company's own by itself, tell nothing.
  - What the reader has in view or is about to get does not come up again, nor what the writer read for it within its last twenty
    calls. One that it gave more than the two lowest grades comes up again once the step is of another kind, and one of the highest
    grade that the reader did not get comes up at the next step. A prompt ends all of this rest, and at
    the words that end a turn and at a review nothing rests that was read at a call.
  - The judge also reads the passages nearest to these texts of what the conversation was started with: its system prompt, with the
    card of a role, and its files of instructions. A text that says nothing beyond them is left out, unless the step goes against it.
    One that is left out rests like one of the second-highest grade, so a step of the same kind that goes against it within these
    twenty calls does not bring it up. Of a line of more than 3,000 characters the rest is not read.
  - The member reads the store's own words: for whom they hold, what ends them, the line that bears on the step where a model
    judged, and the rest.
  - Above them, on a line of its own, stands the judge's sentence on what they mean for the step, called a model's reading that
    permits nothing. It is left out where it has several lines or more than 600 characters, where the line that proves it is
    none of the words that decide, or where the stored words lack a piece that it has in backticks or a word of it that is no plain
    prose, such as a link, a file, an option, an address or an id.
  - `memory-looks.jsonl` tells for each look what each way named, what was left out as said at the start, how it ended, its
    dollars and its milliseconds. It also tells the grade of each text that the writer read, also of one that was left
    out so, which of the named ones rested from an earlier look, and how many texts hold for other repositories. A
    look for which the day had no dollars left ends as `spent`. Of a part that failed it names the cause in one word, such as
    `sign-in` or `model`.
    Of each judge's sentence it tells whether it was `said`, or by which bound it was left out, and none of its words.
  - `co usage` counts each question to a model among the jobs of the member whose step it was. One that was ended before it told its
    cost is not in that count; the log and the day's dollars take it for the most that it might have cost.

**Changed**

- **`co code --at <repository>@<branch>` reads a repository that stands on this computer alone,** at the newest commit of that branch in
  its checkout. It asked GitHub, which has no such repository. `@HEAD` is the default branch of any repository.
- **A run that names its own build folder is never told of for compiling packages of others again.** `--target-dir` and the like take
  the build out of the shared output, whose list of earlier builds says nothing of that folder.
- **A member whose turn was cut goes on after a compaction.** `co cut` took the lines that Claude Code writes of `/compact` for a
  prompt of unknown origin and had the member wait for the owner.
  - `co staff lift <member>` also ends the wait for a prompt whose origin is unknown. It said that no stop stands before.
- **A decision is judged once what it asks for is built:** it waits while a feature that it asks for is open or planned by nobody,
  and is judged once each is done or its row was dropped. One that asks for none is judged as before.
  - A feature that is named after the judgement brings a new one, whose word replaces the judge's earlier note.
  - The model is shown each feature and whether it was built, and can answer `built` only where one was.
- **A program that `co` ends on a Mac leaves nothing running.** macOS misses a process that is being started while its group is
  killed. It lived on then, also after a daemon that was gone.
- **A change longer than a review reaches its reviewer with the essential, and the rest by name.** Above `[printed] tokens` of
  `reviews.toml` data and tests leave the patches first, then new functions, and changed places of standing code last, as far as the
  length asks. A list names each by the function that
  holds it, with its place, its size and the command that prints it. A later look keeps to the same length. Each changed line was printed before, however
  long the change was, and the text said that a smaller request reads better.
- **A team lead's answer to whether a task is still needed is taken.** Before, `co` asked the lead and then refused
  `co task needed` with "may not hand in a line `needed`", so only a manager could answer.
- **The request that mends a red main branch merges by itself.** Its author names the red run, by `co pr says <link> --mends <run>`. Once its
  branch holds the red commit and it passed the check that is red there, it no longer waits for a passing run on the main branch. Every
  other request waits as before. Where that check runs after a merge alone, where `stops_merges` is set, and where no `[[main]]` row names
  the workflow, a person merges it.
- **`co decision tie --read` and `co decision add --message` keep the owner's message.** The daemon took the conversation that the
  owner typed it in for the member who hands it in, and refused the write.
- **A note is kept by when it matters, in a sentence.** `co memory propose` asks three things where it asked five: when the note
  matters, what shows that it is true and what went wrong without it, and who needs it. Their answers stand in `when`, `proof` and
  `for`, and the note is kept at that call, without `--save`. The lines of before are read as they were.
  - An exact event is an extra, which `co memory propose --help` tells how to name.
  - `co memory read` takes a note without an event. An event that the reader turns down falls, and the note goes live by its
    words; one that names an event alone is turned away as before.
  - A `without` that no step of the session holds is kept as its writer's words.
  - Nothing of a task that `closed` in `build/notes.toml` names becomes a note: not its decisions, its messages or its files, nor what
    is written in its work.
  - A call on a copy of the store is logged with that copy's own files.
- **The reader of a note is given all of the owner's words of the decision that the note rests on**, up to the length of other opened
  texts. It had the first line alone, so a note that rested on a later line seemed to say more than its decision.
- **`co memory propose` refuses a wrong decision once.** One that stood alone under `proof` was told twice.
- **The reader of a note takes the decision that the note rests on for its source alone.** It was shown among what we have already,
  so a note that said what its decision says was turned away as a double. Any other decision that says it still ends the note.
- **`co memory propose` names the line to change where a quoted step shows a task that stays with its members.** The note went to its
  reader before, which ended it.
  - The questions say when one line `proof` is enough.
- **A reading of a note, or a judgement of a decision, whose claude did not start costs the day nothing.** It counted as a whole
  one, so a day without the program spent `dollars_a_day`. One that timed out or ended without a word still counts whole.
- **The writer of a note hears that it went live or was turned away also where the staff did not read as the reading ended.** They
  hear it once the staff reads again, without the reader's reason.
- **What the owner types after a pasted text counts as their words.** Claude Code closes a pasted block with the block's id, and `co`
  reads that mark now. What stands between two pasted texts of one message counts as pasted.
- **`co code` reads a path in the clone that holds it,** wherever it is typed: a whole path or one that begins with `..`, in `--in` and
  `--history` too. The answer names that clone, and the commands in it begin with `cd <clone> &&`. Paths of several clones in one
  call are refused, each with its clone. Before, such a path was looked for as a text in the folder where it was typed.
- **A search of `co code` no longer fails over a folder that git may not open.**
- **`co costs` counts each program of the daemon for its part as it ends.** The looks for memories have their programs in
  `memory look`, where they stood in no part before, and a turn that lasts longer than eight minutes no longer puts its programs into
  the eight minutes in which it ends.
- **`co memory propose` sends back a line `proof` that is a path or a repository alone.** It was sought in the session, where such a
  name stands in any answer, and the note's reader then turned the note away. Of two sentences without a place the second now says
  what went wrong.
- **`co memory propose` asks its three questions first and shows what is near the note below them.** Where a line `proof` is wrong,
  the refusal shows that line as it was written.
- **A role's lower `compact_at` holds for its work, and a review keeps the size of `[common]`.** A member that goes from its own
  work to a review and back goes from one size to the other with the conversation.
  - A chat that keeps one conversation for all it does, such as a team lead's, has the lower size for its reviews too.
  - A conversation with nothing left to do is not compacted: its rows have ended or wait for their merge alone.
- **`review_compact_at` of `[common]` in `roles.toml` is the size at which a conversation that holds a review is compacted.** With
  a lower `compact_at` there, Claude Code shortens a conversation of work by itself, in the middle of a turn too, and `co hook
  compact` puts that off for one of a review.
  - Without the key a review keeps the size of `[common]`. One smaller than `compact_at` is refused.
  - `co hook settings` prints the `PreCompact` hook for it, and `co settings check` asks for that.
  - The hook counts what came into a conversation since its last call, such as a review that was laid there whole.
  - A session that started with a larger window is compacted between two turns, at the size that the settings name now.
  - A version before this one refuses `roles.toml` with the key: take it out before you go back to one.
- **A review stands in its reader's conversation again once Claude Code compacted that.** `co msg relaid <conversation>` prints, for a
  plugin that answers the compaction, which part of the conversation's start stays before the summary and what stands behind it:
  what is new since the look that the start holds, or the whole review. `co verdict` refuses a verdict from a conversation that was
  compacted and shows the change no more, and names `co pr take <link>`, which prints it again. `co pr take` is not
  refused any more once it gave more time, nor once its reader gave the verdict: it prints the change where the conversation lost it.
  A review that is too huge for the conversation is told as that.
- **A chat starts on its review only once that stands there.** The daemon reads a review for some seconds before it lays it into the
  chat. It no longer starts the chat meanwhile, whose member then had to take the review by hand.
- **A start of the daemon no longer reads every finished folder again.** What a round over the members' folders found of
  one that stays is kept for a day, and git is asked again only once the folder, its branches or GitHub changed. That a
  folder may go is found anew each time.
- **A background command that TaskStop ended no longer counts as running.** Its chat gets its next piece or review at once. Before,
  another process of the chat that began beside the command could stand for it until the chat's process ended.
- **A run, a wake or a command past its `timeout` that `co` kills on a Mac leaves nothing running.** macOS misses a process that is
  being started while its group is killed, such as a compiler, which then lived on.
- **`co take` ends with the command that prints the code of the row's files:** `co code --at <owner>/<name>@<commit> <paths>`, ready to
  type in any folder, and the message that brings a chat to a row names it too. The commit is the head of the row's open request,
  else the newest of the default branch; the line says so where that head is not known. The first 12 paths of the row's files cell
  stand there, of its first repository; the rest are counted. A row that names no path has no line.
- **A vendor CLI that serves on this machine now has its own variables cleared from a member's commands, and the launcher halts the member if that CLI's service answers a call that carries no token.** Both come from a new settings table `[launcher.adapter.<vendor>.service]`:
  - `clear`: the shell line written into the CLI's home that clears the CLI's own variables from each command.
  - `ports`: how many ports the service opens.
  - `ask`: the path a port is asked, without a token; only a `401` refusal passes.
  - `body`: the body of that request (optional).
  - `headers`: extra headers the request carries, by name (optional).

  The antigravity adapter is the one that reads this table; an adapter that checks no on-machine service (codex, kimi) refuses an install that carries a `service` table. An adapter with no such table is unchanged.
- **An answer to an `--ask` wakes whoever asked, also where it is sent with `--notice`.** It waited before for the asker's next prompt,
  so an idle chat stood still with its answer unread. `co msg taken` still wakes nobody, and neither does a `--notice` that answers no
  ask for words.
- **A role's `compact_at` in `roles.toml` may be lower than that of `[common]`.** `co` then has the plugin that delivers messages
  compact each conversation of the role that is longer, between two turns, whatever messages or asks are open.
  - `co msg prompt --clears <conversation>` prints `compact` in place of `clear`. It is empty: the summary is Claude Code's own.
  - `co msg shortened` tells the daemon what became of it, which logs the size before and after, or why it was refused.
  - `[leads]` in `fresh.toml` has no effect any more: a team lead's conversation is no longer ended for an empty one.
  - A version before this one refuses `roles.toml` with a lower size: take it out before you go back to one.
- **`co code` answers a question that is typed as code from what the compiler knows.** `fn judge(`, `struct Question`, `.judge(` and
  `one|other` were searched for by their letters; they bring the whole code now, with the places that call it. Where a type has no
  function of the name, the answer says so and tells what has it; `Kind::Push` brings the enum with all who name it, and each line
  that holds the variant. What was found by letters is told as that. Behind a name whose callers are all told, lines in files that
  the compiler read are only counted.
- **A member on Codex changes files by commands alone.** Codex's own patch tool is off at each start, in a resumed thread too.
- **A member on Codex starts without the tools that its work does not need.** Codex's web search, its own agents, its goals, its
  image viewer and its image generator are off at each start, in a resumed thread too.
- **Nothing is added behind a plain read or search of code any more.** `[plain_code]` in `triggers.toml`, which had `co hook post` bring
  the whole functions of which a command such as `sed` or `grep` showed a part, is gone, and so are `co hook beside` and the line that
  named `co code` to who searched for a known name. `co code` and a review print functions whole as before. A table that is still there
  is passed over: take it out, and its entries `plain_code` and `plain_code.callers` out of `unreleased.toml`, once this version serves.
  The folder `~/.cache/co/plain` may be deleted.
- **What the daemon compiles for the index of callers takes less of the disk.** A workspace that does not read, such as one that
  needs a program which is not installed, no longer keeps every version of each package from git: what its own `Cargo.lock` names
  stays. A push that changes nothing that a build reads builds nothing where the commit that it begins from was read.
  Where the disk has less than `programs_need_gb` of `lanes.toml` and 2 GB more, what the builds left goes at once, that of
  requests before that of main branches, and no longer at the next build alone.
- **Small faults in how another vendor's program is started and checked are mended:**
  - The check of a CLI's local service no longer holds the launcher up: a stop during the check ends the CLI at once.
  - What the check of a usage read finds always halts the member, also where the read has ended meanwhile.
  - A look at the ports that runs out of time is taken again, and a warning of `lsof` about something else is no fault.
  - A port that speaks plain HTTP and stays silent on a TLS greeting is asked over plain HTTP in time.
  - The file that clears the CLI's own variables stands before every start, the first read of the usage in a new home too.
  - `co settings check` names a `service` table of a CLI that serves nowhere, by which that CLI does not start.
- **Small faults in how programs start and scripts are read are mended:**
  - `alone` in a repository's row of `build/server.toml` holds on this machine too: two runs here that hold one name, such as a
    port, no longer go side by side, in whichever lane they are. `co run list` names what each holds.
  - `pnpm --filter web test` and other commands behind a program's own options go into the queue as `pnpm test` does, for each
    program with `rest_as_typed`. `by_hand` reads them so too. Another spelling, such as `pnpm run test`, needs its own line in
    `programs`.
  - `past_clone` of `[guard]` is asked of a program with `rest_as_typed` too. `co pnpm --last build` is refused, since `co` is gone
    before that program ends; it dropped `--last` without a word.
  - `co settings check` tells of a `Read` rule whose path the lock can't spell, such as `Read(**/.env)`, and no longer of a name
    that the lock closes wherever it stands.
  - `co code` reads a sum such as `$((1 << 2))` within a `"$(…)"` of a script, and a `case` that begins within a word, as in
    `a=$(case`.
- **The daemon says less that is not so.** One notice names all closed chats that no running chat can call, and no second comes while
  that lasts. A lead hears that nobody took a row once no member is left whose turn is about to end, and of a large row without
  a design after three minutes, with the command that opens it. A call to the one member a row names counts as heard, so the
  end of that turn does not name the row again; an offer whose message did not go out is made again.
- **A check's program ends with the daemon that started it,** also in the next daemon's start, so none runs twice side by side.
- **`co update` looks again at a service that is still starting** before it tells of it, and starts the application in Slack anew
  where the settings beside its program changed.
- **`co costs` answers at once without a daemon,** and tells what the daemon holds in memory before its first eight minutes too.
- **A commit read in its caller's fence no longer starts the compiler cache** that settings above its folder name, which refused it.
- **The tests that macOS alone runs have 15 minutes together.** Past that `co version next --fence-tests` ends them, names those
  that had not ended among the failed ones, and the queue goes on.
- **What these tests start ends with them,** also in a group of its own, and also where `co run out` takes the run out.
- **`co version next --fence-tests` has the daemon run them,** also at a commit that they ran at before, and names the files that
  their result will stand in. Typed in a session of Claude Code it ran them inside it, where those that start a sandbox failed.
- **What the owner has not read at a row is counted in one place, `rows` of `page.mail`.** `page.table` and `page.stream` no longer
  give `unseen` at a row, which counted the answers to comments alone.
- **`co code` answers all that was asked for in one call, whatever its size.** A file comes as its text and no longer as an outline, a
  name of several places with the code of each, a text with each line and each function that holds it, a history with all its commits
  and all lines that each changed. What nobody asked for stays short, and the answer names the command for more: the callers beside a
  name, the other lines that hold it, and the rest of a long block around a text in a file that is no code.
  A mod of Claude Code puts the answer into the conversation as a row of its own: `co hook bring` prints what waits for the reader of a
  call, `co hook brought` notes what a request of the model carried, and `CO_CARRIES`, with the id of the conversation, says that the
  session has such a mod. Without one `co hook post` brings the answer, and of one longer than a call shows where its code stands, else its two ends, with a file that holds all.
  An answer past the room of the conversation names each function with its place and its size, without the code; where that is too huge as well, it is
  an error. So is a review whose change has too many files for a line on each, in place of a command that lists them.
- **Words that a later `--keep` marks leave the intake too.** `co decision add` and `co decision tie` write each line anew that a
  decision on the message cites. Its number stays.
- **A failed read of GitHub counts as no fact against a version.** The next look reads it again. Before, one timeout called every
  reviewer of that commit.
- **The last closed task of a request answers for it.** A review that was called off calls nobody, also where an older task of the
  same request closed otherwise.
- **The design of a row goes by what the row says now.**
  - A `risk` that a security auditor reads gives the open design of the row a seat for one.
  - A part that was designed again shows its own design at its take.
  - The writer of a design has work again while the last word of a reader asks for changes.
  - The daemon sees a task that `closed` in `notes.toml` names without a restart. Whoever takes a large row of such a task, or writes
    one with `co plan`, reads that its design is read by hand.
- **A take that a member types says the lines of the rules at its rows,** as one that the daemon lays does. At a row, a rule with a
  `file` brings that text without its `line`.
- **`co recall <id of a note>` prints that note alone,** also where another one speaks of it.
- **The owner's page tells more exactly who has a piece and what it waits for.**
  - An open blocker lists the requests that it asks about, each with its size, as an item does: `requests` in `page.waits`.
  - The time of an epic is one that it takes at least where it waits for a piece of a paused epic, or for one that rests until the
    owner is asked about a point.
  - The work on a row leaves out what another member wrote for its summary. Hidden work of a member who had the row before counts
    until the next chat got the conversation. A message that nobody had read by then is told, and one that an earlier reader of
    a review read is not.
  - A row that was split names its own parts alone, and a decision names no row that the page holds back.
- **Whoever works on a piece hears that the team lead answers its comment now,** where a press on the page moved it there.

## 0.13.0

**What you have to do**

- **Tell your reviewers that each new finding needs `mend`** in a findings file: `now`, `later` or `leave`. One of a `high` or
  `medium` severity is always `now`. A file with a finding that lacks it is refused, and so is a review that asks for changes and
  leaves nothing open for `now`. No line of a finding's text begins with `Mend:`.
- **Take each key that cargo does not have out of its settings:** a light command, such as `co cargo fmt`, refuses a
  `.cargo/config.toml` of the checkout, of a folder above it or of the sessions' `CARGO_HOME` with a key at the top that `co` does not know, and
  names the file and the key. A later cargo may start a program by it.
- **To put a member in another vendor's program under the lock,** add `[lock.own]` to `build/shell.toml`, run
  `co settings lay --lock` and then `co settings check`. An older version of `co` refuses the table, so take it out before a step
  back.
- **`[[closed]]` in `build/expected.toml` is refused,** as each other key that nobody knows. Take such lines out before the
  update: nothing has asked them since shell commands are judged by the system alone.
- **Take `draft` out of `[waits]` in `times.toml`** before this version serves: no draft of a design has a clock any more, and the
  file is refused with a key that nobody knows. The version before reads the file without it too. Texts of yours that name
  `co pr propose` lose it as well.
- **`co hook write` starts before Claude's file tools alone,** so a command waits for it no more. With the update, put
  `Write|Edit|MultiEdit` in the place of the `matcher` of that hook in `.claude/settings.json`: `co settings check` asks for it.

**What you may add**

- **A team lead closes a task that `co` opened for a coworker's request:** `co step <task> done --note "stopped: <why>"`. A manager
  may too, a member of the task or not. Without a reason it is refused, and the log names who closed it. Every other task is
  closed by its manager, as before.
- **A request whose review was stopped calls nobody any more and gets no new task by itself,** at a later push neither. `co pr theirs` lists it with the task
  that was stopped, and `co pr theirs <link>` has it reviewed again.
- **A check of your own may run longer than two minutes:** `within = "15m"` beside `run` in `build/checks.toml` is how long its
  program has to end, less than its `every`. It starts once what the others found is told, and they wait until it ended. After
  a failure its address hears at once, and it is tried again at its next `every`. A version before this one refuses the key.
- **The owner's page can hand a comment that nobody has read to the team lead** (the word `to_lead`). The lead is asked at once, or
  the managers where nobody leads the task, and whoever takes the row next no longer gets the comment. Where somebody read it
  first, the press changes nothing and says who has it. `page.talk` tells in `to_lead` whether a comment can be handed on.
- **A question of a review may be for findings alone:** `needs = "findings"` in a `[[round]]` of `reviews.toml` has it come after the
  others, and a review that found nothing is not asked it. A version before this one refuses the key.
- **A rule of `triggers.toml` can speak as a chat comes to a row of a repository,** with `when = [{ row =
  "<owner>/<name>" }]`. The chat reads the rule's line behind its take, once in a conversation, and a text that the
  rule names before it. A row is of the repository where its files name it, or where its task has no other. A version
  before this one refuses the table with such a rule.
- **A pull request that only moves the company to another version of `co` may merge with no review:** `unreviewed_versions`
  under `[gate.merge]` of `approvals.toml` names the repositories. It holds for the very commit that the daemon made and
  tried, which changes the pin's two files alone, while the new version is ahead of the old one and every pull request
  merged between them had its reviews. It merges by itself once the checks of the version's commit passed. Where a fact
  fails, also at the merge, or the key is taken out, the reviews are asked as before. A version before this one refuses the key.
- **`co harness cli <member> -- <words>` starts the member's vendor CLI by hand,** such as for its sign-in: with the member's
  home and variables, and under its lock. It is refused while the launcher runs the program, and the launcher waits for its end.
- **A kind of change can go without the rounds of a review:** `skip_rounds = ["<importance>"]` in `reviews.toml` names importances of
  `routing.toml`. A request of which each file has one of them is asked no `[[round]]`. A version before this one refuses the key.
- **The page's answers say how much of each epic is done and how long its longest chain of pieces still takes.**
  `page.tasks` and the epics of `page.stream` have a `chain`: how many open pieces wait for each other, those of other
  epics among them, and the time those take by `times.toml`. It says `at_least` where nobody can tell the time of all
  that the epic waits for, and counts the pieces that never begin, as they wait for each other in a ring. The epics of
  `page.stream` have the `points` of `page.tasks` too, open and done.
- **A decision that was recorded from a copy finds the owner's message behind it:** a manager runs `co decision tie --dry-run`, which
  counts, then `co decision tie --to <new folder>`. It looks in the manager's own conversations for the one message within five
  minutes of the decision, or of its day where no time is known, that holds its words; words of fewer than 16 characters have to be
  all of it. The decisions log gets the link and how many characters the copy lacks, and none of the text. `co decision show`, a take
  and a review then say "found by day and words", and the link opens the copied line.
- **Messages that say more than their copy are kept once a manager has read them:** the folder holds them in parts of some 10,000
  tokens, which its owner's account alone may open. Write `none`, `<task>=<words>` or `wrong message` into an answer and run
  `co decision tie --read <part>`. The decision keeps its id, its rows and its points, and shows the whole message from then on.
  A part may be read again: words marked later are hidden from then on, and what was marked once stays so. A message called wrong
  is not tied again. One that the log keeps already is put to the manager too, since the decision shows it at once. Earlier versions pass over the new lines of the log and warn of each.
- **`co pnpm` and `co npx`** put what `programs` of `build/lanes.toml` names into the queue, `pnpm test` always, and run every
  other command as it is typed. Link `bin/builds/pnpm` and `bin/builds/npx` to the stand-in of cargo, and a bare `pnpm test`
  waits its turn. For a Playwright that pnpm starts, name `pnpm exec playwright test` in `programs`.
  - Any other command, such as `npm test`, gets into the queue by `co run add` alone.
  - `rest_as_typed = true` in a row of `[start]` does the same for a program of your own.
- **The version before refuses a file with `rest_as_typed`:** write it once this one serves.
- **The page's answers give the size of each pull request beside its link,** the files it changes and the lines it adds and removes, as `size`: in the list of what waits for the owner, under a new `requests`, in a task's open requests and in the list of merges. It is GitHub's own count at the newest head, and is left out where GitHub has not told it yet.
- **The owner's page can show the work on a piece as it goes on** (`page.work`): of a row, or of a review by its change and
  its reader. The answer says who has the piece, whether their chat runs its conversation or it rests, and since when. Its
  lines are what the member was asked, what they write, what each command is for, and which files they read and change. What
  tools print, what files hold, the text of commands and the member's thoughts are in no answer.
  - It is shown only while the conversation was begun for that one piece. Otherwise the answer says why not: a lead's, one of
    several pieces, hidden work, a member of another program, or a conversation that is gone.
  - `page.review` stays for the page of before and is answered by the same code. So a review that was taken into a
    conversation with other work is no longer shown, nor is one in a chat that never changes its conversation.

**Changed**

- **Whoever began a review while the request was a draft hears that it is ready,** where the message went to the author of the
  request before.
- **`co code` prints the whole block around a line where it used to end early without a word:** an SQL function with a blank
  line in its body, a Terraform resource with a `<<EOF` text at the left edge, and likewise a multi-line text in a script, a
  shell loop's `done`, a `case` whose patterns stand as deep as it does, a quote within `"$(…)"`, a `where` in Rust, an `except*`
  in Python, a pattern with a quote in a template's `${…}` and a fenced part of a page. Where nothing closes what a block opens,
  the answer says that it may be cut.
- **A run in one folder of a repository** is no longer told to compile packages anew because the same command ran in another
  folder of it.
- **`co pr link` reminds the author of a change of co's own code that has no note in `changes/`.** It refuses nothing.
- **A closed chat is called only through one whose plugin says that it can:** some plugins took a call and dropped it, and
  nothing told them apart. A chat keeps the plugin that it started with, and one from before `inbox-push` 0.6.0 does not say
  it: none goes through such a chat any more, those on 0.5 included, which passed calls on, until `/reload-plugins` is typed
  there. It costs no call, and the managers read in which chat to type it. Calls that were counted before come back once.
- **After the app was away, a closed chat is started through one that the app hears:** a chat whose call last started another
  one is asked first, and once that call is lost, the one in which a person typed last. A chat whose calls were all lost
  before gets them back then, once. Where a call was lost through every chat that runs, one is made in place of three, and
  the managers read how many run and what mends it.
- **A finished clone stays while any repository beside the members' folders borrows its objects,** also one in a folder that
  `clones` of `disk.toml` does not name. Before, such a clone went, and git in its borrower missed objects. Beside a folder
  of `clones` at the home's own top nothing is looked for.
- **A coworker's request is reviewed in a conversation of its own for each role,** and read again in that same one, however long
  after and whoever reads. A coworker is somebody outside the staff whom GitHub names one of the repository's own people. Their
  requests shared a conversation with other work before, and a re-review began anew once the cache was gone.
- **Their new words stand at the start of a re-review,** before the change. A verdict on such a request answers each word that
  speaks to a finding of the reviewer's role. In a long thread the newest is printed, and `co pr words <link>` prints older ones.
- **What we find goes to the author as one comment that a team lead sends:** `co pr reply <link>` writes the draft with the findings
  and the answers, and `co pr reply <link> --send` posts it once. The lead of the task is asked once a round is over, or a word of
  theirs waits, and again for a finding that they pushed for and that its reviewer found not mended. After a merge the comment says what is for a next change. Nobody who linked the request is told to push.
- **A finding on such a request says `goes_out`:** `yes`, `money`, `keys` or `design`. A verdict without it is refused, and so is
  a `changes` without findings. All but `yes` stays out of the draft, and a comment that tells of it is not sent.
- **`[[kept_back]]` in `reviews.toml` keeps findings on files back** until the entry is taken out: `repo`, `paths`, `decision`.
- **A company without an App** gets the same draft: its lead posts the comment by hand and names its link as `posted`.
- **What the owner writes on such a request** goes to the team lead, as does a review without words.
- **The approval on GitHub and the merge wait** until the author was sent all of it.
- **A large row is offered as soon as its design leaves it one piece,** and one that names a member calls them then. Before, it counted as
  free while its design was open, so its merge told nobody. While the design is open, its lead no longer hears that no member can take
  the row.
- **The application in Slack reads the files inside a forwarded e-mail,** such as its PDF: it asks Slack where each lies, with
  the right to read files that it has. Before, it said of each that Slack does not offer it for download. Where Slack refuses
  one, the answer says so. Restart the daemon before the application: an earlier one can't read a task or a question with such
  a file.
- **A new task's plan takes rows at once:** the plan that a task begins with counts as written by `co`, and `co plan` records the
  text it is handed also where the file reads so already. Before, the daemon wrote no row into such a plan.
- **A plan that refuses the rows of open findings twice is told to the lead of its task,** not to the manager after an hour.
- **Whoever reads a change judges its author's answers** where the change needs no review of the role that does it else. Before,
  its merge waited for a judgement that nobody was asked for.
- **A request that waits for an answer or for its judgement names whose move it is,** and a merge line that its reader parked
  until the merge is told to a lead again once only the merge is missing.
- **The application in Slack reads an e-mail that was forwarded into a channel,** when it is asked in the e-mail's thread: its
  sender, its subject and its text as Slack lists them, and the files inside it. The team gets it as a quote of somebody else,
  which `co slack thread` prints. A file that is not read says whether Slack does not offer it, its download failed or it came
  in another size.
- **A member whose program has a `HOME` of its own adds its runs to the one queue of the machine, by its rules.** `co run`,
  `co cargo` and `co forge` looked for the queue, the toolchains and the work folders below that `HOME`, and refused each run of
  cargo with "the Rust toolchain is not on this machine". They go by the home that the user database records, and so does the
  format of a commit. A run from the work folder of a member in another vendor's program goes to the other machine alone,
  whatever `HOME` says.
- **Each start of a vendor's program stands in the member's work folder,** the read of its usage and of its sign-in too. They
  started in the company's checkout, whose folders the program then read its settings from.
- **A launcher writes the card, the settings and the skills of its member through no link, and keeps Codex's home through none.**
  Where one stands in the place of such a file or folder, or of a folder above it up to the launcher's own, the member is halted
  and its managers are told which path it is.
- **A lead is asked of their own finished folders alone:** the letter about a worker's folder no longer goes to a lead, who can't
  judge it. `co disk --finished` lists such a folder at each round, those too that a lead was asked of before.
- **`co code <name>` tells the other lines that hold the name too:** those of a README, a manifest, a comment or a string. They
  stand behind the code and its calls, with their count and the first ones, whole words and files that are no code first.
- **`co code --text <name>` looks for a name as a text:** every line that holds it, and not its callers.
- **A request that a person opens gets a review task by itself,** whether or not it asks anybody: `[theirs]` in `reviews.toml` names
  the `organisations` on GitHub and `since`, the moment from which on. The owner's own requests count, a bot's do not, and a draft
  waits until it is ready. A stranger's request makes none, nor does one that merged before the program heard of it. One that somebody
  holds gets its task once the hold ends. One that closed and was opened again is reviewed anew at its new commit.
  Without the table nothing changes.
- **`co pr theirs` lists the open requests of people that no task reviews,** each with why, and `co pr theirs <link>` lets one in, for
  a team lead or the manager.
- **A coworker's request that merges or closes is reviewed to its end:** its seats stay open, its author still gets what was found, and
  only then its task goes on and closes. Before, a merge closed the seats that nobody had taken.
- **Whoever goes on with a request that was sent back reads where its author's work stands:** the branch, the commit, the clone,
  and how much there is not committed. `co take` names it, also beside a summary.
- **`co recall` finds each live note, also one that no event brings, and no note opens an answer:** the owner's decisions
  come first, and behind them each note that fits stands as one line, its id and its first sentence. `co recall N-0001` prints
  that note whole and nothing else. `--limit` counts the records alone.
- **`co settings check` tells of each `Read` rule of `permissions.deny` whose path no place of the lock covers.** Commands
  read such a path. It is no fault: a program that a command starts may need it.
- **A main branch that was renamed is read by its new name at the next look,** also while the open requests are not known, as
  after a start of the daemon. The copy kept the old name, whose last commit passed for the newest one for up to an hour.
- **A review names the daemon's copy also at a long file that goes,** so that the command which prints its lines runs in any
  folder.
- **What a call says beside the form of a review stays until the verdict:** `--checks`, `--critical`, `--met` and `--clone` of an
  earlier call go into the form, and the question of the next round names them. A later word on the same decision takes the place
  of the earlier one, and what the call of a refused verdict said is not kept.
- **An approve in one call after a push that changed no file says what its reviewer was given.** After any other push the change is
  read first, and the refusal names the command that prints it.
- **An open row that only a member of another vendor's program may begin calls that member,** once for each time it opens: such a
  member starts on a message alone, and a row with `only <name>` woke nobody. The call names the command that takes the row and
  the messages that wait there. It waits while the member is off, at rest, in a turn or has a row or a review in work, and
  while its launcher is down; of several rows one calls at a time. Where the take would refuse that member, the row's lead
  hears why instead, and the row calls once that is mended. A row without its `feature`, where that is asked, is asked of its
  lead first.
- **An open row that names one member alone calls that member in Claude Code too,** once for each time it opens and one row at a time. Before,
  the word lay at the row, where nobody read it. A member in a turn, with a piece in work, at rest, off or stopped by a person is not
  called.
- **A free row waits for the end of a turn:** a member whom `next_piece` in `routing.toml` names, and who is in a turn, hears of it as that
  turn ends. Before, the offer came in the middle of the turn and counted as heard, so the row was never offered to that member
  again. A free row whose takers are all at work is offered once one of them rests, where it was offered to nobody.
- **`co run add --commit <id> --mac <reason>` starts in every repository:** each such run goes over a copy of its commit, with no
  line in `lanes.toml`. What `made` of `server.toml` says for the repository, such as its packages, is made in that copy first.
  No package runs a script of its own there, and where something is made the run has a home folder of its own. A `made` line
  now has to work on your own machine too.
- **A commit that no copy can hold is refused with what to do instead:** one with submodules, or of a clone whose `origin` names
  no repository.
- **A line at the top level of a script brings its statement,** not the whole file: `co code`, the code that a hook adds behind a
  plain read or search, and the text beside a review cut JavaScript and TypeScript at the import, constant, type or call that
  holds the line. Of a long one, as a file of tests or a table, the largest part up to about 150 lines stands, and never a part of a function.
- **A long constant stands as far as it is near the line that was asked for.** `co code <name>` prints it whole.
- **What stands around a line of a script is chosen before the next line is read,** so the work of `co code` and of the text beside a
  review has a bound.
- **A member in another vendor's program can start under the members' lock, with its own sign-in alone open in it.** The table
  `[lock.own]` of `build/shell.toml` says who does, and what such a member writes, where its program keeps its settings and
  which files are its sign-in. Its program alone reads and writes the sign-in and writes the settings; the commands that it
  starts do neither. Each start goes this way: a turn, the status of a sign-in and a read of the plan's usage. The table holds from
  the first `co settings lay --lock` on: before that the member starts without a lock, and `co settings check` tells of it. Where
  a part of the lock is missing after that, the member is halted and its managers are told which command lays it.
- **Antigravity's member runs commands alone.** Its tools for files are off, since they run in the program itself, and its
  sign-in is kept in a file by a variable that `co` sets. Its next turn begins a new conversation.
- **A launcher ends a status or a read of the usage that a former one left, as it does with a turn.**
- **A commit of `co` that changes tests or workflows alone brings no version:** the next one that changes more brings it along, and
  `next.log` names the commit that was passed over.
- **A coworker is told that a finding is no longer asked for,** also where another one at the same place stays with us. Before, `co`
  refused the comment.
- **The ask about a coworker's request names apart the findings of which nobody said whether they go out.** They stand in the draft
  and wait for the lead's `yes`; the ask said that no draft holds them.
- **The name of a file inside an e-mail stands with the words of that e-mail.** The manager gets it only where `manager_reads` in
  `slack.toml` is `everybody`. Before, an e-mail earlier in a thread brought it along with the words of whoever forwarded it.
- **The answer to a question lies at the research that its asker answers beside other work.** It went to a row of the asker's before,
  where another conversation read it.
- **The word that a rest is over goes to the member's row** where another member has taken on its research meanwhile.
- **`co next` names a question to who asked it** where no other member of the role can come, as `co free` and `co take` do. A member
  whose conversation is not known counts for none of them.
- **`co code` finds a function by its bare name where its contract has several of that name,** and a name that begins with `crate::`
  or with the folder of its package, such as `gate_keeper::` for `crates/gate-keeper`.
- **A verdict with `--last` leaves the turn open where other reviewers ask for a change,** so that its writer can answer whether it
  stands.
- **Who is told that every review of a branch is in reads who merges it:** the roles of the merge gate, a manager alone, or the
  owner first, as the merge itself decides.
- **A message about something that fails quotes the last lines of the error,** which say why, and the one about its end no longer
  names a watch as one that tells no alarm.
- **Who heard the alarm of a watch hears its change and its end too:** with several leads, those went to whichever was free,
  while the first went on with a fault that was over.
- **An answer of `co code` that is longer than the session shows of any call keeps no later one back.** Its two ends come
  behind the call, around the path of a file that holds all of it, and the answers after it follow.
- **`co update` says that a service did not restart only where it did not:** when `launchctl` runs out of its time, `co` looks
  at the process that launchd runs for the service, and tells what is still wrong with it. `launchctl` has a minute now, not
  30 seconds.
- **The application in Slack restarts only for a new version or a change of what it goes by:** its sandbox keeps it from
  noting that, so each update started it anew. `co update` notes it now, the sandbox's own file included, before it starts
  the application.
- **An alarm of a watch that nobody read goes to a lead at work:** where the lead who heard the alarm before it is off since,
  another lead hears it. Before, the managers got it in that lead's place.
- **`co daemon --rehearse`** ends with the process that started it, also where that was killed.
- **The build of a version on your own machine** keeps nothing of our packages that earlier versions compiled.
- **`co code --at <commit>` lists a folder that is typed without a `/` at its end:** it used to print git's own bytes of the
  folder, as if it were a file. `--history <name>` says where the name is a folder too, and which command tells that one's
  history.
- **`co code` takes a short id, a path to leave out and quotation marks.** `--at <owner>/<name>@<short id>` reads a commit that the
  daemon's copy lacks too: GitHub tells its full id. `--in ':!docs'` leaves out what git leaves out by it, for `--history` too.
  A text in quotation marks that stands nowhere is looked for once more without them, and the answer says so.
- **`co code --at <owner>/<name>@<branch>` reads the newest commit of a branch or a tag** in any folder, as its help said.
- **A comment of the owner's about a row goes to whoever works on it,** or waits there for whoever takes it next. The team lead and the
  managers read along. About a whole task its team lead is asked, and a manager may answer too. The first answer is the only one.
  One that is open when its row ends goes to the team lead. `page.talk` tells in `goes_to` who reads a comment, and the browser
  that each was written in.
- **Each start of Codex has the switches of its turns,** one by hand too, and looks for no settings above the member's work
  folder. Its sign-in is now `co harness cli <member> -- login --device-auth`, without a switch to copy.
- **`co settings lay --lock` and `co settings check` refuse a program of `build/harness.toml` that a command could replace:**
  with `[lock.own]` it, each link on the way to it and its end have to lie in a path of `kept`, and in none of `writes`. Without
  that table neither looks at the programs.
- **Each finding of a review says what becomes of it:** `mend` is `now`, `later` or `leave`. `now` stops the merge, a small one
  too, and one of a high or medium severity is always `now`. A review that asks for changes names one for `now`. `later` goes
  into one row a day for each repository, written once the oldest waited a day, into the task that `later` of
  `reviews.toml` names. `leave` makes no row.
- **`co findings known` lists the known issues that merged requests left,** and what waits for a row, with `--since` a day.
  `--weeks` counts the findings of each kind and how many are mended. `--row` has a team lead write those that wait at once.
- **A review can be asked in rounds:** `co verdict <link>` answers with the next `[[round]]` of `reviews.toml`, and
  `co verdict <link> --round <n>` hands in its answer. The last round records the verdict.
- **A request of a person that was held as it opened makes its review task once the hold ends.** It waited for a push of its author
  or the daemon's next start.
- **An answer by `--met` that a round of a review keeps goes once another call recorded answers,** also where the verdict of that
  call was refused. The number names another miss from then on, so `co` asks again.
- **An e-mail forwarded into Slack is named beside its own words alone,** not beside those of whoever forwarded it: its sender
  chose the name.
- **The first lines of a `co code` answer come again where the cut of a long one took a part of them.** They say what the index did
  not read.
- **An alarm of a watch goes on without a lead who heard it and is off since:** another lead hears its changes and its end, or
  the managers do, once each. Before, the managers got them in that lead's place, twice where no other lead was there.
- **What the daemon compiled of a dependency from git** goes once the repository names another commit of it, and that commit's
  checkout too. Before, each commit stayed beside the next, and a repository that moves such a dependency often filled the disk.
- **One architect writes the design of a large or risky row, and three others read it to prove it wrong** before anybody writes
  code: another architect, a developer, and a security auditor or the role that `--role` names for the other program. Nobody
  hands in a draft of their own any more, and `co pr propose` is gone. The author of a design gets no seat on it, in another
  conversation neither.
- **A row of 8 points says in its cell `risk` what it touches:** money, keys, sign-in, private data, shared format, or `none`.
  `co plan` asks for it once, where the row is new or gets that number. One that touches any is designed first, as one of 13 points
  is. A row that somebody took is asked nothing.
- **`co plan row` opens the design by itself** where the row needs one. `--without <member>`, there and at `co pr design`, leaves
  somebody out of writing and of reading it.
- **A merged design without a `rows.md` frees its row** at the points it has, whole to one developer. Before, a lead had to
  lower them by hand.
- **A task whose texts stay with its members gets no design by `co`:** its large rows are free, and `co plan row` tells the lead to
  have a design read by hand.
- **`co msg send <link of a design>` reaches everybody on it,** and names whom it did not reach.
- **`co code` answers the looks at code that needed git by hand.** It prints the whole block around a line of a file that is no
  code: a Terraform resource, a workflow's job, an SQL statement, a table of a TOML file, a paragraph. A folder is listed with
  its files and their sizes. `--history <what>` tells which commits changed a name, a file, a folder or a text, with the lines
  they changed there.
- **A file of code up to 400 lines comes whole,** and a longer one as its outline, with the command that prints its text.
- **A repository without an index is read too,** by git alone: its files, folders, texts, blocks and histories.
- **`--at` takes the beginning of a commit's id,** also behind `<owner>/<name>@`; of several commits that begin so it names each.
- **A text that no line holds as it is written** is looked for once more, in other letters and as a pattern. One question without
  an answer no longer ends the call.
- **A review names `co code` for each file that it leaves out,** in place of `git show`.
- **Where rows were edited past `co plan`, it names them in each refusal of what a plan says:** also in the question on the
  split, the one on what two rows share, the refusal to give a piece to a member at work, and that of a table out of shape.
- **A `co verdict` that is refused after its answers by `--met` were recorded says so.** Said again, they would count for other
  misses.
- **A message or an e-mail in Slack is quoted with ten file names at most, and says how many more it has,** so one with many
  files no longer pushes what was said before out of what the team reads.
- **`co plan` judges an edit that was made past it.** Where `plan.md` reads otherwise than `co plan` last wrote it, each check of the
  next write compares with that earlier text: a row typed done by hand is refused, a row opened again by hand stands in the log, and each
  owner of a new row gets its brief. A refusal names the rows that were edited so. The command prints what changed since, and names the rows that it took over.
- **A request that waits for the owner's answer about a point calls nobody.** `co pr state` says so. Its author is called for what else they
  owe there, and within ten minutes after the owner said no, or the question was taken back.
- **A lead reads how many answers of an author wait for a role's judgement,** where that role approved already and nobody was called.
  Before, the ask said that the request lacks its review.
- **A finding that its author heard of off the request, and that its reviewer then withdraws, reaches the team lead,** by its role, number and
  place.
- **What reviews leave for later makes one row a day for each repository.** It takes all that waits once the oldest
  waited a day, since its merge or a later review, and its points go by how many places it mends. `co findings known --row` still
  writes it at once, and waits up to two minutes for GitHub.
- **What several reviewers of a request say of one place is one point of that row,** with each one's words and name.
  `co findings known` lists such a place once.
- **What a finished row held does not come back** when another reviewer of the same request said the same of that place: the next
  row says which it left out. Another finding of the place does come, and names the finished row. A point whose line changed since
  its review says so.
- **`co pr theirs` answers a manager** who holds the role in a task alone.
- **`co code` prints one line, and the hook behind the call puts its answer into the conversation,** so no `| head`, `| tail`
  or `>` of the line cuts it. It goes to whoever ran the line, a subagent too. One without room comes with the next command
  that goes through. The answer is printed as before with `--whole`, in a script, and in a session without the hooks. What it
  begins with, such as the code that the index did not read, stands once for each commit.
- **The daemon repeats less work while nothing changes:** the folders that runs compiled for ended requests are looked for once for all
  repositories, and no run is read where none is to go; the runs since a moment are found without a look through the
  whole folder of runs; and the asks that a write can end are compared only with the writes on
  what they wait for.
- **A change is not blamed for a folder that git ignores and that the commit before it lacked too.** The index of that commit is no longer read
  to tell so.
- **The managers hear each change of a watch's alarm once** while nobody else can read it, since nobody has its role, or all of
  it rest or are off. They got it twice before, as an alarm and as a notice.
- **A decision keeps the owner's whole message, and whoever builds, designs or reviews a row reads it:** `co decision add
  --message "<a few words of it, or its id>"` finds the one message in the manager's own conversation and keeps it in the
  decisions log, whole and unchanged from then on. `--on "<text>"` or `--item <n>` keeps the question that it answers. A take, a
  hand-in and a review print each message once in a conversation: the question, the message, the part that the row answers
  between ⟪ and ⟫, what of it is over, and then the summaries. A later one prints the part to answer again and names the rest by
  its decisions. The list of summaries that a take and a design's call printed
  is gone.
- **A manager reads a message before every member can:** where it holds more than the words named, `co decision add` prints it
  and asks for `--keep "<task>=<words>"`, the words that stay with that task's members, or `--keep none`; so it does where its id
  names it. It refuses a text that names such a task outside of the kept words, and a decision whose own words hold some of
  them. Words marked by a later
  decision leave every text of an earlier one: recall, the list, the page of a task. A feature answers no marked and no pasted
  words. A message that a closed task has recorded gives another task's intake the named words alone. A credential is cut out of the message, the question and the line of the
  intake.
- **`co decision show` says how sure it is that the owner typed the words:** typed in the manager's chat, typed on the page, or
  not proven; and whether the conversation says the same today.
- **The page opens at one message:** `page.talk` takes `said`, the id of a message or of a word, and answers the part around
  it.
- **After a restart of the daemon the page is there sooner.** Four threads check and parse the message log beside each other,
  and one folds it in the order logged as before; each line's chain is still checked. While the log is opened, the first ask
  of `page.stream` already has git tell when the plans' lines were written.
- **The daemon asks GitHub less about open pull requests:** one question for the open requests of all repositories of an account,
  one look for the events of one push or merge, and none for a label or another text, unless it names another head, base or
  draft state than the one known.
- **The tests for macOS alone that give way are told:** where the build of a version goes first, the daemon tries them again
  after ten minutes, and a team lead hears of it once they gave way for three hours.
- **The compiler of the next version stays:** the program before it removes no compiler while a kept version names one that it
  does not know.
- **A launcher that launchd still has is unloaded first:** the commands for a person name `launchctl bootout` before
  `launchctl bootstrap`.
- **An answer by `--met` that a round of a review keeps goes once its reviewer gives a verdict elsewhere.** The number names another
  miss from then on, so `co` asks again.
- **A `co verdict <link> approve` that is refused once its form is whole keeps its answers there, and none of its `--checks` and
  `--critical`,** as its message says. While the form still lacks something, it keeps them too.
- **A finding that its author heard of off the request is asked for again** where its reviewer finds it not mended. The team lead
  gets its role, number and place, and its words stand in no draft. Neither do those of one marked `money`, `keys` or `design`
  whose author read of it in a comment.
- **A file inside an e-mail forwarded into Slack is told as one:** to its asker, and to the manager, who gets it only where
  `manager_reads` in `slack.toml` is `everybody`. For an assistant `co slack thread <S-…>` lists each file and its place. Restart the
  daemon before the application: an earlier one can't read a task or a question with such a file.

## 0.12.0

**What you have to do**

- **`co hook write` reads no command any more:** the system's lock closes files to a member's commands, by `[lock]` in
  `build/shell.toml`, and the stand-ins of `cargo`, `forge` and `playwright` queue builds. Before the update, lay the lock
  for all who shall not read a closed file, and take `closed`, `refuse_crashed` and `[instead]` out of `build/shell.toml`:
  `co` refuses a file that still holds them. Go through the `Read` rules of `permissions.deny` too: from now on they hold
  Claude's own tools alone, so name in `places` of `[lock]` each path that no command shall read. And put
  `mcp__terminal__run_in_terminal` into `permissions.deny`: the app's terminal runs a line outside the lock. After the update,
  take the entries of `closed` and `refuse_crashed` out of `build/unreleased.toml`.
- **`[[closed]]` in `build/expected.toml` is asked by nobody.** It may stay until the update, and goes after it.
- **The hourly walk for closed places at any depth goes by the lock's `places`,** not by `.claude/settings.json`.
- **The hook refuses Claude's file tools alone in its own memory folders:** a command that writes there runs, unless the
  lock keeps the folder.
- **Name the constant that says what an entry point is called:** where your `callers.toml` has an `[[entry]]` with a `trait`
  whose types tell their name in a constant, add it, as `name = "NAME"`. Without it such an entry point is called by its type.
- **Tell your reviewers the new form of a findings file.** Each finding says its `severity`, `high`, `medium` or `low`. A component
  that holds names in `shown` the `path:line` that shows it. An earlier finding that stays open needs no `again`: it stays open by
  itself. One from before this version says no severity: write it as a finding again, at the same file. `wrong` takes the place of `decided`.
- **`co pr hold` stops the merge alone, and the reviews go on.** Add `--finding` where the hold stands for a finding of
  your own, or `--for <member or message>` for another's: then the request's seats close until the hold ends. Name the
  flag in the texts that tell your members to hold a request for a finding. A hold that stands already stops the merge
  alone too. Where nobody may review meanwhile, set it again before the update with `--for` and another member, such as
  the manager: a `--for` that names its own caller counts only after it. Set a hold for a finding of your own again with
  `--finding` right after the update.
- **From this version on, unpushed work and hidden branches of your public repositories go to `machine` too.** `repositories`,
  `unpushed` and `guarded` under `[leaves]` of `lanes.toml` are gone. Where something has to stay
  on this machine, take the line `machine` out before the update, and write it back with the list `here`.
- **Name in `here` the repositories whose runs stay on this machine.** The runs of every other one go to `machine`, those of a
  private one too. One with a key in its files, those of its `main` and its submodules too, runs here. Without the line private repositories stay here. `--public` and GitHub's machines still take no private
  repository, no branch of `unseen` and no commit without a branch.
- **Give each `co msg send` in your own texts and scripts** `--ask`, `--notice`, `--re` or one of `--verdict`, `--link`, `--take`
  and `--end`: one without is refused. `co settings check` does not look for them.
- **A row is done at the merge of its last request, and nobody is asked to look whether it works.** `co look take`,
  `co look works`, `co look waits` and `co look again` are gone, with the list that `co look` printed: take them out of your
  members' texts. A look that an older version opened holds nothing up.
- **`co look fails <task> <row> "<what you saw>"` is for any member and any done row:** the row is free again, before all
  others, with what was seen for whoever takes it.
- **A new row needs no step `live:`.** What only time shows is a reminder: `co remind add <date> "<what to see>"`.
- **`beside` in `lanes.toml` is gone.** Take the line out, or the file does not read, and name those runs in `push`.
- **Give the user of the runs on your build server a systemd manager of its own:** install
  `dbus-user-session` and call `loginctl enable-linger dev`. A run that takes more than 40 % of the machine's memory then ends
  alone; before, all runs shared one limit, and one could end another. Without the manager each run is refused, with the reason.
- **End the server of the compiler's cache once,** when no build runs on this machine: `SCCACHE_SERVER_PORT=<port> sccache
  --stop-server`, with the port that `[copies]` of `lanes.toml` names. It keeps the lower priority of the run that started
  it, and the next run starts a new one. On macOS `ps -o pri= -p $(lsof -nP -ti tcp:<port> -sTCP:LISTEN)` then prints 31,
  not 20.
- **Every open pull request calls its reviewers from the moment in `reviewers_called` on**, one that was linked before it
  too. Until now such a request had no open seat for good. Seats open for these older requests with the update: look at
  their list first, and hold with `co pr hold <PR> --reason "<why>" --for <member>` each one that nobody is to review yet.
- **Set the build server up anew before you take this version:** `server/README.md` says how. It is a plain machine with a folder for
  each branch, which stays with all that was built in it, and without images, recipes or virtual machines. Put its key as `run-key`
  beside `address` and `known_hosts` in the folder that `machine` names. A run starts on this machine where the server does not answer.
- **`programs` and `pins` of `[leaves]` in `lanes.toml` are gone.** Each command that the queue starts goes to
  the other machine, with every word as it is: names with spaces, `|`, `*` and `$` too. New packages and moved submodules go as well.
  What the command writes into the folder stays there and only its text comes back, so give `--mac <reason>` where you need the
  files. A word that names a place on this machine, as `/opt/tool` or `../other`, keeps the run here.
- **Nothing of a stranger's request is compiled or run by itself.** Its commits are not queued,
  open or closed, nor work on top of them. The manager alone starts a run, with `--server "<why>"`, once the owner lets
  it. The daemon builds no index of such a head, nor of a request that no open task links: the lints that read text go on, and
  what they say names that the compiler's lints did not look. A team lead lets that pass by `co pr pass`.
- **Name in `for` of `exchange.toml` whose chats go on with their next piece in the conversation of that piece,** and give the
  file what a new conversation begins as: `co init` lays both. `fresh_start` of `routing.toml` says nothing any more. A chat
  that `for` does not name keeps one conversation for all its work, and nobody empties it. `[leads]` of `fresh.toml` alone says
  when a team lead's long conversation ends.
- **Take `fresh_start` out of `routing.toml` and `alone` out of `limits.toml` for the update:** this version refuses them.
- **Move `fresh.toml` out of the way for the update, and put it back without `for`, `after` and `latest`:** earlier versions
  refuse the file without them, and this one with them. Without the file nothing is summed up and no lead's conversation ends.
- **Take the table `[leaves]` out of `lanes.toml` for the update, and write it back without `programs`, `repositories`,
  `unpushed`, `guarded` and `pins`:** earlier versions refuse it without the first two, and this one with any of them. Without
  the table every run stays on this machine.
- **Take `stuck` out of `[waits]` in your `times.toml` before you take this version:** the file does not read with it any more.
- **Where `fresh.toml` has `[rest]`, give it `summed_before` too:** by that alone an idle chat with unfinished work is asked for
  a summary.
- **Take `main`, `beside` and `short` out of `[copies.room]` in `lanes.toml` before this version serves:** it refuses the
  file while one stands there. No run empties its own build output any more, and none goes for want of room, nor does what
  `co`'s versions are built from. Set `least_gb` there: with fewer GB free no run starts, and it says so.
- **Where `kept` of `[lock]` names each copy of a commit's run, add `copies/kept-commit`** beside the queue's folder, and
  lay the lock with `co settings lay --lock`. A line that ends with `copies/*-commit` holds it already.
- **Every project of Rust is compiled by version 1.101.0,** whatever toolchain it names. Each main branch and each open request is read anew once.
- **On a machine that is no Mac with Apple's chip, install it** before the update, where the daemon runs:
  `rustup toolchain install 1.101.0 --profile minimal`. Without it no request gets the lints of Rust.
- **Before this version serves, make your build server ready to read commits for the lints:** bring
  there the programs that "Setting it up" in `server/README.md` names. Without them no push of a repository that leaves gets an
  answer from Clippy or the lints.
- **Name in `here` under `[leaves]` in `lanes.toml` each repository whose build reads a folder of `[reads]` in `compiles.toml`:**
  the server gets none of these folders, so such a build fails there.
- **Leave `/usr/local/bin/build-run` on your build server until the version after this one:** the `co` before this version calls it,
  also when you go back to that. This version calls it no more.
- **Give the application the right `files:read`** at https://api.slack.com/apps, under OAuth & Permissions, and install it to the
  workspace again. Where Slack then shows another `xoxb-` token, type it in with `co slack key`. Without the right the application
  says that a file did not load.
- **Restart the daemon before the application:** a daemon of an earlier version refuses a task or a question that has files.
- **From 0.11.0 or an earlier version, take this one by `co update`, not by `co version`:** the trial of `co version` there
  starts `co msg ring`, which is gone, and refuses this version; `co update` runs no trial. Where `build/co/Cargo.toml` names
  your version, name this one there, merge that and run `bin/co update`. Without that file, download the program from its
  release and take the steps by hand that README.md names under "A newer version". Then run `bin/co update`: it starts the
  daemon and the other jobs anew, which run the old program until then. A state of `main` whose trial asks a daemon to ring
  takes this one by `co version` too.
- **While a ringer of the version before still ends, the daemon waits for its lock** and rings within seconds after. The managers
  hear of it where that takes more than a minute.
- **Keep the new folder of the acts' locks from your members' commands before you take this version:** where `kept` of
  `[lock]` in your `shell.toml` names the daemon's folder, add `~/.local/state/co/acts`, and lay the lock with
  `co settings lay --lock`. The locks lay in the daemon's folder until now.
- **Unload launchd's job for `co msg ring` once this version serves, and take its files away:** `launchctl bootout
  gui/$(id -u)/<prefix>.ring`, then `<prefix>.ring.plist` in `~/Library/LaunchAgents` and `.co-settings-ring` in your
  checkout's `bin`, which no update removes. The command is gone: a job with `KeepAlive` starts it in vain again and again,
  and logs each refusal, until it is unloaded.
- **After a way back to the version before, a seat may stand open once more** whose reader took it in the last moments of this
  version: they take it again.
- **The action `xgreenx/co/trial` needs no Python any more. It builds its program with `cargo`,** which has to stand on the machine
  with `rustup`, as it does on GitHub's own. The first of its two steps takes about a minute longer for that. Name the new commit in
  your workflow only where that is so.

**What you may add**

- **`co take` names the ready request to begin a branch on top of,** where it changes functions of the row's files, with the
  commands that begin the branch and open its request onto that one's: under the same `conflicts_ahead` of `runs.toml`, and
  only where requests don't merge by rebase. It names a request of the company's own that goes into the default branch.
- **A chat can go on with its next row in that row's own conversation.** `exchange.toml` names the members and what a new
  conversation begins as. Their chat then keeps the name of its conversation: the content of the one before goes to the
  store of conversations, where whoever takes that row next finds it, and the content of the next one takes its place. A
  chat stays as it is while a turn or a command other than `co msg wait` runs in it, for ten minutes after a person typed
  there, and while a person's stop stands. Without the file nothing changes.
- **A review goes on in its own conversation too.** With the switch on, `co pr take` ends the turn, and the reader goes on in
  the conversation of that review, or in a new one where it has none. Who wrote a part of the request is then called for the
  seat like any other member of the role, and reviews in a conversation that knows nothing but the review.
- **A row that you have still brings its conversation back:** `co take` of it again, while your chat runs the conversation of
  another one, ends the turn and goes on in its own.
- **A row's conversation is that of who took it last:** one that another member ran before is not kept for it, and a line that
  tells what a conversation knows is taken from that conversation alone, for rows that its member took last. A conversation in
  the folder of another chat stays there.
- **A conversation that knows a row is kept as that row's,** also where it began with a review: two members who reviewed one
  request each find their own again.
- **A member who is woken without a window works in the folder of its own chat,** also in a conversation that another member
  began.
- **A person's stop ends with the conversation it was given in:** one from before the daemon laid the conversation in the
  chat holds it no more.
- **`co usage` tells two conversations under one name apart:** another file there is another transcript, also where it is longer.
  One that no chat holds is counted once, and what a note rests on is found in it.
- **`co action` prints which conversations know a row or a review:** where each lies, since when, how many tokens it holds and
  until when the cache keeps it. A take writes it down. `co action T-0001/Menu` names a row, and a request with the role behind
  a `#` its review: `https://github.com/acme/shop/pull/7#developer`. `--all` prints every one that is not over.
- **A member hears which command keeps its chat from its next piece.** A chat that changes its conversation waits while a
  command runs in its background. `co take`, `co pr take` and the end of the turn name each one now, with the id that
  `TaskStop` ends it by. A Monitor that runs a command keeps the chat too, and so does a command from before the last `/clear`.
- **The manager hears of a chat that runs on another model or effort than its role's,** once its calls did so for 15 minutes:
  which chat, since when, how many calls, and what stood right before, a refusal of the safeguards or a start of the session.
  The model is `wake` of `[claude.models]` in `company.toml`, the effort the role's in `roles.toml`: a change made by hand in
  one chat doesn't last, so make it there.
- **`co staff list --json` says in the caller's own row what its chat is to run on,** as `runs_on`, and with `astray` whether
  its last call ran on something else. A plugin in the chat can then set it back.
- **A chat whose next piece goes on in another conversation ends its turn at once.** The end of the turn named the row just taken
  and said to go on with it, so it was begun in the conversation that it was to leave. Only a summary that is due still holds
  the turn, once.
- **A company writes what a model costs:** a row of `build/prices.toml` adds a model or takes the place of the list price that
  `co` has for it, and a change counts without a start. `co usage --prices` prints what counts. Claude Code's own count, at the
  vendor's list price, stays in what a job of `co agent` and a reading cost, and in the limit that ends a session.

  ```toml
  [page.own]
  url = "https://example.com/models"
  read = "2026-01-31"

  [model."acme-small"]
  page = "own"
  card = { input = 0.5, write_5m = 0.0, write_1h = 0.0, read = 0.1, output = 2.0 }
  ```
- **A company names its own models and tools:** each list starts with what `co` had until now, and a row of the same name takes
  the place of that one.
  - `[program.<name>]` of `build/reader.toml`: a program whose help `co memory reader` reads.
  - `[unused_tools]` of `build/wake.toml`: a tool that a woken member starts without, or `false` to give one back.
  - `model` of a role in `build/roles.toml`: any model by its name.
  - `[model]` of `build/memory.toml`: the model that `co recall` finds a note by its meaning with. Its `pooling` stands beside it.
  - `[program]` of `build/acts/acts.toml`: where your own programs find others, and after how many seconds one is ended. `co settings check` names a folder that others can write.
- **The models of `reader.toml` and `slack.toml` are named in full,** as `claude-haiku-5-5`: a session starts only for one whose
  price is known, and a short name has none.
- **The version before refuses a file with one of these keys:** write them once this one serves.
- **A company may list its other accounts on GitHub:** `logins = ["grace", "acme[bot]"]` under `[company]` of `company.toml`.
  Their requests are looked after as the company's own. A merge with a commit of theirs still goes by a person, their code runs
  in the sandbox alone, their approval is never the owner's, and a listed person's comment waits for an answer. Write the
  line once this version serves: the one before refuses settings with it.
- **The company's own repository may call its main branch by any name:** `main = "trunk"` under `[company]` of
  `company.toml` names it, and without the line it is `main`. `co settings lay` writes the line where origin has no
  `main`, and `co settings check` says so where origin's default branch has another name. Write the line once this version
  serves: the one before refuses settings with it.
- **Say from which size on two lints ask,** in `lints.toml`: `lines` below `[lint.growing-function]`, 200 where nothing is
  said, and `words` below `[lint.copied-block]`, 50 where nothing is said and at least. An older version refuses a file with
  one of these keys, so write it once this version serves.
- **The author of a request hears that it conflicts with a ready one before that one merges:** `conflicts_ahead = true` in
  the `[[main]]` row of `runs.toml` switches it on for a repository. The notice names the ready request, its author and the
  files, once for each pair, and wakes nobody. The author of a draft hears the branch to solve it on too, where that holds each
  commit of the base that the draft holds. Without the line nobody hears of it. The version before refuses the key.
- **`co staff overview` prints what goes on now, on one page:** who works on which row since when and who is free, the open requests
  with what each lacks, the holds, your open promises, the next rows and the asks that wait on you. Each part shows its first
  entries and counts the others. A promise is a later look whose text begins `Promise of <you> to`.
- **A team lead's empty conversation begins with that page.**
- **`co callers unsorted <owner/name> <list> --importance <name>` prints the files that a repository's main branch reaches from
  the entry points of a list and that no `[[review.path]]` sorts, those in a folder `src`.** A daily check in `build/checks.toml` can so tell you of each
  new file that decides a merge, or anything else that you name commands, duties, routes or files for.
- **`[lock.kept_vars]` of `shell.toml` sets variables for the commands of the whole lock alone.** A value is a path or a
  plain word such as `"0"`. The name `{member}` in a path stands for the member whose command starts, so each has a folder
  of their own: `STORE = "~/stores/{member}"`. `[lock.vars]` still sets the variables of every locked command.
- **`kept` in `[lock.readers]` of `shell.toml` names what the commands under that lock read and never write,** as `kept` of
  `[lock]` does for the whole lock. It stops a mistake, and nobody who means it: `co lock off` goes on working from inside,
  and a path that holds the lock's own switch is refused. This holds from `co settings lay --lock` on. Before a step back to
  an older `co`, take `kept` out of `[lock.readers]` and lay the lock again: that version refuses the line, and its merges
  write in the daemon's folder.
- **A repair of the task store that the lock keeps from its command is refused before it writes,** with who repairs it then.
- **A merge by a command writes nothing in the daemon's folder.** The locks of the acts on GitHub move to
  `~/.local/state/co/acts/<store>/locks` at the first act, and a link stands in their old place, so an older `co` that still
  runs takes the same ones. A command tries a revert in copies of its own beside them, the daemon in its own as before.
- **git takes no replaced commit in a copy:** what stands in `refs/replace` changes no merge that `co` tries.
- **A link at the place of a lock file is refused,** and the file that it names is neither made nor locked.
- **`who` in `[lock.readers]` of `shell.toml` names whom the lock that closes reading alone holds.** With
  `who = { all-but = ["manager"] }` a manager whom `who` of `[lock]` leaves out too starts commands without any lock, by the
  app's session alone. A session that is no member's then stands under that lock. Without the line all stays as before.
  Such a session then starts with the table's `vars` too, so an owner's own `aws` or `docker` reads the files they name.
  This holds from `co settings lay --lock` on, which lays the new script.
- **`co server prepare <user>@<address>` sets up a build server** from an empty Ubuntu 24.04. It shows the machine's fingerprint,
  waits for your yes and brings what the new `server.toml` names: packages, Rust toolchains, tools with their checksum. It may
  run again at any time. Runs go to a new machine once it lacks nothing. `co server check` prints what a machine lacks, with the
  command that brings it.
- **A made-up key in a test keeps no run on this machine once `names.toml` marks it:** a row `[[made_up]]` with `lines`,
  `place` and `read_by`. `lines` is the sum of the whole lines on which the key stands, and the answer of a run that stays
  here names it. One sign changed, and the key is found again. A push to a public repository, a text and a folder find a
  marked key as before.
- **Add the first row once this version serves:** an earlier one does not read `names.toml` with such a row, and then
  searches nothing and sends nothing.
- **A manager can judge which merges need the owner:** `"<owner>/<repo>" = "manager"` in `[gate.merge.merger]`. A change
  there that no other row holds goes to the manager, not onto the owner's list: they merge it, or hand it on.
  `[gate.merge.never]` names what stays the owner's. An older version refuses the word.
- **`co pr hand-up <PR> "<why>"`** has the owner decide on one pull request, now and at each later commit; `--back` takes
  it back.
- **A `[[merge]]` line of `expected.toml` may give `"manager"` or `"owner"`:** `co settings check` then tells when a path
  that was the owner's goes to a manager.
- **`co msg send` takes a piece of work in place of a member:** a row, `T-0001/Menu`, or the review of a request in a role,
  `https://github.com/acme/shop/pull/7#developer`. Whoever works on it reads the message, now or when somebody takes it on, and
  an open ask goes along. Once a review is in, whoever gave it still reads what comes there, until its seat opens again. A row
  of a team lead, and a review that nobody reads, take none: the refusal names the member to write to.
- **An answer goes back to the piece it was asked from,** where the ask names that piece by its row or its link, and to the lead
  of its task once that is over. Any other answer goes to who asked.
- **What waits at a piece is not lost:** a row or a review that a message waits at is offered first. Where nobody takes it
  within 30 minutes, the team lead hears of an ask, and who asked of an answer; where the piece ends first, the sender of the ask
  does. `co take` and `co pr take` print the asks that somebody read there and left open. Members, roles and `manager` are
  written to as before.
- **`report` in a row of `tests.toml`** counts the tests of a program by the file that it writes, and no longer by its last
  line: `report = { form = "junit", words = ["--junitxml={report}"] }` for pytest. The form `jest` is that of jest and
  vitest. It holds for a run on another machine whose command starts the program itself; a run here, and one behind a
  script of a package, are counted by `summary`, `number` or `each` as before, so the row keeps them.
- **What waits at a row or a review is read in the conversation of that piece.** A chat that takes a piece and goes on with it
  in another conversation leaves the piece's messages unread until it is there. What its last conversation read after its
  last summary comes with its words, not with its number alone.
- **A plain read or search of code can bring the whole functions.** With `[plain_code]` in `triggers.toml`, `within = "1s"`, `co hook post` adds each function of which a read or a search showed a part, whole, and the code of a name that was searched for. One that stands in the conversation already is only named, and one without room is named with the command that prints it. `callers = true` adds the places that use such a name. The command's own answer stays as it is, and what it showed counts as read for `co code`. A look that takes longer than `within`, 5 seconds at most, adds nothing and is counted in `~/.cache/co/plain/late.jsonl`. A look runs under the lock of `[lock]` where that is on, and reads what a member's own command may read. Without the table it is off.
- **`co code` with a text prints each function that holds it whole, as far as one output has room,** and names the others with their command.
- **Name the functions of other packages that run yours later,** as `[[entry]]` with `takes` in your `callers.toml`:
  `kind = "route"`, `takes = ["<crate>::<function>"]`. The entry points of a framework that `co` does not know are then named
  as those of axum are. A row holds in place of ours for the functions that it names. Older versions refuse a file with it.
- **A project says what serves its tests alone:** `[tests]` in its `callers.toml`, with patterns of `files` and the `features`
  that only tests switch on. The version before refuses a file with it.

  ```toml
  [tests]
  files = ["checks/**"]
  features = ["test-helpers"]
  ```
- **A project says which calls of its packages write to a chain, or wait for that:** `sends` in a `[[package]]` or `[[module]]`
  of its `callers.toml`. `ask-in-loop` names no loop of them, since each has to be sent by itself. A row
  with one call in both `calls` and `sends` is refused. The version before refuses a file with that key.

  ```toml
  [[package]]
  name = "acme_chain"
  calls = ["balance"]
  sends = ["transfer"]
  ```
- **A project says which of its packages ask a network or a database:** a row in its `callers.toml`, with the crate that
  defines the call and the calls that ask. A project's row takes the place of ours for the same crate, and one without
  `calls` says that the crate asks nobody. The version before refuses a file with such a row.

  ```toml
  [[package]]
  name = "aws_sdk_kms"
  calls = ["send"]
  ```
- **`ask-in-loop` names a package that it does not know:** where a loop calls one that leads to a socket, the list of what to
  look at by hand has the call and its place. A Rust package over the standard library's plain sockets is still passed over in
  silence.
- **A push that asks this machine for Clippy hears the lints too:** what `lints.toml` refuses stands beside Clippy's finds with
  file and line, and nothing is pushed. Once the commit went, the answer has what the lints ask, and the ways from the entry
  points to what the push changes, with the question whether all that hangs on them was done.
- **`push` in a repository's row of `lanes.toml` says what checks a push:** a list of steps, `push = [["cargo clippy --workspace
  --all-targets"], ["cargo test --workspace --no-fail-fast"]]`. The commands of one step run side by side,
  and the next step starts once each of them is over, passed or not. What a step found is printed before the next one ends.
  Without the line the manifest at the top decides: Clippy and the tests for `Cargo.toml`,
  `forge test` for `foundry.toml`, and a push names each of them that `programs` does not. An empty list checks nothing.
- **`git push -o unchecked="<why>"` sends a commit without its checks,** and its reviewers read the reason.
- **Clippy starts by hand for the manager alone where a push runs it:** `co run add` refuses it to every other member and says
  to commit and push.
- **`by_hand = "named"` in the same row leaves a member the tests that they name:** `co run add` then refuses the tests of a
  whole file, crate or repository where a push runs them, `cargo llvm-cov` too, and any command that the push has word for
  word. The manager starts any, and so does a run in front that goes `alone`; tests with `--mac` start too.
- **How long a push waits for a machine that takes none of its checks is a setting:** `push_waits = "15m"` of `lanes.toml`, and as
  long without the line. The commit then goes unchecked, but never past a check that failed on another machine, or past what
  the lints refuse. Write the line once this version serves: the one before refuses settings with it.
- **A question beside any row has a place and a conversation of its own:** `co msg send <role>/research/<task>/<name> --ask` opens
  it. A free chat of the role goes there and answers, and the next question of that name goes on in the same conversation,
  or in a new one where that is long and its cache has ended. It ends with the row that has its name, else with its task. Where
  the whole role is at rest, the send says so. It is refused where `exchange.toml` names no chat of the role.
- **`co shape ask … --to architect`** sends a shape there, or to the role where `exchange.toml` names no architect. It takes no member's name any more.
- **The name of a research has letters, digits, `.`, `-` and `_` of ASCII, and at most 64 signs.** One that differs only in case
  from a row or a research that is known is refused with the known one.
- **Whoever asks at a research is not sent there to answer,** while the role has another member whose chat could come.
- **Who brought a failure to a main branch reads the way back:** `back = "<what to do>"` in a `[[main]]` row of `runs.toml`
  ends the message about it, for a branch whose commits serve before its checks have ended. Write the line once this version
  serves: the one before refuses settings with it.
- **`co pr hand <link>` hands a request in by one form.** Its first call writes the form: the request's text, how to see each row live, the open questions, the author's own review, and what the merge line says. The second hands it in: text, link with its answers, review, merge line, and then ready. Every gap is named at once, before anything is written. A call that was cut off goes on where it stopped. After a push the same command brings the form to the new head and keeps what still stands. At the same head a further call writes what you changed in the form of your review, of how to see a row live and of the merge line, and never the text over one that was edited on GitHub since.
- **A request names the owner's decision by which it is to merge:** `co pr link <task> <link> --decision P-…`. The watcher
  then calls an architect and a security auditor by itself, who say with `--checks covers:P-…` that the decision covers the
  change, or with `--checks not-covered:P-…` that it does not. An approve with neither leaves the seat open. `co pr diff`
  and `co verdict` print them the decision and the checks, and `co pr state` says who has yet to answer at the head.
- **Nobody is called** where the decision links the request itself, holds no more, or the merge is the company's. Where a
  reviewer's check may still give the merge to the company, the two are called once that reviewer approved without it.
- **The author hears it with their own approve** where a merge is the owner's and the request names no decision.
- **A no to the decision reaches the author,** and "every review is in", the daily notice of approved requests and the page of
  stages wait for the two answers too.
- **`co roles card --text` prints your role card itself,** the same bytes for every member of a role, so that a plugin can put it
  into a session's system prompt, where the prompt cache holds it.
- **`[usual]` in `server.toml` has runs on the build server get what the rows of the repositories name:** tools, variables, what is
  made before the command, an empty database, and a name that one run holds at a time. It holds what every repository needs,
  such as its Node. Without it nothing changes: the script that `starts` names sets all of that. With it, `starts` may go once
  nobody goes back to the version before this one.
- **`alone_when` in such a row:** only the commands that match it wait for the name of `alone`. Without it each run of the
  repository does.
- **A run of whole test files or crates keeps to the tests that the change can affect,** as a run of every test does:
  `cargo test --workspace --test <file>` and `cargo test -p <crate>`. The tests in the comments of a crate's code don't run
  then. `--all "<why>"` runs all of them.
- **The daemon asks for a summary shortly before a conversation's cache ends:** once for each pause, in the idle chat that has
  unfinished work or an unfinished review. `summed_before = "10m"` under `[rest]` of `fresh.toml` switches it on.
  `co summary` takes a review too, `https://github.com/acme/shop/pull/7#developer`, and `co pr take` prints it. Whoever takes a
  review in a new conversation gets the whole change at the same commit too.
- **A team lead's long conversation ends by itself.** With `over` under `[leads]` in `fresh.toml`, a lead whose last call read more
  tokens than that begins an empty one, between two pieces of work: not while it judges a request, has a message to read or
  owes an answer that it has not parked. It writes no note. Without the table a lead keeps its conversation.
- **`free-function` tells a value by the form of its type**, in place of a list of names: a type of another package that has a
  comparison, or that is made of a list. A record with public fields is none, and a type of the project never is.
- **A project says so where the form misleads:** a row in its `callers.toml`, with its reason. The version before refuses a
  file with such a row.

  ```toml
  [[type]]
  name = "solana_keypair::Keypair"
  value = false
  why = "It signs."
  ```
- **A `callers.toml` that does not read is refused with its cause**, beside the line.
- **The daemon may build each version on your own Mac,** where GitHub has no program of it. `here = true` in `[next]`
  of `version.toml` has it build a commit of `main` beside its checks, in a turn of the queue, and try the program, with a compiler of its own in the system's sandbox. At its turn a build takes the commit that comes
  next by then, and a way back need not wait for the build. The version is named `main-` and its commit, its request
  says that GitHub has no signed record of it, and it goes through trial, reviews, merge and look as any other. A
  version that does not compile, or whose build takes more than 24 GB of memory, stops the way as a failed trial does;
  a full disk, a lost network or a build that took too long is tried again, and two in a row are told. A run that was
  taken out of the queue is tried again too. The program brings two versions of Rust, the one that it was built with
  and the next one, and builds a commit that names either. A commit of any other waits for GitHub's program, and that
  is told once. Only the Mac that built a version can install it: another one, or this one without its folder of
  versions, says that it keeps no such program. The commands under `passed` run for it without `CO_VERSION`, since
  GitHub has no release of it: let one that acts on the release ask for that first. A program from before refuses the
  setting: take it out of `version.toml` before a way back to one.
- **`build/watches.toml` has the daemon run programs of yours that watch something,** each at its own pace, and tell its
  alarm: once when it begins, once when it changes or ends, and once when a program can't read. The programs stand in
  `build/checks/`. Without the file nothing runs.
- **An answer in Slack may name our own sites:** those of `sites = ["https://example.com"]`, a new line at the top of
  `slack.toml`. The listed addresses leave, no page of them. A link of Markdown's stays out, and the team's words go by the
  same rule. The version before refuses a file with that line, so it comes once this one serves.
- **A command that ended keeps no chat any more, however it ended.** A chat that changes its conversation waits while a
  command runs in its background. One that `TaskStop` ended counted as running for good, and the chat stood still. Now a
  command counts only while its process runs, and a `co msg wait` that began beside it does not pass for it.
- **`build/compiles.toml` names the features that an index is built with, and how much its build may take.** `[features]` has
  a line for each repository, such as `"<owner>/<repository>" = ["postgres", "<package>/<feature>"]`. Its commits are then
  read again, and the indexes there are serve until that is done. A feature that no package has is told beside the index.
  Under `[limits]`, `part` says how long one language's part of the code may take, `30m` without it, and `facts_mb` how much
  the facts of the crates may, 256 without it. The whole build ends after three parts. A commit that met a limit is read
  again once that is larger. Where the file does not read, what it said last holds on.
- **A stored conversation is deleted** once nothing was written in it for thirty days and all that it knows is over, or no action
  keeps it. `co usage` counts its tokens no more, as those of any log that is gone.
- **A push may ask this machine what Clippy finds:** `clippy = "here"` in a repository's row of `lanes.toml` has the daemon tell
  it by the build of the commit's index. That run waits for no other, and the head of the request is
  read already once it is open. A commit that this machine does not answer is checked on the other machine.
  Write the line once this version serves: the one before refuses settings with it.
- **`co run mend <run>` makes the rewrites that Clippy calls safe.** A Clippy run that failed on the other machine keeps them as a patch, and the message of a push that did not go names the command. It changes the files as they stand, names those that changed too much since, and commits nothing. Such a run goes on past a crate that fails, so one push shows the finds of all.
- **`co code <name>…` prints code by its name.** A function, a type or a constant stands whole, as it is in the folder, with who calls it, its types and the tests nearest to it. A function that stands for a trait's is told with who calls that one. A file's name gives its outline, and `<file>:<line>` what stands there. A member who searches the code for a name that the index holds is told of the command once in a conversation.
- **`co code` takes places and texts beside names, in one call, and reads a commit.** `<file>:40-90` prints whole each function that holds one of these lines, and the lines in no function as they are. A text that is no name, such as `co code "retry after"`, is looked for sign by sign, and each function that holds it stands whole. Up to eight functions of one name are printed in place of a list where they fit. A file without code is printed by its path where git tracks it. `--at <commit>` reads a commit, branch or tag in place of the folder. Code written since the index was made stands whole too.
- **`co code` prints callers up to the step you name, and nothing twice.** `--callers 0`, `1`, `2` or `all` says up to which step up the call stack callers stand whole; a line tells where each one above calls. Without it the setting of reviews holds, `callers_whole` in `reviews.toml`. Code that stands in the conversation from a review or an earlier `co code` is only named, and of a function that changed since only the changed lines are printed. After a compaction all is printed again, as it is with `--whole`.
- **A folder in which a member worked goes by itself once its work is done:** write `[finished]` into `disk.toml`. A clone or
  a work tree below a folder of `clones` goes `rests` after its last change once its pull request is merged or closed, and
  `trial` after it where it has none. `rebuilt` names the folders that programs write again, such as `target`: anything else
  that git ignores counts as unsaved. With `only_names = true` nothing goes and nobody is asked, and `co disk --finished`
  prints what would go: begin with that.

  ```toml
  [finished]
  only_names = true
  rests = "1h"
  trial = "72h"
  rebuilt = ["target", "node_modules"]
  ```

  What GitHub does not hold stays: a commit, a stash, a file in no commit. So does a folder without a repository, one
  that an open row names by its path or as `<owner>/<name>`, whose row is open, that a run of the queue reads, or that a
  program uses. The owner of unsaved ones is asked once, of the biggest first: an empty file `.co-done` in it lets it go,
  a line in its file `.co-keep` says why it stays.

  A clone also stays while a work tree stands on it, or while another repository below a folder of `clones` borrows its
  objects, at any depth. So does a folder with such a clone deeper in it, whatever its owner says. One that borrows from
  outside those folders is not found: mark such a lender with `.co-keep`.

  Without `[finished]`, `co settings check` asks an entry in `unreleased.toml` for `finished` of `disk.toml`.
- **The folders of programs are a setting:** `program_folders` at the top of `shell.toml` names them, below the home, the
  first one first; without the line they are `~/.cargo/bin` and `~/.foundry/bin`. The builds that `co` starts, `co cargo`,
  a session's PATH, the hook after a merge and a run of `co run add --commit` all look there. Write the line once this
  version serves: the one before refuses settings with it. Then lay the hook anew with `co settings lay --hooks`.
- **A run of a commit says which of them it leaves out, and why:** one that is not there, or that the lock does not keep
  whole. A link through `..` to a kept place counts as kept. `co settings check` names a folder that is gone,
  and calls it a fault where `kept` of `[lock]` does not hold a folder that `program_folders` names.
- **`co staff size <name>` makes the company one of the sizes that you write in `build/sizes.toml`,** each with a number of
  members for every role. The members beyond it rest, and a larger size brings them back. Whoever sets the size stays, then who
  has a row in work, then who has an open request or an answer to give, then who was hired first. `--keep <member>` keeps one
  before all others, and `--dry-run` only says who would rest. `co staff size` alone lists the sizes. Whom you put to rest
  yourself with `co staff rest` stays at rest at each size, until you end that rest or name them with `--keep`. Somebody you hire
  later works until the next `co staff size`.
- **A change of texts alone may go without the reviews that every other change needs.** `[[review.texts]]` in `routing.toml`
  names them, with `repo` and `globs`, as `["**/*.md"]`. A change whose every file they match, old names included, needs none
  of `always`: what its paths, its tags and the merge gate ask for stays. One other file, or a list of files that GitHub cuts
  short, brings `always` back. A rule for a repository whose merge gate asks for no review is refused, since nobody would read
  such a change.
- **A company names the programs that `co <name>` starts:** `[start.just]` with `start = ["just"]` and `light = ["--list"]` in
  `build/lanes.toml` makes `co just --list` start at once, and what `programs` names goes into the queue.
  - A row named `cargo`, `forge` or `playwright` takes the place of the shipped one. The keys stand in
    `crates/co-run/src/lanes/starts.toml`.
  - Give a program that takes several targets in one call, as `just` and `make` do, no target in `light`: another may stand
    behind it.
  - `[guard.<program>]` adds commands that act in the owner's name (`owners`) and options that lead out of the clone
    (`past_clone`). The shipped guards of cargo and forge hold for each row that starts one of them. `co settings check`
    names a guard whose program no row starts.
  - `co settings check` names a row that bears the name of a command of `co`, and a program without a stand-in in `bin/builds`.
- **The version before refuses a file with one of these tables:** write them once this one serves.
- **`ask-in-loop` knows the packages of npm** by the package that an import names, since none is installed where the lints read:
  a loop that waits for `axios.get`, or for `query` of a `Pool` that another file made, is found as one that waits for `fetch`
  is. A project adds its own as `[[module]]` in its `callers.toml`; the version before refuses a file with such a row.

  ```toml
  [[module]]
  name = "@acme/client"
  calls = ["connect", "default", "send"]
  gives = ["connect"]
  ```

  The name is the package's, without what follows it in an import. `gives` has the calls that answer with a client, whose own
  calls ask too. A client is not followed through a list, through `export *`, or through a field or a variable without a type
  that is filled later.
- **A package of npm that nobody knows is named** where a loop waits for it, in the list of what to look at by hand.
- **More of a company's values are settings.** Each is today's where its line is left out. Write a line
  once this version serves: the one before refuses settings with it.
  - `[waits]` of `times.toml` says how long a call for a review waits: `seat` for who took it, `next` until more members
    hear of it, `alone` until the team lead hears of the last one, and `draft` for the drafts of a design. The daemon takes a
    change as it runs.
  - Each `[[cluster]]` of `alerts.toml` names the `namespace` of its monitoring and the Services `alertmanager` and
    `prometheus`, each with its port.
  - `port` of `app.toml` says where `co webhook` listens, so that two companies on one computer each have their own. `co
    webhook` reads it as it starts, and the tunnel has to lead there.
- **A command under `passed` in `version.toml` knows the commit** of the version that passed its look, in `CO_COMMIT`:
  with it a public ref can name what serves.

**Changed**

- **A repository merges by itself without a `[[main]]` row in `runs.toml`.** Whether the branch is red is then told by the
  checks that it requires at GitHub, each at the newest of its own commits with a result, among the last 50. Before, every
  such request waited for a person. A person merges still where GitHub requires no check, and where older results could not
  all be read and a required check has no newer one; the message names what clears it. Which repositories merge by
  themselves stays with `repos` under `[gate.merge.self]`.
- **An edit in a clone whose branch has no open request yet is looked at again at the next edit,** so the line on a branch of
  another piece comes once its request is open and linked. Before, the first edit there ended the look for the whole conversation.
- **`co pr link --decision` on a linked request writes the decision only once its rows are found and their chat is asked for.** A
  link that is refused there records nothing.
- **`co callers make --in-a-fence` reads a commit where a fence stands around it already,** so an index is made on Linux too. Without
  the word nothing changes: no code compiles outside of a sandbox of `co`'s own.
- **`co callers make --answers <owner>/<name>@<commit>` writes what came of a commit for another machine,** which asked for it by
  that name. A build that failed, or that another try may complete, gives no answer.
- **A build in the fence that passes a bound is ended until it is gone,** in place of tried once: one that the first try
  missed ran on past its bound, each of its steps for up to an hour.
- **A failed build of an index writes why it failed:** the answer to who waits for it names that reason, and no longer
  whatever line came last in the build's log.
- **A crate whose build script writes beside its own sources is read:** each compile gets a fresh copy of the checkout,
  which goes afterwards. A crate whose committed file a script writes anew is named as not read, since what compiles is not
  the commit's text.
- **A build that takes longer than its time says so,** also where its script only computes. On macOS it ended by the limit of the processors, sooner with each thread, and was told as code that does not compile.
- **A stored conversation is summed up though its next chat is busy:** while a turn runs in the chat that goes on in it, a free
  chat writes the summary before the cache ends.
- **A review begins over no row's memory:** a conversation that no record tells of counts as one of the rows that its member
  worked on there, and the review goes on in another one.
- **A call for a review says that the verdict on its request ends it,** as an ask with `--verdict` does. Any other ask of the
  daemon is no longer taken for a review because its text holds one link.
- **A call for a review that the version before sent holds the verdict on it back where it is still open:** `co msg taken <id>`
  ends it, with the id that the refusal names.
- **A review no longer says that every caller of a function stands in it where one lies in a generated file,** whose text the
  change leaves out.
- **Each line of a change in a review stands behind its number in the file,** as `12+code` and `13 code`; a line that goes has
  none. So a finding names its `file:line` without another look at the file. The numbers count for the length of a review.
- **`co pr diff <link>` prints a request's change in any folder:** in a clone of another repository, or in none. What the
  folder lacks is fetched from the request's own repository beside the daemon's copy of it, and nothing is written to the
  folder. Where GitHub does not hand it over, the refusal says why and names the command to ask again.
- **`co code` refuses a folder whose changed lines take more than 64 MB** and says so. It no longer holds all that git writes of them.
- **A version whose lints changed compiles only the lints again.** The source of Clippy that the last version was built from
  stays in the kept folder, and our Clippy builds with the settings of the profile `work`.
- **A note that a merge changes is asked again:** `co pr merge` and `co version next` print a `changes/*.do.md` that stands on main
  already once its text is another one. The answer is kept before the merge starts, so it stays where GitHub does not tell
  how the merge ended.
- **The request of a version shows what was promised:** each note that it asks of the company, with the answer.
- **A changed rule moves the turn at once.** Which reviews an open request needs is worked out anew by the settings, the
  tags and its files wherever it is asked: on the page, in `co next`, in the queue, at the call of the reviewers and at the
  merge. Before, all but the last two went by what the last verdict had written down.
- **An author who may stand for the reviews has the turn alone.** On such a task nobody is named to review what the author's
  own approve stands for, a team lead included.
- **Files that GitHub may not have listed whole call the reviewers whom the last verdict named,** not only those that every
  request needs.
- **`stored-form` asks one question where a change alters or takes away a type that a program saves,** one that serde both
  writes and reads: does backward compatibility matter for this change? It no longer judges
  whether older data still reads.
- **`stored-unprovable` is gone.** Its row in `lints.toml` still reads and does nothing.
- **Each project is read anew once,** since the index holds less.
- **A chat that comes to a review or a row finds the rules it works by there.** The files that the rules of `triggers.toml` say
  at the review lie in the conversation as read, before the review itself; for a row whose files are of Rust, those that Rust
  brings. The hook says none of them again.
- **A rule of `triggers.toml` may say several files:** `file` takes one path or a list.
- **A resumed conversation keeps what it was told.** Before, each start said every line and file again.
- **A chat goes on with its next piece as its turn ends.** Where the exchange finds that a turn still runs in it, it looks again as
  soon as Claude writes that the turn or the process ended. Before, it looked again a minute later.
- **A chat goes on at once with what its member took,** for the members whose chats `exchange.toml` names. One with a next row and
  a review is asked for the summary of the row before, which the exchange waits for. One whose turn has just ended is looked at
  again within a minute. A conversation that knows nothing yet takes a review as it is, but for who wrote a part of the request.
- **A member is followed in the conversation that its own processes run:** the name that its program sends does not count alone.
- **A note's places are found in one search of the stored conversations,** and `co usage` lists those with one look at each.
- **A message from the chat is never read as the owner's words:** `co recall --all` leaves it out, in the messages log and
  in the caller's own mail.
- **A question or a task from Slack reaches the manager with the thread it stands in:** each message with who wrote it,
  their role, its time, its links and the names of its files. One that stands in no thread brings the last messages of
  its channel, 20 of one day at most. What an alert shows beside its text is read too. The
  preview of a page and a message passed on stand by themselves, as the words of somebody else than who posted them.
- **`manager_reads` of `slack.toml` says whose words the manager reads there,** beside those of whoever asked and of the
  application: `"askers"`, who may ask, without a line; `"members"`, each full member of a listed workspace too; or
  `"everybody"`, with guests, programs, linked pages and messages passed on. Of the others the message counts how many
  messages and how many people there are. A version before this one refuses a file with the line. A credential is never kept.
- **`co slack thread S-0007` prints all that is kept of it,** where the message quotes only the end. An assistant gets
  everybody's words there, any other member the same choice as the message.
- **`co slack forget` of any message of a thread lets go of the whole thread that was kept with it.** The
  message's name is kept without its words, so that no later question or task brings that thread again.
- **Take the daemon to this version before the application.** A version before this one doesn't read the record of the
  chat once this one has written a thread there.
- **The application in Slack passes on what it can't answer.** A question that no source answers for sure goes to the team, with
  what the asker and the application said before it in the thread, and nobody else's words. The asker reads at once that the team was
  asked. The answer comes into the thread while they may still ask there, and `co slack forget` takes both posts back.
  `team_an_hour`, `team_person_an_hour` and `team_kept_for_writers` under `[limits]` of `slack.toml` bound how many go on in an
  hour: 10, 3 and 3 without a line.
- **A thread in Slack goes on where its row opens again:** after `co look fails`, `co look later` or a cancel that is taken
  back it hears of the row's new pull requests and of its next end.
- **A cancel in Slack ends the work of its message alone.** Where an open task took the message for a row, the lead is asked
  to give up that row. Where no row is named and the task was there before the message, it says that the task stays open. A
  cancel after the row's end is answered as one of a task that is over, and goes out again once the row opened again.
- **`co task thread` takes a row that was cancelled since the message,** and refuses a closed task.
- **A thread in Slack goes on where its row is opened again in the plan,** by `co plan`, `co plan row` or
  `co plan steps <task>/<row> --open <number>`, and where it is taken again after its end: it hears of the row's new pull
  requests and of its next end, and a cancel reaches the team.
- **`co staff list --json` says what the chat of each member holds:** `action` in a few words, such as `Menu` or
  `review of shop#7`, and `waits` with what that waits for, such as `its review`. Each is left out where there is nothing to say.
- **The page's list of the members carries the same as `holds`,** less what the page never shows.
- **A thread in Slack hears of its own work alone.** Where an open task took its message, it hears only of what came after the
  message, and only of the row that does its work: that row's pull requests and its end, which is the thread's end.
  `co task new … --slack <S-…> --into <T-…> --row <row>` names the row, and `co task thread <task>/<row>` names it later or
  changes it. Until a row is named, the thread hears only when the task is over.
- **The managers are told when such a row leaves the plan** by hand. The rows of a merged design take their row's place by
  themselves.
- **A message starts a member's chat whose process ended:** the ringer has a chat that runs pass its ring on, by the line
  `{"v": 1, "to": "<the chat>"}` on that one's socket. After three calls in vain, three minutes in all, the managers hear it
  and the member is woken headless as before. It takes a plugin that passes such a line on through the app; one that drops
  it costs three minutes and that word.
- **A chat that was cleared and then goes to a review or another row finds its conversation again.** That one is stored under the
  rows that its member worked on there. It was stored under no name, and the row went on in the conversation from before the
  clear, or in an empty one.
- **A member who clears its chat in a review and goes straight back to its row finds the row's conversation again.** The row went
  on in the cleared chat, which then took the place of the stored conversation.
- **`ask-in-loop` follows a client that an import type names:** `import('pg').Pool`, in a declaration or in a JSDoc line, is
  known as one that `import { Pool } from 'pg'` brings. Such a call in a loop was passed over without a word.
- **A clone of a project that only this computer holds is that project:** `co change open`, `co run add` and every other
  command work in it, with the project's own rows of `lanes.toml`. Before, they found no project there, and only a
  worktree worked.
  `co` keeps the commit of each opened change in the project's own checkout, under `refs/co/changes/<commit>`.
  `git for-each-ref refs/co/changes` lists them.
- **A project in two languages is asked for the tests of both.** A row `[[gate.merge.tested]]` takes `folder`, and speaks of
  that folder alone; `run = ""` says that it has no tests. A row without `folder` stands in place of every command, as
  before, and the merge names those that it left out.
- **A project in a language whose tests `co` can't start by itself** (Python, Go, Ruby, Java, Elixir, PHP) keeps a change
  open until a row names its command. The refusal prints that row. Before, its tests were passed over in silence, as were
  those of a project below a folder of tests, which the merge names now.
- **In a company without developers the manager judges an author's answers.** Before, they waited for a role that nobody had.
- **`co init --project` sees where a clone comes from.** One whose `origin` is on GitHub is worked on there, under its name
  at GitHub, and `co init` writes the account that `gh` is signed in with as the owner's `login`. Before, it became a project
  of this computer, and its pull requests were refused. To work on such a clone without GitHub, rename its remote:
  `git remote rename origin upstream`.
- **A project of another host is told that nothing is pushed:** at `co init` and at each `co change merge`, with the command
  that pushes.
- **`co init` takes a folder or an owner of any name,** `your-company-2` and quotes too.
- **`co pr take` of a request without an open seat says in one line what keeps it closed:** a draft, a finding, an open
  question, a stop, changes to answer, or that every review is in.
- **A command in the background of a chat is named as running only while a process stands for it:** one that was stopped is not
  named for another that began a moment beside it. The end of a turn by its last words names a subagent and a Monitor without a
  command too; a turn that ends by its last act names commands alone.
- **`co msg inbox` and `co msg show` say themselves which messages they marked read:** where a call's output was cut, the
  hook names those messages by that, from whatever script they were run. A command line that only holds these words names
  none.
- **`git commit` formats Solidity, TypeScript, JavaScript, CSS and JSON too, by the repository's own settings.** Solidity goes through the release of Foundry with which a workflow runs `forge fmt`, the others through the release of Biome that `pnpm-lock.yaml` names. They stand in `~/.foundry/versions/v<release>` and `~/.local/share/co-biome/<release>`; one that is not there is named, and the commit goes on. Of forge, the daemon's own copy starts, so a lock whose `outside` names `~/.foundry/versions/*/forge` keeps no commit from its format. Rust is formatted without `format` in `build/lanes.toml` where the repository's own toolchain knows each setting of its `rustfmt.toml`, and that toolchain is one of rustup's own. The end of a merge formats only the files that differ from both sides. A formatter that comes to no end leaves its files as they were, and the others' work goes into the commit.
- **A run of `co`'s own tests on a commit that names another Rust than this version is built with does not start.** It
  says which Rust a version has to be built with before it can. Its clippy ended with a signal in the middle of the run.
- **A test for macOS that the manager starts on a commit compiles only what changed.** Each pull request has a build
  folder of its own, which begins as a copy of that of the main branch and goes once the request is merged or closed. The
  log's first lines say what the run found there. A manager hears of a run that compiles packages of others again though
  its lock file, compiler and settings are the same. `co run anew <owner/repo> --request <n>`
  has the next one compile all from nothing.
- **Run a test once at the head of the main branch after this version serves:** nothing else fills its folder, and until
  then the first run of each pull request compiles everything.
- **`expected.toml` has two new kinds of line, and the numbers of one company leave `co settings check`.** `[[size]]` says how
  many bytes texts may have together, or each part that a pattern finds in them; `"named-by-templates"` stands for the
  documents that the agent files' templates name. `[[same]]` says that a short text has each part of a long one, in its
  order. Without them the check asks no length and compares no texts: until now it asked both of `docs/rules.md` and
  `docs/flow-steps.md`.
- **`[gate.merge.admin_code]` goes.** `co` never used it. While the key stands in `approvals.toml`, each merge is the
  owner's, as with any key that `co` does not know: take it out before you update.
- **`co update` works in a company that `co init` made.** Without a `build/co/Cargo.toml` it takes the newest numbered
  release by its SHA-256; before, it ended with an error of git's. `co update --to 0.11.0` takes that version, an older one
  too, and each move prints how to go back. GitHub's signed record is checked where `gh` is signed in.
- **After a merge git's hook runs `co update --keep`:** a company that pins its version gets the pinned one as before, and one
  without a pin keeps the version that serves and takes its new settings. `co settings lay` writes the hook and `bin/co`.
- **A company that stands already** does the first step by hand, as the README's part on the program says, and names
  `/bin/co-*` and `/bin/.co-*` in its `.gitignore`.
- **`co self-merge try` answers at once for a request that conflicts with main:** the judgement is kept until the request or main
  moves, as every other one is. Each ask had the merge tried anew, which took seconds.
- **A contract below `fixtures`, or in a crate whose name ends so, serves tests alone:** `untested-solidity` asks no test for it, and
  the lints of contracts ask nothing about it, as for one below `mocks`.
- **No number of reviews and no rest ends a member's conversation any more.** `for`, `after` and `latest` of `fresh.toml` say
  nothing now. `[rest]` still says when work that comes back begins a new conversation in place of its stored one.
- **`copied-block` names each place where a block stands,** in Rust, Solidity and scripts, in place of one other. Blocks of a
  file that stand in the same other files are one question. The signatures that a trait gives its methods no longer count. An
  answer holds while the same files have the block, also where its words change.
- **Once a message in Slack is forgotten here, a copy of it that a later message passed on goes too,** from tasks and
  questions kept before or after, where Slack names the message that the copy is from. Any other copy goes when the message
  that passed it on is forgotten, and `co slack forget` says so.
- **A wrong thread in the link of a forgotten message is taken back by the next link of it.** Where the two name different
  threads, or the later one names none, the time decides which earlier talk goes.
- **Take the daemon to this version before the application,** which names the source of a copy to it and asks it which
  copied messages are forgotten. A version before this one doesn't read the record of the chat once this one has written
  the source of a copy there.
- **The hook after a tool call asks a daemon over a copy of a store only when something is new.** Such a daemon calls no reviewer,
  so it never knew who runs what, and each tool call asked it again. Every daemon now opens its mailroom knowing who works on
  which row.
- **A number counts as a pull request only where `gh pr`, `co pr` or `co verdict` takes it:** `gh pr view 12 | head -40` works
  on 12 alone, and so does a line that names a run by its number.
- **A crate that denies lints has its call paths.** `#![deny(clippy::all)]`, `#![deny(warnings)]`, `forbid` or `deny` in the manifest no longer ends the crate at a lint. A push is still told each find.
- **The copy of a commit's run goes also where the run was cut off:** a run that is taken out, ended for its time or lost left
  its build output until the next one of its lane. The daemon removes it within minutes.
- **The record of the tests no longer fails for one program that is just starting.** Where a test ends while a program that
  it leaves behind has written only a part of its counts, that test goes without a record, and all others keep theirs.
  Before, the test counted as failed and the whole record was refused.
- **A merge that the owner decided already is not asked of them again.** Where a request names a decision that carries its merge, a
  manager is told with the command, `co self-merge hand` lists it, and its button leaves the owner's list. Where a reviewer says that
  the decision does not cover the change, or it has ended, the merge goes onto the owner's list and the item says why.
- **`nested-deep` and `nested-too-deep` name the ways out of a deep block:** to go on early, a closure named before the block, or
  a trait whose method holds the inner part.
- **A branch that is deleted stops no build of an index that a command asked for.** The build made way for a head that never
  came, and began again up to a minute later.
- **A disk that stays short of room after `co` cleaned it by itself is told:** the manager and the team leads hear how much is
  free, and what could go by the manager's `co disk --free` or the button on the page, with a link to it. They hear it again
  once no run can start.
- **A folder that `disk.toml` keeps and that is gone stops no clean-up any more:** it holds nothing. `co disk` and
  `co settings check` name it, so that a misspelt one is seen.
- **`co msg send` takes a draft of a design too,** as `architect/draft/T-0001/Menu/1`, while somebody writes it or its seat is
  open. An answer to what its author asked about the row goes to the draft, and to the author once the draft is in.
- **Of two members that review one change in one role, the first has the mail of the review.** What the second one asks is
  answered to it by name.
- **The daemon refuses a line of the staff log that names the conversation of another member's chat,** so nobody takes the mail
  of a row from who has it.
- **The word that nobody works on a piece quotes the message to the lead of its task alone.** Where the task has no lead, the
  role `team-lead` reads the message's number.
- **A finished draft in line whose push merged the base with changes of its own** waits for its author's review of that commit
  before `co` marks it ready, and its author hears of it. A merge without such changes needs none.
- **The answer to a draft that waits in line** says that only a push which does more than take the base in costs its place.
- **A request is judged ahead for no event** once its judgement failed, or once it merged or closed. Whoever asks gets a new one.
- **A draft whose branch moves on in the moment its place comes keeps that place, and its author hears of it.** Nobody was told,
  and the place ran out.
- **`co run list` says that the lints refused a push** where every check passed, and gives a refused join's reason in full.
  Such a push was listed as one whose check did not start.
- **A change that is put first counts no draft that waits for its build** among those before it.
- **`co slack drop` of a task ends the manager's ask for it at once.** Before, the ask stood on the list until the
  application's next call, and for as long as it was not connected.
- **`co slack forget` of words that were added to a task names the task's message too,** once that came again and brought
  them with it.
- **What a duty can't do is known by a fixed key, not by the sentence that tells it.** A failure told in other words keeps the
  time since when it fails and what was said of it with `--seen`, so it stops no version that didn't bring it. A failure in
  the records of an earlier version goes on under its key.
- **Whether a commit that did not build is read again** goes by the step that failed and by cargo's own messages, no longer
  by cargo's sentences: a new version of cargo changes no answer.
- **A build that something ended which may pass,** such as a package that did not come, is tried five times, with waits of 1,
  2, 4 and 8 hours. Then the reason says so. `co` no longer asks `index.crates.io` whether there is a network, so a mirror
  serves too.
- **A failed command whose output lost its end says so again.** Claude Code keeps the first 30,000 bytes of it, or as many
  as the settings say, and then takes out the middle, so that 10,000 characters stay. `co hook failed` compared those with
  the limit and said nothing. It now counts the middle too, and names the messages that stood there.
- **A failed run names its failed tests in Python, TypeScript, JavaScript, Go and Solidity too,** as pytest, unittest, vitest,
  jest, `node --test`, `go test` and forge print them. A row of `tests.toml` says it for another program: `failed`, a pattern
  whose first group is the test's name. Of vitest, jest and `node --test` it names the
  test's file, never the test. The tests that `node --test` ran are counted too.
- **`co unreleased` lists no feature as switched off whose switch this version no longer has.** It names the entry instead, as
  `co settings check` does, and both say when to take it out: once this version serves.
- **On a Mac whose Xcode has a git before 2.41, submodules and libraries of contracts are fetched again.** `co callers` said that the network was missing.
- **On another machine a few named tests go before whole suites, whoever added them.** After three such short runs the next
  long one goes, so none waits without end. Short is what is short on this machine too: tests called by name in one crate or
  one test program, and the check of one crate. `co run add` says so, and `co run list` shows the order. There is nothing to
  set.
- **A question in Slack that needs a file which was not read goes to nobody.** The application says that it can't answer
  without the file and why it left it out, such as for its size or a password: the team gets no such file either. A question
  that stands without the file is answered or passed on as before. `co slack ask` shows such an answer as `kind: unread`.
- **A changed file counts whatever its name is.** One with an accent, letters of another alphabet, a blank, a quote or a tab
  was left out of who calls it, of the lints of contracts, of the files by which an open change finds a crowd, and of the
  files that a new version brought. A note on what a company has to do stopped the way to its version by such a name.
- **A listed file is named as it is,** so that its name opens it: in a folder that a reader lists, among the files of a merge
  that conflicts, and among those that nobody committed.
- **`flags-for-one-state` works out each value of a flag once.** A file whose flags are set in some hundred places no longer
  takes the time that the whole request has.
- **No approve leaves a serious finding for later.** A review is approved with open findings of a `low` severity alone. One of `high` or
  `medium` ends by its repair, by `withdrawn` from who raised it, by `wrong` with the team lead's message, or by a `decision` of
  the owner that links the request or is for its task or row. This holds for a plain approve too, by a role that
  `reviews.toml` does not list or from another harness: with such a finding open, the review goes in with `--findings`.
- **Small findings are not lost at the merge.** `co` writes each finding of a `low` severity that is still open into the task's plan as
  one row, `Small<number>`, for the request's author. A task does not close before these
  rows are there and over.
- **The log keeps what became of each finding,** and `co pr diff` prints the open ones to whoever reviews next.
- **An author's review of their own request** names its findings in typed fields too, with `--findings`.
- **A finished change that finds no place goes into an open draft at once,** of whatever feature, size and number of
  changes: the refusal names one draft and the command, `co pr join`. It is the draft that changes the same files, else any
  one, the same for a branch at each ask. A ready request keeps its bounds, since a join starts its reviews anew.
- **A version, a workflow, a mend of the red main branch and a team lead's `co pr apart`** turn a change away from a draft.
- **`co pr join --row` takes the row of the member whose branch goes in,** where a team lead or the request's author runs it.
  In the clone of another member it asks for that row.
- **A build server whose new firewall does not load keeps the old rules in force.** The setup restarted the firewall's service, which
  took the old rules out first, so the machine was open until the next setup or start that went through.
- **A `requirements.txt` alone asks for no tests.** It marks a project of Python only where a test of Python stands in its folder or
  below. Where none does, the merge names the file and goes on. It asked for a row in `approvals.toml` before.
- **`co yes` is your decision too** on a file that `approvals.toml` leaves to you. The change waited for you after your yes.
- **A merge asks for the tests of each language in a folder.** Where one folder held projects of two languages that `co` has
  no command for, the refusal named one of them. A row `[[gate.merge.tested]]` with a `folder` now stands for the language
  that its `run` tests, and no longer hides another one there. A `run` whose program tells no language, as `make test`, and
  an empty one still stand for the whole folder. So does a script started by its own name, `./test.py`, where
  `python3 test.py` stands for Python alone. A package with a lock file of npm starts by `npm test`, also below another
  lock file.
- **Once a message in Slack is forgotten here, a later question in its thread is answered without what was said before it,**
  neither its words nor its files, also where the message was deleted in Slack. What is attached to the question itself
  stays. Only the thread of the forgotten message loses its earlier talk where it is known: a link copied from a reply
  names it, and a message that reached the team has it on record. Otherwise the time decides: a thread that ran in the
  same conversation when the message was written loses its earlier talk too. So does, in either case, a question that
  begins a thread there within the day after it.
- **Take the daemon to this version before the application,** which asks it something new.
- **Builds of versions keep what they compiled for longer, and a full folder stops none.** What cargo compiled for a version,
  and for the tests on macOS, stays from build to build and counts against the bound of a build's folder. That is 30 GB now, in
  place of 12. Where two thirds are taken as a build begins, what was compiled goes first; the packages stay.
- **`growing-function` leaves out what a request below adds,** one of ours that is ready and whose head this one holds.
- **`co pr hand` names all that is missing in one answer:** the gaps of the form, what `co` would refuse later, and each row
  that another member brought and that nobody told how to see live. Nothing is written before.
- **An answer takes a reason in words where no line fits,** in `shown` too, by its author and by its reviewer. One word that is
  no `file:line`, and a reason alone about a point of the owner, stay refused. Each answer that does not stand is named at once.
- **`co pr hand` and `co pr join` wait for a push to that branch that is still being checked,** say so, and go on by themselves
  with what it brought.
- **The author of a joint request is called to hand it in wherever their chat is:** once the last member whose row it holds has
  said how to see that row live, and once only the hand-in is missing. Before, the word lay at a row where nobody read.
- **Nobody is asked for the merge line of a request that merged or closed a moment ago,** nor to clear anything else in it.
- **`co pr hand-up <PR> --back` ends the owner's part for good:** it takes the hand-up back in each task that links the pull
  request, a closed one too, and a merge that the company makes leaves the owner's list.
- **A build that outlived its daemon is made again where `[limits]` grew meanwhile:** its refusal for size stood for the
  commit until then.
- **Changes that commands hand over are built in the order in which they came,** not in that of their commits' names, so the number
  of builds before one only falls.
- **A branch that began on top of another request takes that one's squash in without solving it twice:** where the branch
  holds exactly what the squash brought, the message of the conflict names the commands.
- **The hint for `co code` behind a search holds no call up:** it looks for a second at most, after the messages, and once for each
  name. It names only what is one item, and a search in what `git show` or `git log` prints counts for none.
- **Lists and outlines of `co code` stay within one output,** however many names are asked for at once. Each tells how many it leaves
  out, and an outline which command prints them.
- **A push goes out unchecked only where the other machine gave no answer:** a job whose own script fails before one of its checks
  began counts as failed for that check, and the push stays here. Its log says the script's end code and last lines. A
  script that fails after its last check leaves each check the end that it had.
- **`co pr join` in the clone of a member who has no open row in the repository asks for `--row`.** It took the only open row of
  whoever ran it.
- **`co pr join` into a pull request whose branch moved on starts the checks of its push** and prints what they found. Its
  merge stands on the branch `co-join/<number>` of the clone until the push is over.
- **`co pr join` keeps what others wrote into the text of the request while it ran.** It writes its line under **Joined** into
  the text as it stands after the push, and looks once more: where another join wrote over the line, it writes it again.
- **`co pr join` wakes the author of the request that took the commits in, where they sit idle.** It is their step to go on
  with it. An author at work reads it with the next call, and one turn covers every join that came before it.
- **`co pr join` sends nothing unchecked:** its commits go through the checks of a push, from the clone it is run in, and
  it waits for them. Where that wait is cut off, a message says that they are pushed, and the call that it printed then writes
  the text, tells the author and records the rows. While another push to that branch is still being checked, nothing is
  joined, and the run is named.
- **A push run whose folder is gone** refuses the push, and its commit counts as unchecked.
- **`co run list`** says of a push that was held back what refused it, with the check and its run.
- **The call to hand in a joint request reaches its author alone, at the work of their own role.** Whoever stands in for an
  author that left hears of the hand-in without being sent to that author's row, and nobody is called a second time because
  a plan did not read for a while.
- **A pull request that several members share keeps the row of each, whoever links it.** One more member's `co pr link` dropped
  the rows of the others, as if they had no request. The row of a request that one member alone had still goes when another
  links it, so that a wrong link can be replaced.
- **A merge or a check beside a pull request costs less:** the daemon judges a request anew only where that can change whose
  move it is. One that waits for its author in any case, such as a draft, is judged again at its own events, once an hour,
  or once somebody asks. A check that names its commit is taken for the request at that commit alone.
- **The folder that the lints keep for an open request stays small:** a build that ended well removes what earlier versions
  of the lints, of Rust or of a dependency left there for the compiler to take up again.
- **The lock refuses each `kept` of `[lock.readers]` that would hold the lock's own switch:** one that reaches it through
  a link too, and one such as `~/work/**/lock`, whose names close wherever they stand. Before, such a path was taken, and
  nobody under the readers' lock could switch it off.
- **A kept token is found on macOS each time.** Git's cache now and then left a question for it unanswered there: the
  command waited five seconds and asked GitHub for another. The question now ends with an empty line, which the cache
  always reads.
- **A turn ends with `--last` behind a heredoc too:** a call that fills in a form and then hands it in ends the turn, as one does
  that only hands it in. The same goes for a take there. An option that stands in a text, in quotes or in a comment ends none.
- `co pr hand --last` and `co verdict --last` end a member's turn with that call, without closing words, once the request is handed in or the verdict is recorded. The turn goes on where something still waits for the member: `co hook post` asks first what `co hook stop` would hold it for. What the member wrote before the call is not looked through for questions to the owner, as `asks.toml` has it at any other end.
- **A label, a changed text or an asked review has a pull request read anew:** where the event of a push or of a ready mark
  was lost, the next of these brings its head, its draft state and its checks as GitHub has them. A review or a comment
  brings nothing. It stood at the old answer for up to an hour.
- **A later `co pr take` prints only what is new to its reviewer:** the lines that came and went since their last look, new
  callers and types whole, and by name what is gone, moved or no longer around the change. It does so while the same
  conversation still holds all parts of that look. Else the whole change stands there, and the first line says why.
  `co pr take <link> --whole` prints all of it at any time, as for a subagent, which has none of what its session read.
- **`co settings lay --lock` ends with the members whose commands began before the lock changed**, each command by its
  first word and its start, since a command keeps the lock it began under. A lay that changes nothing keeps the time of
  the last change. Helpers that the app or a plugin started are told in a line of their own; each goes with its session.
  Whoever is neither manager nor team lead gets the number of members alone.
- **`co run list <id>` says that a join was refused after its checks,** where its request turned ready, merged or closed
  meanwhile or did not read. It named a check that did not start.
- **A draft whose place comes while a push to its branch is still checked stays in line,** and is marked ready by itself after
  that push. Where the push brings more than the base, it stands first once its author asks again. Its author was asked to mark it, and that call was refused until the push was over.
- **A chat that wrote a summary in a lent conversation gets its own one back as that turn ends,** also where another chat had
  started it. That one kept the lent conversation until its cache ended, and its messages waited for up to `summed_before`. A
  daemon started with `RUST_LOG=info` logs what keeps a chat that has a lent one for longer than two minutes.
- **A chat that is lent a conversation writes the summary and ends its turn.** Nothing of its member's own holds it there: no
  open ask, message, next piece or review. What comes for the member or its rows meanwhile stays unread until its own
  conversation is back; only the owner's word and that of a hold reach it at once.
- **`co leave` refuses a summary that holds a credential,** in each of its five texts, as `co summary` does. It says so before
  it asks the question, and the row stays yours.
- **A row that `co` gives back by itself keeps no credential from the command of its last run.** The task says in its place that there
  was one.
- **A light command keeps to the toolchain:** where the settings that cargo reads for a checkout have `co cargo tree`,
  `metadata` and the like start more than that, the command is refused and names the key to leave out.
- **The first `co self-merge try` of a request answers at once.** The daemon judges a request when a task links it, and keeps
  the answer. That costs GitHub four to five calls, once for each request.
- **`co code` tells of a list that stands in the conversation only the lines that came and went,** and how many are still the
  same. It compares with the last list of that item, so one that is back as it was before an edit is told again.
- **A list of `co code` is never called the same as above by an older one than the last.** Where the item's file did not read as the
  last list was printed, that list was passed over, and one from before it was compared.
- **`co run list` says of each ended run how many tests ran,** or that the number is not known, in the words of the message
  of its end.
- **After a long ask GitHub is asked for missed deliveries once, not several times in a row:** the wait before the next
  ask of a silence counts from the end of the last one.
- **A long change comes to its reviewer with the code around it too.** Before, one that was longer than a review with its
  functions whole stood as its plain diff alone. Now as many changed functions stand whole as there is room for, code before
  tests and the shortest first. A function that stands by its changed lines says so there, with the `co code` that prints it.
- **`co code --at <owner>/<name>@<commit>` reads a commit in any folder,** by its full id: from the daemon's copy of the repository,
  and what that lacks is fetched. A review names its commands so, and its reader needs no clone.
- **What stands beside a change comes in the order in which readers use it,** each piece by itself: what the added lines call, the
  direct callers, the types that both name, and last what the unchanged lines of a changed function use.
- **The first lines name a function as one whose callers are all there only where each of them stands whole.**
- **`outline` under `[printed]` in `reviews.toml`, off at first,** adds the head of each changed file and a line for each item that
  the change leaves. `co settings check` asks an entry in `unreleased.toml` for it while it is off. The version before this one
  only tells of such an entry, so it can be written before the update.
- **A message longer than a hook's text comes whole behind the output of the next command.** The hook's own text names each that stands there, so that nobody can put one into an output. A prompt tells that it follows. It is named with `co msg show` only at the end of a turn, or where no output has the room.
- **A long output leaves its two ends in the conversation.** Where the settings show more than 30,000 characters of a
  command, `co hook post` leaves the first and the last 2,000 of a longer output, and the path of a file that holds all. A
  review that `co pr take` prints stays whole, whatever the same call prints beside it: a line before it says how long it is.
- `co settings check` refuses a `CO_OUTPUT_SHOWN` above `bashOutputMaxChars`: `co` would print more at once than a session
  shows.
- **A long PDF costs no more than an answer may:** the application in Slack reads 30 pages of a message's PDFs at most. A
  longer one, or one whose number of pages can't be told, stays out before any session gets it, and its sender reads why.
- **A request that is longer than one review with each changed function whole comes as its plain diff,** without the code around it.
  `co pr take` says so in its first part, with the command that prints a changed function whole. Its parts count as read like any
  other's. A request that fits is printed as before.
- **The files of a trigger rule stand whole behind a command's output** where they are longer than the 10,000 characters of a hook's text. A call whose answer has no such room names them once, and the next one that fires the rule and has it brings them.
- **What a reviewer read goes with the conversation that read it:** once another chat runs that conversation, `co pr take` prints
  only what is new there too. A new conversation in the same chat gets the whole change, also at a commit that was printed to
  the one before it. Each review under way is printed whole once after the update.
- **The look at a new version tells two errors of one file apart** by the names of their fields, and counts a fault of the time
  before once, also where the file that the daemon writes is older than two days. An error that was called no reason to go back
  before this version asks once more.
- **What the version before wrote is tried by what the new daemon writes down,** not by the words of its log.
- **`co daemon` that may not serve a store** is refused before it takes that store's lock or writes beside it.
- **A plain read brings whole functions in a chat under the readers' lock too:** its look no longer starts a second lock below the first. A look that fails is noted with its reason in `~/.cache/co/plain/failed.jsonl`, and one takes no more than the time that its hook has left.
- **A look for whole functions that takes too long ends with every program that it started,** so its folder of temporary files
  goes each time.
- **A look that has nothing to find is not written down as failed.** With `[plain_code]` in `triggers.toml`, a read in a folder of no clone, and a command with a word such as `https://example.org/a.rs`, whose `https` is no commit, each added a line to `co/plain/failed.jsonl`. That file now holds the looks that broke alone. `co code` refuses both as before.
- **A replay of the trigger rules passes over what `co` added behind an answer of the Read tool.** A transcript holds that answer with a number before each line, those of the added text too, and its functions were read as what the file showed.
- **`ask-in-loop` names no loop that has to ask in turn, or that asks nobody:**
  - A write to a chain, the wait for it, and a read of an item right before the call that writes it. A function that reads and
    writes by itself is still named.
  - A call between a failed try and the `sleep` before the next one.
  - A type or a macro of a package, what `?` does with an error, and a value that is only handed to another package.
  - A package is judged by the `Cargo.lock` of the crate's own workspace, not by those of the repository's other ones.
  - `ruint` asks nobody, and of Playwright `goto` alone asks.
- **It names a loop that waits by `block_on`,** as one that waits by `.await`.
- **A chat whose process ended starts within seconds again.** The daemon starts one by a call through a chat that runs. It
  remembers now through which process a call started nothing, and asks that one last until it begins anew or a call through it
  works. Where calls were lost through all of them, each is asked in turn. The second and the third call come after 20 seconds
  each, not 60; the member is still woken headless three minutes after the first.
- **A failed command that prints Cyrillic says too that its end is lost.** `co hook failed` added the characters of the
  missing middle to bytes, so an output in letters of several bytes seemed shorter than the limit. Each missing character
  now counts as many bytes as one of the part that came has on average.
- **A run that the build server begins and never ends stops after the third try in a row:** its owner reads the last lines
  that the server gave. It began anew each time, for as long as other runs went there. A server that is closed in between
  starts the count anew.
- **The company's Mac runs every test that macOS alone runs, for each commit of `co`'s main whose checks passed:** those in a
  module `macos` too, which no other system compiles, beside those in a module `sandbox`. The nightly run of all tests is gone,
  and with it `whole_suite` in `[next]` of `version.toml`, which no version had yet.
- **A macOS test of a commit starts from a terminal.** `co run add --commit <SHA> --mac macos -- <test>` is taken there
  without a Claude Code session, as the manager's own run. A command that a sandbox holds, or that a member's program
  started, is refused as before.
- **A macOS test of a commit starts from the manager's own session too.** `co run add --commit <SHA> --mac macos -- <test>`
  is taken there where no sandbox holds the session, as it is from a terminal. A member's session, and any that a sandbox
  holds, is refused as before.
- **A main branch that a schedule or a merge queue tests stands as those runs say.** Only the runs of pushes counted, so
  such a branch counted as unknown.
- **`most_joined` and `most_lines` are new keys of `[[main]]` in `runs.toml`:** how many changes that serve no feature in
  common go into one request, and how many lines a change without points has at most to go in with others. Without them it
  stays at 3 and 1500.
- **The first call of `co pr push` works for every member on a private repository.** It signs in as every other fetch of
  a member's command does, and no longer by the login of `gh`, which is closed to members. The second call, with
  `--seen`, pushes by that login as before.
- **A merge asks about each part that its head holds:** whether a member holds it, and whether its task asks the owner about each
  merge.
- **The head tells whether a request is a joint one:** it carries rows that several members took, or holds a commit of another
  request that has not merged and that its description links. A person merges it, and its merge line says so. `--joint` is gone from
  `co msg send --merge` and from `co pr merge`; a stored merge line that has it still reads.
- **A merge asks its builder which waiting rows it has built already.** Where rows that nobody took wait for a row whose last
  request merged, its builder is asked once, in the message that asks whether more is to come, and none of them is offered
  before the answer, or ten minutes. `co look built <task> <row> <row>...` ends each that is named with the merged requests; a
  member it was meant for hears so.
- **A merge into `co`'s repository asks for the answer to its note.** Where a change brings a `changes/*.do.md`, `co pr merge`
  prints the note and stops until `--done` says what was prepared, or who does what once the version serves. `co version
  next` stops for no note that was answered so. A note that came without an answer is asked by the version as before.
- **A request that is complete but for its lints is built before all others,** before a draft whose author was refused too. Its merge waits for that one build, not for those of the requests in review. That holds for a
  merge line that a person merges, and for a `co pr merge` that was refused, which then tells how long the build takes.
- **`co change merge` asks the lints too:** a place that one refuses stays out of the main branch.
- **GitHub is asked less often whether a request merges.** It is asked after a check only once the checks stand otherwise
  that the answer rests on: a required one, or all of them together. Before, the end of each check asked, also of one that
  no rule asks for.
- **The last merge of a row brings its builder one message.** The question whether more is to come, or the word that the row
  is done, names the merged requests, and no notice of the same merge goes beside it. The notice stays where the row gets no
  such word: another request of it is open, a person or the owner's stop holds it, or another head merged than the merge line
  named.
- **A merge stops where the pull request was turned to another branch** while it started. The branch is compared at each last
  read before GitHub is told to merge, and the answer names both. Before, it was compared at the start alone.
- **`co msg send --merge` refuses the line of a pull request that merged or closed.** The command fails, nobody gets a message,
  and its output says how the request ended: the commit of the merge, and the head too where another one merged. Where
  GitHub does not answer, the line goes out as before.
- **A merge that waits for a person since GitHub requires no check on its branch names the rule to set:** a ruleset with
  "Require status checks to pass", which lets it merge by itself once its checks pass. A `[[main]]` row of `runs.toml` in
  its place tells whether the branch is red, and a person still merges. With `settings_check` on, this was left out for
  every repository; now it is left out only where the settings are checked, in the company's own.
- **A push to a finished draft that only takes the base in keeps its place in line for a ready place,** and `co` still marks
  it ready by itself once its last commit is built. A push that brings more takes it out of the line as before.
- **A job that GitHub never started is told by its fields** and named `never started`, as one whose deployment a person refused.
  It holds a merge until somebody read it (`co pr merge --read`), and its author hears of it, as before. One stopped for
  billing holds none and is told to managers alone.
- **`co run again` reads the workflows and actions as YAML.** One that names `triggering_actor` in a comment or a title is no
  reason to refuse any more. An expression that takes a field of `github` by a computed name is one now.
- **Whether a branch is guarded and which request brought a commit** come from GitHub's own fields, no longer from its
  sentences or the first line of a commit.
- **An answer of GitHub on the open requests that does not read is a failure of the daemon's duty `request-reads`,** and
  no longer a line of its log alone. A new version stops for it, and the team lead hears of one that lasts an hour. A
  limit that is used up is none.
- **A check called `ci` is a check like the others.** A request merges once the checks passed that its base branch requires
  at GitHub. Where the branch requires none, each check that ran must pass. Before, one called `ci` was enough there, and a
  red check beside it held nothing. To let a check fail without holding a merge, name the required ones in the branch's
  rules at GitHub, or in `runs.toml`: `required = ["tests"]` in the `[[main]]` row of the repository lies over GitHub's.
  Then a request into its default branch can also merge by itself where GitHub requires nothing.
- **The build folder of a branch goes with its request:** once that is merged or closed, the next look of the daemon removes
  it. One whose request is still to be opened stays two hours after its last build.
- **The build folder of a merged branch goes in a busy hour too:** the end of each build in its repository removes it, so it no
  longer waits for an hour in which nothing is built there.
- **`co callers` reads a merged request whatever git settings its reader has:** it counts the lines as GitHub does. With
  `diff.algorithm = histogram` it could refuse one that merged whole.
- **A package that names its workspace in another folder keeps one choice of versions:** where the commit has no
  `Cargo.lock`, the one that cargo wrote to the workspace's root is there for each later build.
- **`co callers` answers for a merged request by its link.** It reads the commit that the request merged as against the one
  before it, with the compiler's lints and the call paths. Before, it said to ask again, and no later try helped. Where
  that commit changes fewer files than the request, it says which `--since` to give. A closed one is read from its head.
- **What a lint says keeps its backslashes,** so a printed pattern can be copied, and a line break in it becomes a space.
- **A team lead no longer hears that a request does not merge by itself right after it was merged by hand.** The daemon's own
  merge line stood for some seconds longer, and was judged as if the request were open.
- **A message in Slack that was forgotten before the application heard it is never read,** also where it comes after a time
  offline.
- **`co slack forget` holds for a message that the application still works on.** Its words, its thread and its files are
  neither kept nor sent to the manager when they arrive after it, and the application says nothing to it.
- **A message to a worker's name or to a role is refused,** by `co msg send` and by `co msg hand`. The answer names the piece that
  the worker's chat runs, and how a question beside any row is asked: `<role>/research/<task>/<row or subject>`; for a worker in
  another vendor's program, a row `only <name>`. Team leads and the manager are written to by name as before, and so is everybody
  of a role that no chat in `for` of `exchange.toml` has.
- **What a command says goes to the open row it is about, else to the lead of its task:** a changed plan row, a request that others
  were joined into, a row given back, a replaced decision, a gripe that got a no. A lead hears of a take of a row that named another
  member, of a mend and of a row that somebody else ended. No command offers another member the
  free rows, and none tells a reviewer that another review ended theirs: `co pr state` shows it.
- **A message to a piece that is over, or that nobody reads, names the team lead of its task** in place of "a member by name".
- **An answer goes to the piece that its asker's chat ran,** also where the question names none; once nobody goes on there, to the
  team lead of its task.
- **What answers a message is said by its sender, not read out of its words.** `co msg send` refuses a new message
  without one of these, and prints the same call with each. The daemon refuses it too:
  - `--ask`: an answer in words.
  - `--verdict <link>`, `--link <link>`, `--take <row>`, `--end <row>`, each as often as needed: those acts. The ask ends with
    the last of them. Its reader sees in the first line which ones are left.
  - `--notice`: nothing.
  - An answer with `--re` asks nothing back unless one of these flags says so.
- **An ask whose act can't come any more ends by itself,** as for a verdict on a pull request that merged, and its sender
  reads why.
- **A message stored by an earlier version** ends as it did there.
- **The end of a turn no longer names a notice whose words seem to ask something:** its sender said that it asks nothing.
- **A commit whose Solidity compiler is not installed** says which one and the command that installs it, and nothing after it.
  A sentence on the folders of `[reads]` that the build went without followed before. It now stands only beside a fault of the
  commit itself.
- **A misspelt key of `alerts.toml` or `app.toml` is refused and named,** where it was dropped in silence before. A file with
  such a key no longer loads: take the key out, or spell it right.
- **A file that a change adds is no longer told as one that no code names** where the change's own code reads it, once that
  code is compiled.
- **A changed rule and a new list of files reach everybody at once.** The author hears the end of a round, a team lead the
  ask for the last verdict, and the page and `co next` whose turn it is, seconds after GitHub's files are read. Before, they
  waited for the next change of a task, up to an hour.
- **The index of callers reads a repository that is new to it before it builds others again:** its main branch waits neither for the heads that a new version of `co` reads anew nor for the queue of runs. A head without any index still goes first.
- **A new version keeps the indexes of callers** unless something changed that makes them: the reading of a commit, the lints
  in it, or the form of its file. Before, a change of what only reads or keeps an index had each
  of them made anew.
- **A build that goes on while the daemon is replaced is not lost any more.** The new daemon took away the copy of the change in
  which that build still worked, for `co callers` in a clone as for a push. Each daemon's copies have names of their own now,
  and those of an earlier one go once its builds ended. A build of other people's code that failed meanwhile is tried once more.
- **An update waits two minutes for the first answer of a new version,** in place of 30 seconds, as the trial of a version does. On
  a busy Mac a new program starts slowly, and a sound version was given up at the step `install`.
- **A build that a command asks for is told as next** where nothing goes before it. It is told as after the daemon's own
  builds only while one of these goes on, or while a push of its repository is to be built first.
- **A note on the answer of a command comes only where the call names that command as a word:** a path such as `~/.claude/…` is no
  run of `claude`.
- **What `co note` prints brings no note,** as with `co recall` and `co msg`.
- **A change that brings or changes a `changes/*.do.md` in `co`'s repository does not merge by itself.** It waits for whoever
  merges by hand, with the note as the reason, and `co pr merge --done` answers it.
- **The message that starts a chat with its next piece lies at that piece,** at the row or the review that it names, and no
  longer with the member: a chat that works on something else by then does not read it.
- **A call to a review, the offer of a free row and the word that something waits at a row are addressed to that review or
  row.** They ring a chat that may take it, and no longer name the member as the address.
- **The offer of a free row no longer begins with why its reader is free.**
- **The owner's new decisions lie at the piece that their reader works on,** so the conversation of that piece holds them. A
  worker whose chat runs no piece hears them once it does.
- **The word that an ask is answered later goes to the row or review that asked,** where the ask names one.
- **A notice about a row or a request lies there also where its reader has left it.** One that names no single piece goes to
  the lead of the task, no longer to the member.
- **A page goes live before the checks on its main branch have ended,** where they passed on the same files before the merge.
  A commit just merged is proven by the request that brought it once all of this holds: `ci` and a check named `browsers`
  passed at the request's head, that head held main's last commit, and the merge left its files as they were. A check that
  was skipped or still runs proves nothing, and a red job on main refuses the commit. Without a check `browsers` on its
  requests, a page waits for main as before.
- **`co page live`, the update that lays a page and the merge of a `[[gate.merge.pins]]` line take the same proof,** and the
  pull request that names the page says which of the two it stands on.
- **`co pr merge` goes on over a failed or running check that the branch's rules don't require,** once every required one
  passed. It prints them and asks for no `--read`.
- **`co page live` opens no request for commits that change no file under `page/`,** and says so. The next one that changes the
  page brings them along.
- **`co page live` finds its open request in a session without the owner's login too,** and tells when GitHub does not answer.
  It took that for a request not opened yet, and stopped at opening a second one. Where the open one was closed unmerged, the
  next call opens another.
- **A team lead who took a row that a request carries decides no finding on it,** of whatever task the row is.
- **Nobody who wrote a part of a request is named for the look at the other side of what it shares:** that is asked of a reviewer
  whose approve counts.
- **The message on what a version costs no longer names a part of the daemon that merely ran.** A version's first eight minutes
  are set against each eight minutes of the three versions before, not against their first ones alone. A part that one of
  those versions never ran is also set against the last three stretches in which it ran, up to a week back, and the whole
  daemon is compared without it. `co costs` says which parts those are.
- **A full path through a link to the clone names its file.** What a member reads by such a path brings the whole function
  too, and `co code --in` takes one. Before, both passed over it, as on a Mac for each path below `/tmp`.
- **A PDF in Slack that holds too much is left out before a model reads it.** Claude's API counts its tokens, which is free.
  The PDFs of a message may cost three fifths of `dollars_an_answer`, and whoever sent one that costs more is told.
- **A PDF can't hide pages from the limit of 30** behind comments, strings or objects without a type.
- **`co run add` picks tests by what the compiler finds, no longer by names in the text.** Before, it left out a test whose
  code means something else by a name since the change: a method of the same name on a type that derefs to another, a
  function that a `use` with a star brings in, a test that a macro makes.
  - The list of the change is held against that of main. Where the files have none, the last commit of the change that has
    a whole one tells what it brought, and a change inside the body of a function since then picks the tests that reach the
    function.
  - Where no list tells which tests a change affects, none runs, and the first line of the answer says so and why.
    Push the commit, which gets its list then, or name the test; `--all "<why>"` runs every one.
- **Whoever goes on with a row has all that came for it at once:** the chat holds the print of `co take` and of `co pr state` for
  each open request of the row before its first step: what its member read and did not answer, how far it is, what was decided
  for it, the findings that stand, the verdicts and the checks. Where the daemon does not know how a request stands, the message
  that starts the chat names the command to run for it.
- **`co take` prints what the owner decided for the row by its name,** and of a row that you have the others of its piece too.
- **Asks that wait at a piece are printed in full,** however many and however long they are.
- **A pin of co may name a program that this machine built,** by `built = "here"` beside its SHA-256. Its trial, its merge and its install take that one kept file, and each compares it with the pin and with the record beside it. A program of a release needs GitHub's signed record as before.
- **`co verdict <link> approve --answers -` approves a request in one call.** It reads the answers from standard input, a line each: `held=<component>: <why> (<path:line>)` names what holds, and `<question>=<answer>` answers what the form asks. `--checks` names the checks that passed. `co pr take` prints the call with a blank for each open question, and a refusal the call with what is left; where the form alone takes that, neither prints one. The answers go into the form of the review, so a refusal or a push loses none. A line that answers by number names its commit. A blank left as printed is refused. The reason of `--critical` leaves the form once each check passed.
- **A form names the answers that each question takes.** `co pr take` shows the shape of a finding and of a component. `co pr hand` says of each open question whether it takes a line, a reason, or for a point of the owner neither alone. An answer to a finding shows its empty `commit`, `test` and `stays`, and `test` takes the name of a test. A reason in `cannot` counts beside an empty `shown`.
- **`co pr hand` asks its author for no decision:** handing a request in is the approve.
- **A plan's cells have fixed forms.** A row's `state` is `open`, `held (<why>)`, `done` or `dropped`. `co plan` and `co take` refuse any other text and name the forms.
- **What a row waits for stands in `after`,** divided by commas, and opens the row by itself. `co plan` refuses a new `held (…)` and prints the line with the name moved into `after`. A hold that stands stays.
- **A row that is the review of a request** says so in its files cell: `review <link>`.
- **The last step of a row** is refused for its words no more. `co plan steps` says what one look is.
- **An author is told the name of the base branch** to merge or to open the request from, in place of `main`.
- **A plan gives a row to a member whose rows all wait,** for an answer, a run or a question of theirs, as `co take` gives them
  one. A refused plan names such members among who is free, and so do the counts of a plan's split.
- **An ask that its reader hands on stays the ask of who sent it first** until the answer comes, so its row waits on and its
  sender may take another one. It no longer counts for who handed it on.
- **Under each post of the application in a Slack channel stands "In a channel I read a message that names me, and what was
  said just before it.":** a reply that does not name it brings no answer. In a direct message, where it reads all, the line
  is left out.
- **`co costs` counts a program for its part once it ends,** also where the turn that started it goes on for hours, as the build
  of the callers' index does. A line says what belongs to no part.
- **A line that strangers read already keeps no run from another machine.** The search before such a run passes over a find
  whose lines the public commit holds word for word at the same path. A new or changed line stops the run as before, and so
  does the same line in another file. What follows the line that opens a key is part of the find.
- **A push of a branch that stands on another open request answers for its own change alone,** as its request does: what a
  function grew by in the request below is asked about there. A ready request that is pushed to stands on ready ones alone.
- **A push calls the role again whose check leaves a merge to the company:** the merge goes on the owner's list only once an
  approve at the newest commit lacks that check.
- **A push that answers a reviewer calls them back,** also one whose review no path of the change needs.
- **`git push` counts only the runs that go before its check** when it says how many it waits behind. It also counted the runs
  by hand that were added earlier, which the checks of a push overtake.
- **A push waits for no build that a command asked for.** `co callers` in a clone has the daemon build a commit that nobody
  built, and the lints and Clippy of a push to the same repository waited for its end. That build now stops for such a push,
  and for one that GitHub tells of to an open request of ours, and goes on in its folder afterwards. A commit whose index and
  list of tests the daemon keeps already is not built again.
- **A request whose base was cut off is built at once.** Where a push stopped the build of the commit that a request is
  compared with, its lints said until the end of the daemon's round that no commit before the branch has an index. The two are
  now built as soon as the push has its answer.
- **A push whose base has no index has it read first,** so the compiler's lints say what the push adds. After a new version they
  compared with nothing for as long as one push followed another.
- **The bases of open requests are read in the turn of the next push too,** and a main branch that this version has not read
  goes before the heads of requests that are only built again.
- **A merge that waits for its build alone no longer stands behind pushes:** its head is built before the next one
  whose base is read already.
- **`git push` has its commit checked before it sends a branch,** where another machine takes the runs of the repository. It
  waits for the run of the queue that checks the commit, says which check it waits for, and prints in the same call what
  Clippy found, what the lints found, each test that failed, the ways to the changed code, and whether the commit was pushed.
  All checks run, also where the first one fails. It succeeds only once the commit is pushed, so `git push && gh pr create`
  works.
- **A push that is cut off goes on,** also where a session ends its call with all that descends from it, and a message tells
  its end to the member who started it. Who read the end in the call gets no message.
- **`co pr join` and `co pr design` wait for the checks of their push too,** and then end in the same call.
- **A newer push takes the place of the one under way,** and names each branch that nothing sends any more.
- **A forced push that was checked overwrites no commit that came to the branch meanwhile.**
- **`co pr diff` tells a reviewer what passed on the commit before its push,** or why it went unchecked.
- **A push whose checks had nothing to run says so,** to its member and to a reviewer.
- **The settings of a new company let the queue start Clippy.**
- **A push that is to be checked takes no `git -c` and no address with a sign-in in it,** since the queue writes its words
  down. A sign-in belongs into git's credential helper, a setting into the clone.
- **The owner's stop and the check of a push from a review's conversation go by the address that git sends to:** a remote that only
  `git -c` or the user's settings name, and an address that `insteadOf` or `pushInsteadOf` rewrites, are placed as git places them.
  Where git rewrites an address at GitHub to a host of the user's ssh settings, the stop goes by the address as it was written.
- **A request whose reviews were all given on its push merges without another verdict.** `co pr state` said that it had no
  approval, and it waited for a second review of the same commit.
- **A push waits for a machine that is away no longer than `push_waits` says, however many runs are added meanwhile.** The
  time counts from the end of the last of its checks which that machine took. A check that only asks the machine again
  starts it no more.
- **A push says so where a signal ended git.** Before, it came back refused with nothing that told why.
- **What a push would send is asked without its push options** (`-o`): with them git was ended now and then, without a word.
  A remote that takes none now refuses at the push itself, after the checks.
- **`git push` counts the runs before its check as the queue does:** without one that the other machine did not answer, and for a
  check that waits on this machine it says that it waits, not that it is next.
- **A push says that the lints did not look** where this machine has no build of its commit, since the build failed or took
  too long and the other machine ran Clippy. It goes all the same, and its request stays a draft until they looked.
- **The checks of a push take one place of the other machine:** the commands of a step in `push` run there one after another,
  in one job. Each goes on where one before it failed. Each keeps a run of its own with its result, its log and its rewrites
  for `co run mend`, and a refused push names the one that failed. `co run list` says in the job of which run it is. Taking
  one of them out takes the others out too. A repository with a script under `away` gets a start for each, as before.
- **`git push` prints what a step found before it names the next step.** A step that began at the wrong moment was named first.
- **"Not pushed" no longer says that the stop was not asked.** The run of a push asked the stop for the member who pushed, and
  then started a `co git` that asked it again without a session.
- **`git push` says when it was not needed:** it only takes the main branch in, and nothing conflicted. It goes all the
  same.
- **The stop of a push finds the repository behind each address of its remote,** also where git pushes to a part of them alone,
  or where an empty address takes back those before it.
- **A push waits for the reading of its own commit and of the commit of main that it changes, side by side,** where a build
  server reads for the lints, and no more for a head whose merge waits: that is read after its answer. One reading of main
  goes on at a time, so a commit of main that was not read yet waits for the one before it. Where one of the two commits has
  a submodule, they are read one after the other. The server reads four commits at a time in
  place of one, once the daemon brought it the program of this version. The daemon's log tells how long each reading and its steps took.
- **A push waits for one base of the open requests, not for all of them:** the others are read after it. A base that gives nothing
  for now is tried after one push and then left to the daemon's own round.
- **A set of `questions.toml` may take `approve = true`:** a reviewer is asked its questions at each review, and only an
  approve waits for the answers, given at the head it approves. A verdict with `changes` goes through without them.
- **The key `closing` of `questions.toml` is gone:** a file that holds it is refused. A set without a `role` and with
  `each_review = true` asks every reviewer.
- **A question for each review is answered at each head:** an answer to a question of a set with `each_review`
  counts at the commit it was given for. After a push the reviewer answers it again before the next verdict.
- **A question from the chat waits until the team ends it.** It stays however old it is, and it comes to the manager again where
  its message was marked with `co msg taken`. Its answer also ends the ask of whoever it was handed on to.
- **An unclear message** that no source answers is told so, and does not go on to the team as a question.
- **`team_an_hour` below 3** in `slack.toml` reads without a line for `team_kept_for_writers`: all of so small an hour is then kept
  for those who give tasks, and 0 passes nothing on.
- **A question that the application passes on reaches the manager as a quote.** The daemon judges the asker's right, the words
  and the hour's bounds itself. The words stay beside the tasks from the chat, and `co slack forget` lets go of them,
  as of the talk before a question once a message of that talk is forgotten.
- **`co slack say S-… --body-file -` answers it.** The first call posts nothing: it prints who will read the text, and the
  command with `--post` that posts it. `--proof <link>` adds a pull request of a source that tells of its requests.
- **An answer stays** where it holds a credential, a link, a record's number, a member's name, or a task or a repository that
  the reader is not told of. The refusal names what it found.
- **`co slack drop S-…`** ends a question without an answer.
- **A question at a research that one member takes on brings no second chat there,** also where a chat set out for it at the same
  moment. Who asked it does not take it on while another member of the role can come.
- **`co next` answers also where the moves of the chats do not read,** or one of them ends meanwhile: it names no such question then,
  and the daemon's log says why.
- **A member that answers a question beside other work is asked to end its background commands** when it is put to rest.
- **The answer to a question that was asked from a research, a row or a review of its own conversation lies there,** also where the
  asker has another row. It went to that row before, where nobody read it.
- **`co slack ask --file questions.toml` puts questions to the Slack application's answerer without Slack.** Each is
  sorted and answered from the sources, rules and settings that serve now, as for somebody in a channel, on your own
  sign-in to Claude. It prints the answer, its proofs and its tokens, and why an answer was held back.
- **A `[[question]]` brings its own `thread` and `page`,** and `--folder` adds text files for all of them. A mistyped key
  or a page by a taken name is refused, and the command fails once a question could not be tested.
- **A question at a research that nobody works on calls a free member of its role as it is sent.** Before, up to a minute
  could pass first. Whoever worked on that research last comes first, where they are free.
- **`co msg send` says who goes on with it,** in place of "nobody works on it now, so it waits there": the one member who can,
  or those of whom the first free one does. A notice alone has nobody come, so there it says the same as before.
- **A question at a research reaches a free member also while a command runs in the background of each free chat.** It lay
  there until one of those commands ended, and nobody was told. The member of one such chat now hears of it at once, and
  `co next` names it to every free member of the role.
- **`co take <role>/research/<task>/<name>` takes such a question on** in the conversation that the chat runs, beside what it knows.
  Without it the chat still goes there by itself, once nothing runs in its background.
- **`co msg send` says so** where it names who goes on with a question.
- **The daemon asks git only about what moved.** A main branch that no push named is not fetched again within the hour, the
  text of a file at a commit is read once, and so is the table of AWS accounts at each commit of main. Branches of a copy
  are read from its own files. Without the App's events a main branch is fetched as often as before.
- **A plain read or search brings the whole functions** also where a name of the shell holds the commit, the folder or the file,
  as in `H=1a2b3c4; git show "${H}:src/main.rs" | sed -n 1,40p`, and where `git grep` searches a commit. What was read at a
  commit is told with it. A name whose value the command does not tell brings nothing.
- **A read of a file at a commit in the daemon's copy of a repository** brings the whole functions, as one in a clone does. So does
  a plain read beside a call of `co` that prints no code.
- **`gh pr ready` keeps a request a draft while a push to its branch is still checked,** and names the run. A draft that waits
  in line for its place is marked ready only after that push too.
- **`co pr join` asks once more right before its push.** Where the draft turned ready during the checks, or the request merged,
  closed or is about to merge, nothing is pushed, and the member reads what to do next.
- **What each test runs is recorded for a repository whose Rust code stands in a folder of its own too,** such as `rust/`. The
  recording failed there. Of two such folders none is taken, and it says so.
- **It is recorded with the compilers of Rust that build on LLVM 22 too,** such as 1.97. Their counters stood in a form that the recording did not read.
- **In a repository without `.config/nextest.toml` the tests are recorded one at a time.** Side by side those made for one
  process got into each other's way, and one that hung kept the recording from its end.
- **`co settings check` names a recorder that may not start:** a `lanes.toml` that asks for records by `[record]` while a
  list of `programs` lacks `co-recorder`, the program that makes them.
- **A step that is refused over unread messages leaves them unread** in a Claude Code session: the refusal names each with its
  sender, and the hook behind the call brings the text. Before, `co` printed the text with the refusal and counted it as read, so
  a message was lost where a script had sent that output to a file. `co hook failed` now brings unread messages as `co hook
  post` does. A caller without hooks, as a terminal, still has the text printed with the refusal.
- **A member that runs another vendor's program starts again after an update:** where launchd refuses to start its
  launcher, since the program it was loaded with was replaced, the daemon loads it anew within two minutes. If that fails,
  the manager hears it once, with the line to run by hand.
- **A first `co pr link` whose `--look` is refused writes nothing,** neither the link nor its decision.
- **A chat that is lent a conversation hears at once of a hold that lets some rows go on, and of rows let go on later.**
- **The real author of a request that another member linked by mistake may say `--look` and `--decision` in the link that corrects
  it.**
- **A conversation is told each new decision once,** also what its member heard in another one. One that begins empty, or that `co`
  has not told any yet, hears of all that hold: a line with their count where they are many. So does one whose first row another
  member took.
- **A chat that keeps one conversation for all it does, as a team lead's, is asked for its branch once,** also while the staff log
  does not tell its conversation.
- **Of other people's code whose manifest cargo refuses,** `co callers` says that, and no longer that the code does not
  compile without a network.
- **A crate that was not read since the sandbox refused its build script says so.** Of other people's code it said only that it
  does not compile here. Now it names what a script may do: write to its `OUT_DIR`, without a network.
- **A message of the watcher names the duty that tells it,** and the row or the message that it is of. The rehearsal of
  a new version counts by that, so a reworded message no longer stops a version. A duty that the rehearsal does not know
  may send ten messages, however many rows it names.
- **A review knows a renamed file by its new name:** a later `co pr take` no longer says of such a file that the change leaves
  it as it was. A caller in it is told among the callers that changed too where the patch shows its code, and else on a line
  of its own.
- **A request that another open one stands on merges by a merge commit:** the approves of the one above then still count, and
  the main branch goes in there without a conflict. It holds where `conflicts_ahead` is set and the repository allows a merge
  commit; the merge line names the method and the request above.
- **Whoever's request stands on one that closed unmerged reads the command that moves it to that one's own base.**
- **One judgement says whose move an open request waits for:** the board, `co next`, `co pr state`, `co pr take` and the page
  all read it. The author hears once of each new thing that they clear, with all else that keeps the request, and whoever
  merges it by hand once nothing else is missing: the managers where a path of `by_hand_paths` leaves it to them. The
  notices "CI red" of a required check, "Every review is in" and "Your merge line does not merge by itself" are gone for it.
  `co run list <id>` says that a message tells the end.
- **A request that its reviewers send back stays with its author while their chat is on it.** Before, `co` gave its rows to
  whoever was free as soon as the author had begun another row too, though they had come back to mend the request.
- **A row given back with `co leave --back … --request <member>` is offered to that member alone at first where their chat is on
  it,** though they have another row in work, and `co take` gives it to them. Before, the offer passed over them.
- **A request of texts alone that goes into another branch is read again.** Its last commit may then hold code of the branch that it
  left. The lints held such a request until somebody pushed.
- **A request that lacks a review, with neither an open seat nor a reason, is told of:** the lead of its task is asked once
  after 20 minutes, and the ask for the verdict that it names opens the seat. The trial of a new version names such a
  request, and says of how many it could not know.
- **A pull request at whose last commit GitHub runs no check, and requires none, merges once its tests passed on this
  computer:** `co run add` runs them, over exactly the files of that commit, as before `co change merge`. Before, it
  merged untested. `co pr state` has a line `tests:` with the runs, or with what is missing and the command for it. It
  holds where `approvals.toml` has a row `[[gate.merge.tested]]` for the repository, or the one with `repo = "*"`.
  Without a row it merges as before, and `co pr state` and `co change merge` say that no test was asked. The owner may
  merge it all the same by their button.
- **What the lints find in a change without a pull request reaches its author,** once for each commit, with the question
  of each lint. Before, they heard only of what a lint refuses. For a pull request `co pr link` tells it, as before.
- **A member at rest is left alone by the time of its rows:** it is asked nothing about them, a question from before is taken back
  and comes again once the rest ended, and no moment of the rest counts as time used or as quiet, whenever it began and ended.
- **`co staff rest <member> --end` and a larger `co staff size` tell the member which rows go on.**
- **A member at rest with a row and a review gets to the conversation of the review,** which it still ends.
- **`co staff list` leaves the move with a member who still has to ask the owner about a point,** where it said `other work`.
- **A member put to rest sleeps at once, also with a row in hand.** The row waits until the rest ends, or until the plan
  gives it to another; `co staff rest` and `co staff size` name each. Only an open request, or an answer that the member
  owes, still keeps it awake.
- **It is asked to end its background commands first.** The end of each woke it. Both commands name what its chat still
  runs, and send it the ask before the rest begins. The end of a turn at rest names what runs then.
- **A member at rest is asked nothing about the rows it holds**: not at its turn's end, nor for a summary, nor because a row
  shows no work. The time of a rest counts for no quiet of a row.
- **`co staff rest` and `co staff size` go through where the commands in the background of a member's chat do not read,** and say
  whose.
- **`flags-for-one-state` leaves out a flag that is worked out of another one and of something besides, where both can hold.** In
  `can = focus && !zoomed` both `focus` and `can` are facts of their own. A flag that denies the other one, as `open = !closed` or
  `can = !focus && !zoomed` does, is still told with it: the two can never hold together.
- **Who wrote a part of a change and reviews it apart from that work answers anew** the questions of the role and the traces, not only
  the other sides of a bond: what they answered from the work stands for the work alone.
- **An approve that a member gave as a peer stands for no review once the request is theirs,** also where the merge table lets an
  author's own approve do so. What that review missed is asked of them as of any reviewer.
- **`git push` is refused in the conversation that was begun for the review of the same request,** and `co pr take` gives who wrote a
  part of a change its seat only in that conversation.
- **Who wrote a part of a change is asked all traces in the review apart from that work** after a push too, also where they read the
  same commit from the work before.
- **From the conversation that was begun for the review of a request, its author brings no commits there by `git push` or `co pr join`:**
  `git push` asks git what it would send, so `@`, `:`, `heads/<branch>` and an upstream of another name are refused as the branch
  itself, and so is a push to an address that names no repository of GitHub. `co pr join` is refused as `co pr hand` is.
- **The owner's stop reads `@` and `heads/<branch>` as the branch they stand for,** and says of `git push <remote> :` that it can't
  place it. A held branch named beside the `:` is refused, and where a push goes is read with the options that it gives git.
- **An approve that a member gave as a peer, before the request was theirs, names them no more among its approvers.**
- **A review names the command that reads its code:** its text begins and ends with `co code --at <repository>@<commit>`, which
  works in any folder, and the message that starts a reader has it too. The daemon fetches the commit into the copy that readers
  open before it prints the review, also right after a push, so nobody looks for a clone.
- **`co pr leave <link>` gives a review back:** its seat is open to the role again at once, and no longer once its time ends.
  Who gave it back hears of it no more at that commit and may take it again. `co change leave C-0001` does the same for a
  change. Who alone can fill a seat keeps it.
- **`co pr take` prints the code around a change whole,** in place of three lines around each call: the functions that the
  changed ones call, the direct callers, and the types that the changed functions and the callers that stand whole name. `callers_whole` under `[printed]` in
  `reviews.toml` says up to which step up the call stack callers stand whole: 0 for none, 1 for the direct ones, as without
  it, and so on, or `"all"`. Each one above comes by the place of its call, with the
  command of `co code` that prints it. `co pr take <link> --callers <level>` takes another level for one
  review. What uses a
  changed type or constant stands there by a line each, as many as an eighth of the free room takes. A constant that holds
  a function counts as a function. A review takes at most 150,000 tokens. Past that what only unchanged code names comes by
  a line each, then the callers from the farthest step on, and the text says from where on; the change itself is never cut.
  `tokens` and `tokens_per_1000_characters` under `[printed]` set the bound and how tokens are counted.
  The first line names tokens in place of characters.
- **A team lead's `co pr take` prints what the change is for, the change, what was found before and the form,** and names the
  command of `co code` for the code around it. `--callers <level>` brings that too.
- **A review comes in the fewest parts:** a part is full up to 2,000 characters of what a session shows, and a file goes over two
  parts where that saves one. The form of the review stays in one part.
- **A verdict has a request read from GitHub again before its next reviewers are called:** nobody is called for a commit whose
  successor was judged already, also where GitHub's event of the push never came.
- **`co pr take` writes the form of the review to a file, and `co verdict <link>` hands it in.** The form holds the head, the
  earlier findings and the author's answers to judge, the questions, the traces and the other sides to answer, the checks
  that the merge asks for, and the files to come back for. Each judgement in it is empty: a form with gaps records nothing,
  and one refusal names them all. After a push the form is brought to the new head and keeps what still stands there; the
  take and the refusal name each finding whose file changed. A second `co pr take` at the same head writes the form anew with what is
  asked by then and keeps all that is filled in.
  `co verdict <task> <link> --findings <file>` works as before.
- **A chat that comes to a review finds it printed there, also while the daemon is busy.** The take read the staff as it was before
  the chat came, whenever something else read the staff at that moment. It then said that the review goes on in another
  conversation, and the reader had to fetch it. The asks that wait at the review are laid with it then too.
- **A stop of the daemon right after a review was laid in a chat leaves it known there.** What is written down of it is stored
  before the chat's file is written, so the reader's next take prints only what is new.
- **A chat that is ready starts before a review is read.** The daemon starts the chats that go on with a row or sum up a stored
  conversation first, and opens each review in a pass of its own.
- **`co pr take` prints the change under review itself,** in place of the names of files: the ask, the whole diff with
  each changed function and each deleted file, the callers, the tests, the small files that the change names, what its
  functions use, and the form. No line of a file stands there twice. The first line names its size. It prints 30,000
  characters at once. Where the settings of Claude Code raise `bashOutputMaxChars`, put the same number into
  `CO_OUTPUT_SHOWN` under their `env`: it prints as many then, up to 128,000; what is longer comes by `co pr take <link>
  --part <n>`, whose commands the first part names. The form names each part that was not printed, and a second take at
  the same commit prints the ask and the form alone. A reviewer asked again gets the whole change where another's
  `changes` stand. Of the decisions it lists those of the row, and counts the others with the commands that print them.
- **A long function no longer takes the others of its list out of a review.** What the change calls and the types that it names stand
  whole one by one, as far as the length of a review has room; a line stands for each of the rest, and the heading says how many
  those are. What the unchanged lines of a changed function use goes before the types that they name.
- **`co verdict --findings` names every wrong or empty field of its file at once,** a line each. It named the first alone, so a
  review was handed in once for each gap. Of a finding and of a component it names each field too, and what a missing one takes.
- **The form of `co pr hand` says how a finding and a component are written,** as that of `co pr take` does.
- **A finding or a component with a key that `co verdict --findings` does not know is told of its other wrong fields too,** in
  the same refusal. A component that holds, names a finding and says no why is told of both.
- **A review names the command that prints the code it leaves out:** `co code` where the repository has an index, also right
  after a push, and `git show` where it has none or the file is no code.
- **`co code --at <owner>/<name>@<commit>` with the beginning of an id says that it takes the full one.** It told of a clone
  that lacks the commit.
- **A review that opens while the copy of its repository is fetched takes nothing from it.** One at a time writes to a copy,
  the opening waits 10 seconds at most for each step there, and the head of each open request stays in the copy.
- **A review that opens by itself reaches a chat whose conversation began a moment ago.** Its seat bears the time at which it is
  given, and no longer that at which the look for a reader began.
- **A review that lies in its chat within the second of its seat costs its reader no time:** the first take reads it, and is no
  request for longer.
- **A review opens by itself in the chat of a free reviewer:** a member with nothing in hand, whose chat changes its
  conversation, has the seat and all that `co pr take` prints without a command. The same goes for one whose turn just ends,
  and for a reader called again after a push. Who has work in hand still hears of an open review and takes it.
- **A review is laid without reading every old answer of its task.** Which questions a reviewer is asked was picked from the answers of all requests of the task, read while everybody else waited to write. Now only the answers of the request and of those for the same row are read.
- **The head of an open request stays in the copy of its repository also while the open requests are not known,** as after a
  start of the daemon. A fetch of the main branch let go of it, and `git show` failed in the middle of a review.
- **A review names the daemon's copy at each file that git prints,** so its reader needs no clone.
- **The opening of a review leaves the tidying of a copy to its owner.** A tidying that outlived its fetch could run beside the
  next one.
- **A review says at its start how its request stands:** whether it merges and how its checks ended, what the owner said for its
  row in his words, and the last commits before the change of its first 40 files, with how many others stood there before it. Its
  end names a copy of the repository that holds the commit, so a file of it is read there without a clone. A push and the end of
  the checks come to whoever still reads it.
- **The first lines of a review say which changed functions have all their callers in it,** so that nobody searches for
  them again. Where callers are left out for the length, they say how many, and that `co callers of <link> --names` prints
  them. A caller that changed too gets a line of its own under "Who calls what it changes, whole".
- **A chat that goes on with a review has it before its first call.** Where chats change their conversation by an exchange, the
  daemon runs `co pr take` for the reader and lays each part into the conversation as a call with its result. One that comes
  back gets what is new since its last look, and the whole after a summary. Where the change can't be read, the reader takes
  the review itself, as before.
- **The owner's page can show the chat of a reviewer's session while they review** (`page.review`): what they were asked,
  what they write, and one line for each thing they do. It begins when they take the seat and ends with it.
- **It never shows** commands, outputs, the contents of files, thoughts, or the text of messages about other work. Each text
  goes through the page's judge, and one that it refuses stands as held back. A reviewer who has work beside it that the page
  never names is not shown at all.
- **The ends of a reviewer's runs of one row come in one message**, whether or not `--row` named it. A run with `--row` was kept under
  the role `reviewer`, the others under `developer`, so they came as two.
- **`co run mend` makes the safe rewrites of the daemon's own Clippy too:** a push that it refuses names the command, as one
  that another machine refuses does.
- **A role's word on a change is read from its reviews alone,** its checks included, as its votes are.
- **The changes that a round of reviews asks for reach the author in one message.** It comes once every seat has its verdict, 15
  minutes after the first `changes` at the commit, or with the author's next commit, and names the seats that are still open. `changes`
  that come later are told two minutes after the last of them. `co verdict` prints this in place of sending the message itself.
- **The message that tells an author what reviewers ask names the summary of the request's row,** where one was written.
- **`co github` says why the round over the open requests asked GitHub,** a line for each query: `graphql MergeState: 120 for
  a check, 40 for no event tells`.
- **A member's word that a done row does not work counts whole or not at all:** the lines of `co look fails` in their order, each
  once. A garbled last number of the queue holds no merge up any longer.
- **A small free row joins no take of the member who gave it back last.**
- **A row that comes back to a member is named to them again as their next piece,** also on the same day.
- **`co next` names each row that you took and for which there is no request yet,** with the command that goes on with it. One
  that waits for another row or an answer, or is held, is left out. One that waits only until you ask the owner about a
  point stands there with the command that asks him, also once it has a request.
- **A conversation knows only the rows that it was begun for or given.** A link, a hand-in, a verdict and `co look later` on another
  row count no more: the next `co take` of that row goes on in the row's own conversation, or in a new one. Rows taken together,
  and one taken with `--joins`, stay in one.
- **A stored conversation is kept by what it was begun for.** That of a review takes no more the place of a row's own.
- **A stored conversation that lies under the name of another action is put right,** once for each store, as the daemon starts.
- **`co summary` of a row is its last taker's alone.** A line that a member wrote of its own chat let it write over the summary of
  another's row, and so did one that a team lead or a manager handed in past the command. The daemon takes neither, and no line of
  what a chat was given, or of which conversation it runs, that is dated ahead.
- **A chat at rest is asked for its summary once in a pause,** also where a tool call follows the summary.
- **The row for what a merge left open names no feature.** It took over every feature of the merged request, and its author was asked
  how it builds each point of them.
- **A row that is taken again is what its member's chat holds,** also where the chat was given a review in between.
- **A row that a link takes stays with the conversation that linked its request.** Where `co pr link` or `co change open` took a
  free row, the next `co take` of it began an empty conversation, away from the one that wrote the change.
- **A second `co take` of a row goes by what the first one said.** Each row of a piece that goes on in another conversation
  still does, and the member that the row named hears once that it was taken.
- **The next row after an author's review of its own request begins in a conversation of its own,** where the review had one.
- **No chat goes on with a row that ended before it got there:** a row that a team lead drops, ends or takes back after its
  take is nobody's next piece any more. The member's chat stays in its conversation, and so do the rows taken with that one.
- **A free row that nobody took goes to the next members only once the daemon knows who works on what,** as after its start while
  GitHub does not answer.
- **A rule of several files says each one that reads** and names each that does not. It said the missing one alone.
- **A run that the other machine ends at its limit of memory or time says which limit it was.** It ends there: it does not
  begin again, and it does not go to this machine. A build that a missing package breaks there is a failed run like any other,
  and its output says why.
- **Only a command that runs `gh workflow run` has you told of the run whose link it prints.** One that merely holds these words, as
  a search or a note does, counted too.
- **A run on another machine says how many tests ran by the report of the test program,** and no longer by a line that a
  test may print: nextest and Playwright write one. Forge, and cargo's own runner, are read by their text, and only while
  they run. The message of the run's end says the same number as its output.
- **Without a report the number is "not known",** where it said 0 or nothing. A commit whose browser tests do not compile
  fails there, and is not run again here.
- **A build lacks a package there when cargo says so,** which is asked after a failure. The word `offline` in a log decides
  nothing, and a manifest or a lock file that is wrong fails the run.
- **Of a guard taken out, forge's `--json` says which test noticed it.** Two contracts with a test of one name are told apart.
- **A run on another machine leaves sooner:** `co` starts fewer gits to find out what may leave. It lists the files of a commit
  once a run, and asks for several answers in one call.
- **A run on the build machine compiles what its change touches.** Where that machine has built a newer `main` than the
  branch stands on, the run is of both merged, as GitHub's checks are, and its log says so. Before, the branch took back what
  `main` had gained, and nearly every crate was built again. Where the two do not merge by themselves, the branch runs as it
  is.
- **A run on your build server gets only the files that differ, over one connection.** The server's own `co` takes them as a pack
  of git's and starts the command: `co server run`. Each run has
  its folder, its lock and its limits. The daemon builds that `co` there for each version. The run's log says
  how long the folder and the files took. The files of submodules count as the repository's own.
- **A run on the build server starts sooner:** its machine starts without an initrd and without services that no job needs,
  and the call to the server goes out while GitHub says what it shows.
- **A run of a commit names a git that is too old.** `co run` and `co callers` say which version they found, that `co` needs
  2.42 or later, and what to update on a Mac. Before, the run ended with git's own usage text.
- **A run whose Rust toolchain is missing says so, and which command installs it.** Where `[lock]` of `shell.toml` keeps rustup's
  toolchains from a member's commands, `co run add` reads the repository's `rust-toolchain.toml` and refuses a cargo run on this
  machine that lacks the toolchain, a component or a target. A run that waited is looked at again at its turn. Where the lock
  closes nothing, rustup fetches the toolchain as before.
- **A run in a clone that never stood on a commit leaves for the other machine.** `co` read the log of `HEAD` there, which git
  refuses, and the run ended with "git does not read the commit". So the daemon's recordings of what each test runs never began.
- **A run of `co run add --commit` finds its programs in named folders alone:** `~/.cargo/bin` and `~/.foundry/bin`, each
  where `kept` of `[lock]` in `shell.toml` keeps it and all that its links lead to, Apple's compilers and macOS's own. A
  program that none of them holds ends the run and is named.
- **Of its caller's variables it gets the user, the language, the terminal and the time zone.** The run makes its
  temporary folder itself, and it goes with the run. The git that lays its files reads no user's settings. The output names the folders and each
  variable that it does not get; one that a test needs goes into `env` of `[copies]`. Without `[lock]` such a run takes
  its caller's, as before.
- **A run of a commit on macOS names the macOS that its compiler builds for:** a C build script no longer asks Xcode for it,
  which took minutes on a busy machine.
- **The end of a run reaches a chat that took several rows at once.** It is told at the row that the chat took last, still has
  and has not ended, or at the one that `--row` names, also where the chat was given a review after it. It went to a team lead
  before, where nobody had typed `--row`.
- **The end of a run says why it failed.** Under each of its first five places stand up to eight lines of the output, such as the
  two sides of a comparison, and it says how many it leaves out. `co run show` and `git push` print the same.
- **`co run add` names no output any more.** It says that a message tells the end; that message names the output, and so does
  the one that a run may hang. `co run show <id>` prints the end too, once the run is over, also to a
  caller that gets no message. Such a caller is promised none, by `co run show` of an open run neither.
- **`co take` prints what the reviews of the row's open request still ask,** of every round, and the plan's line of each row that
  it was to wait for, one of another task too. A row taken with `--with` prints its own.
- **What others ask to change is listed with its severity,** as other open findings are.
- **The end of a run is told also after its record failed to read once.** With too many open files, say, the notice went
  missing for good; now the next pass looks at the run again. A log that does not read costs the notice no more than what
  stood there, and the notice says so. A push of which co can't tell who reads its end keeps no other notice back.
- **A look at the queue reads small files alone, however many tests a run keeps to:** the names of its tests lie in a file
  beside the run's own, each once, and only the process that starts the run or sends it opens that file.
- **`co run add` starts with any number of tests.** The process of a run is given its number and reads the rest from
  the queue, where the names of the tests stood in one argument, for which macOS and Linux have a limit.
- **A run on this machine starts the daemon's copies of cargo and forge** where the lock keeps the folder of the originals
  from being written by its member, as `co cargo` and `co forge` do, so a lock whose `outside` names the originals no
  longer ends it with "Operation not permitted". The toolchain is the one that `cargo +<toolchain>` names, else
  `RUSTUP_TOOLCHAIN`, else the repository's file. Where the lock closes the shared registry to a member, the run unpacks
  crates into the sessions' own CARGO_HOME.
- **A merge takes the newest run of its tests for proof only where every newer record of a run was read.** Past one that does not
  read or is gone the end is not known: the merge waits, names that run and prints the command for a new one, whose end settles it.
- **A run on your build server that its neighbours left no memory counts as lost, not as over its limit:** three or more runs can
  together take more than all may. A run can no longer raise its own limit.
- **A run on the other machine waits in the queue while another one has the folder of its branch**, so runs of other branches take the
  place. The checks of a push run in the folder of the branch that is pushed, whichever one the clone stands on.
- **A search with `-A 1` behind a read of a file at a commit** brings the whole functions, as one with `-A1` does. Beside a program
  that reads `src/*.rs` in the folder, such as `cat`, a read at a commit brings none, since a line may be of either.
- **A search by the Grep tool brings the whole functions too.** With `[plain_code]` in `triggers.toml`, `co hook post` adds to its lines what it adds to those of a `grep` in a shell: each function around a hit, whole, and the code of a searched name. An answer that lists files alone brings none. Claude Code shows 20,000 characters of such an answer, the tool's own included, and what goes past them is named.
- **`co code "<text>"` answers as a search does, and with the functions:** first a line for each place, `file:line` and the line
  itself, then the whole functions of these places while there is room, code before its tests.
- **`co code "one|other"` looks for either,** read as `git grep -P` reads it, and `one\|other` as `git grep` does. Lines that hold the
  text sign for sign stand first. Without a `|` a text is still looked for sign for sign.
- **`--in` keeps to names and texts.** A file or lines of one beside it are read wherever they lie; before, the whole call was
  refused.
- **Who has a review keeps the seat though a version words the call otherwise:** the seat goes by what the ask is, the
  watcher's call that a verdict on the change ends, and no longer by its text.
- **`copied-block` asks about a second block between two files that share one already.** An edit of a shared block, which may
  cut it in two, asks nothing.
- **A second press of one merge waits for the first, for a minute at most, and reads what came of it.** The daemon met a member's
  press of the same request, took the merge for one that nobody had started, and turned merging by itself off for all
  requests. A merge that another account of the company made, at the commit and into the branch that were pressed, counts
  as done.
- **The trial of a version, and each command that `co` prints, say with `--ask`, `--notice` or `--re` what a message asks.**
  A later version refuses a new message without one.
- **A request that its reviewers send back goes to whoever is free** where its author has begun another piece by then. Its rows
  are offered again, and `co take` gives them together with the request, the findings and the summary. The author hears that
  somebody else goes on and stays with the new piece. A request that is its author's only piece stays with its author, and so
  does one with a row that `only <name>` keeps for them.
  Until somebody takes it, its author hears of no conflict and no failed check of it: whoever takes it does, also
  of what failed before. The take is refused where a hold or an open question stops one of its rows. `co pr link` takes no
  single row out of such a request and names the `co take` that gives them all; where one row is left open, it links.
- **A server that gives members no tools is told to one team lead once.** The message names every member whose session lacks
  its tools and what the server answered. The next one comes only after every session had them. Before, the manager and a
  lead heard of each member alone.
- **A build server keeps its old firewall and sign-in settings where the new ones do not come into force.** They were taken away with
  the new ones, so the machine was open after its next start.
- **A new build server takes the old one's place also where its public key file is missing.** `ssh-keygen` that was cut off left only the
  private one, and each further `co server prepare` failed.
- **A run with `--server` ends after three tries in a row at which the program that signs in to GitHub failed.** Its end says what
  that program said, such as that it has no access to the repository.
- **Lost events of GitHub come back within minutes:** once no event came for five minutes, the daemon asks GitHub for
  those whose delivery failed. It asks again while the silence lasts, and once more after the first event that ends it.
  The log says how many came back, and why it asked.
- **A commit that names one file at very many paths is refused in moments:** git looks up the size of each file once, not
  once for each path, before a checkout for the call graph or the lints.
- **A sleeping member hears of its notices:** a notice of a member or a person that lies unread for 30 minutes wakes a
  member whose session is down, once. One whose session runs is never rung for it, and one at rest or without a plan is
  left alone, as is one in another harness than Claude Code. Asks wake first.
- **What `co` tells of a question wakes nobody:** that it is on the owner's list, or that somebody took it back.
- **The ringer's log names a ring that nothing heard.**
- **A repository that is new to the index of callers is read first after a start of the daemon too:** the first pass knew no
  main branch yet, and built all other heads again before it.
- **A member reads at each start how its open requests stand:** whom each waits for, its head, its checks, whether it merges, what
  is missing and the verdicts, from what the daemon keeps, so GitHub is not asked. A team lead whose start shows what goes on
  has them there.
- **A conversation that no chat runs is summed up before its cache ends too.** Where `exchange.toml` and `summed_before` are set, a
  chat of the same role with nothing to do gets it for that one turn, writes how far its rows and reviews are, and has its own
  conversation back. It is a chat that nobody typed into for ten minutes, and never that of who wrote the change under review.
  With no such chat nothing moves. Whoever takes the piece meanwhile goes on in its conversation once that turn is over.
  A person who types into that chat meanwhile is answered in the lent conversation: the chat is told when that was, where the
  words lie, and how to find them once another chat goes on there, as soon as it has its own back.
- **What a cut build left goes on its own:** one whose files can't be removed, or whose program does not end, no longer
  keeps those of the other versions there. The log names each that stays.
- **A list of open requests that is asked for no longer fails no more:** the team lead who heard that it fails hears its
  end, once nobody works in the repository or the account leaves the settings.
- **`co summary` names the row that it wrote once.** The line that said so named its task twice.
- **`co settings check` fails on a table by which no lock is laid:** it only told of one, so it could merge.
- **`co lock off` makes no spare file beside the switch,** whose name a path kept from the readers could close.
- **A new reason of `co pr hand-up` stands everywhere:** it goes into each task that holds an older one too.
- **`co take <task> <row>` prints what a member said as it let the row go once:** in the row's summary, and beside it only
  where the summary is older. Of an open request it says that its files are not known, or that it changes none.
- **`co take <task> <row>` prints how far the row is:** its summary, and for each open request what that waits for and the
  files that it changes. An empty conversation reads the summary of each open row that it can go on with at its start.
- **`co slack done S-…` ends a task from Slack that the manager did at once:** its thread reads "It is done.", and it comes
  to nobody again. Before, `co slack drop` told the thread that it was not done. What `co slack say S-…` says after the end
  still reaches the thread.
- **A task from Slack comes to the manager again until it is opened, dropped or cancelled:** `co msg taken` alone ended the
  ask before, and nobody was asked for the task any more. Its end takes the ask off the list by itself.
  The message brings what was added to the task since, and comes too where the task's own words were forgotten.
- **A task takes several messages from Slack, each with a row and a thread of its own:** `co task new --into <task> --row <row>`
  gives it another one. A cancel ends that message's work alone, and no thread hears of another one's pull requests.
  `co task thread <task>/<row> --slack <S-…>` says which message's thread hears of the row, and `co slack say` names such a
  message by its row, `T-…/<row>`, or its number.
- **`files` under `[tests]` of a `callers.toml` counts for scripts and contracts too:** `co callers uses` no longer names such
  a script as not read, and a contract there is a test: what it calls is tested, and it is not told as left out.
- **`co run add` sends no test to a Mac of GitHub's any more.** Where a test starts a sandbox, it queues nothing and prints a
  message to the manager, ready to send, with the clone, the commit and the command that runs it on this machine:
  `--commit <sha> --mac macos`. With `--mac` such a test is queued only where no sandbox holds whoever adds it. A run of `--commit` has git fetch that commit from the clone and takes nothing from
  the folder. It runs every test that its command names. It goes over a copy of its own, emptied before and after it, without the compiler's cache and with a folder
  of packages of its own, so it fetches and builds everything. In co's repository it finds the Clippy that `co` carries by
  the variable `TESTED_CLIPPY`. A test that macOS alone runs is known by its module
  `sandbox` too, not only by the words of the settings. Files that are not committed are committed first.
  `branch` and `jobs` of `[leaves.hosted."<owner>/<repository>"]` in `lanes.toml` do nothing and may go; `starts` stays. A
  run that waits for GitHub's Mac at the update hears no end from there: take it out with `co run out` and add it again.
- **The tests for macOS run however large the program grows, up to 2 GB.** They ended with `the build left no program` once
  it had more than 500 MB. One past its bound is now named with its size and the bound.
- **A test that starts its own test program is picked for what that runs:** where a text in the code of such a test names
  another test of its program, a change of what that one runs picks both, in `co callers tests` and `co run add`.
- **Where no text names it, the test counts as one that runs each test of its program:** a change that one of them can
  notice picks it too.
- **`value-written-twice` leaves out the constants of tests** in TypeScript and JavaScript.
- **The trial of a next version has it make an index of callers of a small project,** in the sandbox of its own builds, where
  `co` has laid the compiler that the version reads code with. `co version` says how large it was, or why none was tried: a host that is down and a full
  disk are no fault of the version. A trial of your own that did this can go.
- **No closing words are spent on a turn that is over.** `co take` and `co pr take` end the turn by themselves where the chat goes on
  in another conversation, which then reads the messages that come. A prompt of `inbox-push` that waited behind a turn begins none
  once every message that it names is read. The ask of a review no longer holds the chat that goes on with that review.
- **What names a row at the end of a turn names `co take <task> <row>`** where the row's own conversation is stored, in place of
  "Go on with it": that take brings the conversation back.
- **A verdict in a chat that was not given the review is refused, with or without a seat:** the refusal names the take that
  opens the right chat.
- **Of commits that land one after the other, the last alone is built here:** a build of a version waits for the checks of
  the newer commits that are on `main` as it could begin, and for no later ones.
- **The next version is built while the checks of its commit still run,** where `here = true` in `version.toml` has your
  Mac build it. Nothing of it is merged or served before those checks passed. Where they fail, its build ends or
  its program is passed over, and another commit takes its place.
- **The next version is built while the tests that start a sandbox run,** where the main lane has a place for each. Its build
  waited for their end before.
- **A new version stops for what broke, not for how its log says it:** a duty that fails, an error, a panic or a state
  file that does not read. The daemon writes each of them down as it happens, so a reworded line of the log is no new
  fault. A warning that the time before had not is printed and stops nothing.
- **A duty that fails gets time to work again:** where one began to fail since the version serves, the look waits five
  minutes more and stops only for what fails still. A duty may try a thing again later than that; `--seen` answers it.
- **`[log] starts` in `version.toml` has no effect any more.** You can delete it.
- **The next version is tried, and its request opened and reviewed, while the checks of its commit still run,** where
  `here = true` in `version.toml` has your Mac build it. It merges once those checks passed, as before. Where they fail, `co`
  closes the request with the reason, another commit takes its place, and nobody has to answer. What the version asks of the
  company is asked as soon as its program is there.
- **A new version is tried with the samples that it brings itself:** the plan, the verdict and the answers for GitHub that
  `co version` gives it on a store of its own. The version that serves gave its own before, so one that asks more of a row
  failed its trial with nothing wrong in it. One from before this call is tried as it was.
- **The request of a new version of `co` names each workflow that did not pass at its commit,** with the link of its run, one that
  goes on among them. Before, it said that the commit's checks passed, also where the tests on macOS had failed: an update
  needs `ci.yml` alone.
- **`co version` brings no version that lies behind the one that main names.** Main is read again before and after a trial, so
  a version whose request merged meanwhile gets no second one. An open request that main has passed is closed with a
  sentence, and `co pr merge` refuses it. `co version back` takes main back as before, and so does
  `co pr merge … --reverts <PR link>`.
- **`co callers` says when a build that it asks for has not begun, and how many go before it:** `the daemon builds it after 2
  other builds`. Before, it said that the daemon builds it now. `co callers lints` and `co run add` say the same.
- **A member that is woken without a window stays in the conversation that its chat opens.** Where the history of that one is
  gone, the wake begins it anew under the same name, and the app can start the chat again. It used to begin under another name,
  and the chat never started again.
- **The managers hear since when a chat does not start, and why:** its history is gone, or its member goes on in another
  conversation, which nobody was told of before.
- **A wake's system prompt names no folder.** Claude Code tells the folder in the first message instead, so that two members of one
  role share the prompt and the cache serves both.
- **A member whose chat is on its way to its next piece is woken once the conversation of that piece is there.** Before, a
  message that came meanwhile woke it in the conversation that it was leaving.
- **A team lead hears once of a chat without a running process that can't be brought to its next piece,** and it is tried again
  each minute. Before, only the daemon's log had it.
- **`co` writes down which conversation each member runs,** whoever's chats are exchanged.
- **A `[[main]]` row of `runs.toml` names no branch any more.** It stands for the repository's default branch, which GitHub
  tells: the watch of its checks, the stop of merges on a red one, and the checks that a request must pass all go by that.
  A row that still says `branch = "..."` is read, and the line decides nothing: take it out. Two rows of one
  repository are refused, since the branch no longer parts them: keep the one for the default branch.
- **A wish about an answer in Slack is no task:** "write these four in a list" is answered in the thread. In a
  task's thread it still goes to the team.
- **`co pr link --look … --decision …` records both or neither.** A look or a member that is refused leaves no decision behind.
- **The real author of a request that another member linked by mistake names its decision in the link that corrects it.**
- **Of two spellings of a research that come at once, one goes in.**
- **`co shape ask --to architect` refuses a row whose name can name no research before the question is asked, and paid for.** The
  same holds for one that differs only in case from a research a conversation was given.
- **A chat whose conversation the staff log does not tell yet counts as unknown,** so its branch is looked at again.
- **The owner's new decisions wait for the next piece of every chat that `for` in `exchange.toml` names,** a performance
  engineer's and a release operator's too.
- **A decision for the company, a project or a repository is told in each conversation of its reader,** so a row that they come
  back to has it as well.
- **Where a row ends while its builder is on something else, the word of the end names the step that is still open,** and the
  command that frees the row again.
- **A lead hears by name that a decision over their own row was replaced, or that their gripe got a no.** Of a row that is over
  the lead of its task hears it.
- **What `co` says to a member goes by whom it is for, not by how its text spells a row:** a word on a piece of work waits at
  that piece, and one for the member itself reaches them whatever they work on. An ask that was left with a member stays there.
- **A reviewer hears that a request passed its checks though another one read the same word** at their own review.
- **The daemon takes a line of which conversation a chat runs only from the chat that runs it:** nobody names the
  conversation of another one first.
- **A changed file goes to the other machine though it holds a word of the company's,** where the public commit that it
  changes holds the same word. A new word, an id, a home's path, a mail address and a credential keep the run here as
  before. What GitHub would show, with `--public` too, and each push are searched as before.
- **The daemon asks git once after each push what is not published yet,** and no longer after each write. It asks again once
  the oldest commit has waited a minute, and then says how many wait, as before.
- **The text of a change shows each file with a zero byte whole, whatever its name,** with the byte written `\0`. Only a file
  whose ending tells of bytes that nobody reads, such as a picture, a font, an archive or a circuit's key, is named in place
  of its patch.
- **A chat does the acts of its own piece alone.** Where `exchange.toml` names a member, `co finish`, `co pr link`, `co pr hand`,
  `co change open`, a verdict and `git push` of another row or review than its conversation was given are refused, and the refusal
  names the take that brings the right one. Rows taken together, and one taken with `--joins`, are one piece.
- **An act goes on all the same** in the chat of a team lead or a manager, where the member has neither the row nor the seat, and
  where the chat can't be moved: its member rests, its exchange began and does not end, or a process of it does not say what it runs.
- **An edit in a clone whose branch is of another piece** gets one line, once for each branch of a clone.
- **A watch of `build/watches.toml` can call a free member of a role to its alarm:** with a research in `to`, such as
  `release-operator/research/T-0001/Watches`. The alarm waits there until somebody answers it or all is well again, and a lead
  hears it too where nobody read it within the watch's `patience`.
  That a program can't read is told to a lead. The bare name of such a role still reaches a lead.
  `co settings check` refuses a `to` that nobody reads.
- **A session that answers in Slack leaves out the calls that no answer needs.** It starts with
  `CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC=1`, by which claude sends no telemetry and no error report and looks for no
  newer version.
- **The form of a review keeps an answer about a trace after a push** that changes neither the function, nor a file of its
  callers, nor the file that the answer names. The answer goes to the trace's new number. What was compared of the other
  side of a bond stays while that side stands at the same commit.
- **An answer reaches Slack in plain words** where Slack refuses its form, with its lists as lines and nothing in bold. A list
  stands at most five deep there, and a name such as `__init__` keeps its underscores.
- **A question from the chat** says that `co msg taken` does not end it: it comes again.
- **An answer in Slack reads as it was meant.** Lists and bold words come out as Slack's own, with no `**` in sight. What may not
  leave is looked for in the text that its reader sees. An answer takes a few lines until somebody asks for more. A task is
  answered with `Taken as a task.` alone, and no page of `told/` is named below an answer.
- **An answer of the owner is kept as the choice it is:** a row that waits for `Q-0012 yes` starts on the answer `yes`, and no
  longer on `yes, for a week`. Words of his own, and answers from before this version, are read by how they begin, as they
  were. A task that he is asked about goes on by a yes, and by no word that only begins like it.
- **`co pr says <link> --mends <run>` or `--waits "<why>"`** writes the line of a request's text that says why
  it keeps apart from the others, in place of the one of its kind that stands there. A line typed by hand is read as before;
  `Mends:` counts only with the link of a run.
- **The gripe under which `co` counts what runs waited** is known by its kind, so its text may change.
- **What another machine read of a commit is taken only where it names the tree of that commit,** so an answer that was made
  from other files is not kept. An answer with a list of more than 500,000 entries is not read either.
- **A member that waits for an answer hears of a row that comes free later,** also where only its ask or its question says so.
  An offer now goes by the same rule as `co take`.
- **Only the last let-go of a row keeps its member.** One that took the row again and gave it back, or whose row another member
  let go since, may take another one at once.
- **An ask by name stays with the member whom it names:** `co msg move` is gone, and `co` moves none by itself after ten
  minutes, nor tells its sender then. What is asked at a row or a review is read by whoever works there. A message that a
  running session leaves unread is still told to its sender. `--no-deadline` of `co msg send` is gone too: no performance
  engineer stands in for a busy reviewer.
- **An author's own review answers each open finding of a medium or high severity.** Under `answered` in the findings file it names
  the commit that mends the finding, and a test where one shows it, or says with `stays` why it is left as it is. An approve without
  them is refused, and the refusal prints each finding with the author's last answer, ready to copy. The next reader sees the answer
  under its finding in `co pr diff`. Where nothing was left to push, the author's review at the same commit calls that reader back.
- **The author of a request is called to review it like any other free member of the role:** so is whoever wrote a part of it.
  They review in a conversation begun for that review alone.
- **Who wrote a change may review it,** from a conversation that was begun for that review and knows nothing else. The review
  counts as a peer's, beside the self-review.
- **A verdict of who wrote a part of a change says which act speaks in it:** `work` for their word on their own work, `review`
  for a review. The daemon refuses `review` unless the caller's processes and the staff log both name the conversation that it
  began for it, and takes no member's word that it began one. What an author compares there of the other side of a bond counts as a
  reviewer's look.
- **`co pr hand` refuses in the conversation that was begun for the review of the same request:** the author takes the row again, and
  hands the work in from there.
- **Whoever reviewed a request may take its row** and go on with it as its author.
- **The tests that start a fence come to an end where one of them is ignored:** such a test counted as missing, so no run
  told its results. The test of a dependency on this machine needs port 443 no more, which another program may hold.
- **A folder that git ignores is no fault of a change:** where a workspace needs a folder that the repository's own `.gitignore`
  keeps out, the index still names what it did not read, and the lints hold the change's author to it only where the
  folder was read before the change.
- **A run holds a change against the nearest list of main again.** With a record of what each test ran (`co-recorder`), it took
  the last commit that has one, and every test that main changed since then ran too: 7,995 of 8,163 for one small change.
  The record decides now only where it tells fewer tests than the nearest list.
- **`co run list <id>` and `co run show <id>` tell an open run also while the staff does not read,** without the line on who hears
  of its end.
- **An update asks GitHub for main's list of workflow runs only where it needs it.** Where no version is built on your own
  machine, a refusal of that list no longer stops the update.
- **Any command of `co` ends a member's turn with `--last`,** not `co pr hand` and `co verdict` alone: no closing words are spent
  behind a message, a run or a summary. A command that failed, or whose answer asks for more, does not end it, and the turn goes on
  where something still waits for the member. The commands that `co` prints for a review, a hand-in and a summary name the option,
  and so does the text above a member's messages. `co msg inbox` and `co pr link` end no turn: their answers are to be acted on.
- **`co` approves other people's pull requests on GitHub from the application's account** once every review they need approves their newest commit. It takes back each approval it finds standing, of an earlier commit too, while a reviewer or a person asks for changes there or a member holds the request, and gives it again once that ends. It merges nothing. Where GitHub refuses either, the task's team lead hears of it once; a rate limit or an act that still runs is tried again.
- **A run that starts two test programs is told with the tests of both:** `cargo test` beside `vitest` gave cargo's number
  alone.
- **The lints look at Rust and Solidity that doesn't compile, too.** Those that need no types, such as copied blocks, deep nesting or a loop over a list inside a loop over the same one, read the files that no compiler could: they are parsed alone, each by the edition or the compiler version of its package. Only the lints that need types still tell such a file as unread, with the compiler's first error. A repository of which nothing compiles has an index as well, so a change to it is no longer let through or held without a look. In contracts, repeated branches and copied functions are told by the names as they are written, compiled or not.
- **Every build and test on this machine runs at the usual priority:** the build of the next version, an update's own build
  and each run of the queue, the second of a lane too. On a busy machine they get their share of the cores. While the file
  `quiet` stands, a run still starts by the words of `[quiet]` in `lanes.toml`.
- **The head of a change that has no pull request gets its index,** as that of a request does, and `co callers traces <commit>` tells its traces from it. The daemon fetches it from the checkout of its repository on this computer, builds it as soon as the change is opened, and compares it with the commit that it was opened from. Before, only open requests at GitHub were built.
- **`co change merge` waits for the lints as the merge of a pull request does.** A place that a refusing lint finds, a file that the tool can't read and a commit that no lint looked at yet each hold it. The author hears of the first in a message, the team lead of the second. The lints look as soon as the change is opened. A merge that comes before they did says how long the build takes, has it done before all others, and whoever asked for it hears once `co change merge` merges it. Before, they looked at the text during the merge, and a file that no lint could read was only told.
- **`co pr pass` takes the number of a change too:** `co pr pass C-0001 --file <file> --because "<why>"`.
- **What Clippy finds in another workspace of a commit refuses no push:** with `clippy = "here"` the answer covers the
  workspace at the root, as `cargo clippy --workspace` there does. The rest stands in the log as a note. A workspace
  that cargo can't read, such as one whose dependencies a script fetches, is named there only for an error at a line of
  its files.
- **Clippy of a push runs here also for a branch of more than a hundred commits:** GitHub is asked about them a hundred
  at a time. Until now such a push went to the build server.
- **`co callers` answers in any clone, though no setting and no task names its repository.** Where the daemon has no index of
  the commit, the command hands the daemon the files of the change, and the daemon reads them in its sandbox as other people's
  code. A long build goes on, and the same command answers after it. `co run add` of every test has the list of tests made the
  same way and does not wait for it.
- **`co callers lints` prints what the lints find in what a change adds.** For a link it is the daemon's own answer. In a clone
  the command hands the change to the daemon, which parses its texts in the sandbox that reads requests from outside, so the
  lints that read a text answer there as the compiler's do. Without a sandbox or a daemon each file is named as not read.
- **The daemon takes a repository in by itself as soon as a member works there.** An open pull request, a push, a run in a clone
  and a held row are each enough, on every account that your App is installed on. Elsewhere a task names the repository, whose
  code is then read as other people's unless a project has it. Neither needs a line in `projects.toml`, and a company needs no
  such file for it. `co settings project` asks for none any more.
- **A change that touches no code is told so at once.** `co callers` and the questions of `co pr link` ask git for that, so the
  answer waits for no build of another request.
- **`co callers` answers in a clone of any host, of a folder, or without an origin,** and asks for no setting. Such a clone has
  a name of its own, by the path of its git folder, and its code is read as other people's. Without an origin the commit that
  the change starts from is named with `--since <commit>`.
- **`co init` on a Mac names an Apple git that is too old.** A run of a commit starts `/usr/bin/git`, whatever git stands on
  `PATH`. One older than 2.42 is refused at the set-up, with what to update.
- **`co plan` asks what a new row shares with a row of another repository.** Where an open row serves the same feature and has no
  repository in common with the new one, the write is refused until the new row's cell `shares` names it, `T-0002/Marks: the marks
  of the page`, or says `none`. Whoever writes, reviews or merges one side is asked for the other. `co plan row --set shares=…` adds
  the column to a table without it.
- **`co code` looks in one place and prints less.** `--in <path>` looks for names and texts in a file, a folder or a pattern such as `crates/*/src` alone. A function or type now comes with the places that call it, each with its line, and nothing else around it: `--callers 1` prints the callers whole, `--around` adds the types, the tests and what it calls. A name or a text of several places brings all of their code where it is short, else a line for each. Lines asked for as `<file>:40-90` stand as one block. What an answer leaves out is counted, with the command that prints it.
- **The daemon compares nothing again after an update that leaves its comparing alone:** the comparisons kept on disk went
  with any change of the code around it. Where a branch left its base is kept there too, so a start after `main` moved asks
  git of no branch that stands where it stood.
- **More projects of contracts in a commit start git no more often:** one start gives the settings of all of them, and one
  gives what all libraries of a project say of their own imports. Before, each project and each library had its own.
- **Contracts are read without a `foundry.toml`.** Imports begin in the nearest folder with a `remappings.txt` or a `hardhat.config.*`, else at the top of the repository. The version of solc comes from the `pragma` lines: each contract is read, with all that it imports, by an installed solc that these allow, so one repository may use several. Where none is installed, a line names the command that installs it, and the contracts are read once it is. A folder that a `foundry.toml` names for its contracts stays with that project.
- **One contract that solc refuses leaves the others.** It is named with solc's words, and so are contracts outside of the folder that `foundry.toml` names. A library that GitHub does not give right now leaves the rest too, and is asked for again.
- **Damaged files that `co` keeps of a repository with submodules go by themselves,** and its runs still reach the other machine.
- **The owner's decisions for a member's open rows come whole,** however many hold. A list that one message cannot carry comes in several, those for the rows before those for whole tasks. A conversation that begins, or was compacted, reads at its start how many follow. One that goes on holds them, and is told in words what was decided meanwhile: its start counted that as shown before. A conversation that a chat comes back to also reads what was decided for its rows while the chat ran another one. Decisions for the company, a project or a repository are counted as before.
- **The limit of three open drafts holds in every repository,** also in one whose main branch `co` does not watch and that no task of the caller names.
- **Each company hears of its own costs alone:** what each version of `co` costs is counted for each company, in place of
  once for all companies of an account. Before, a new company was told that `co` costs more than with another company, and
  `co costs` counted the commands of all. The numbers so far go to the company whose daemon wrote them, as its new daemon
  starts; they lie in `costs` in its own folder below `~/.local/state/co`.
- **A new fault of the daemon no longer hides behind an old one of the same file:** each error in its log names in a field of its own what is lost, by which the look at a new version tells them apart.
- **A list of open requests that `co` can't read is told to the team lead after an hour,** as other failed reads are.
- **On macOS the next build of a version ends what one that was cut left running,** also where that was of another version.
- **A TypeScript project of several packages is read by each package's own settings.** The nearest `tsconfig.json`, or the one under its `references` that holds the script, says what an import means; else any other that holds it. So an alias such as `@/util` leads to the file of its own package. Before, only the `tsconfig.json` at the top counted: calls through a package's alias were missing, and what they use was called unused. Settings that go on from a package of the repository are followed there, and one line names those that do not read. A name that comes from an end which nobody knows, such as an alias of a packer, spares the file it may mean from `unused-code`.
- **Every way to a draft counts against the limit** of three open drafts in a repository.
- **An event of GitHub that was lost among others comes back within ten minutes:** the daemon asks GitHub every ten
  minutes for those whose delivery failed, whatever comes meanwhile. Before, it asked only in a silence, or once it knew
  that it had missed some.
- **Beside `cat ./*.rs` in a folder of the clone, or `cat $D/*.rs`,** a read at a commit brings no whole functions, as beside
  `cat *.rs`: a line of the answer may be of either.
- **`co pr take` sends no second message** of what it just printed. The review stays an open ask of its reader.
- **An answer by `co tell --part` closes its question at once,** not at the next look, up to five minutes later.
- **A hand-in says that it marked the request ready for review.**
- **`needs` of a repository in `lanes.toml`** names the variables that its tests need. Where one is not set, a test waits for the
  other machine in place of failing here.
- **A project whose origin is an ssh address is fetched and pushed as it is.** git reaches by ssh the host that the
  company's checkout or a `[[repository]]` has as its origin, with the key that ssh picks by itself, and no other host. A
  push goes only where the project's own checkout pushes: for a fork, set it there with
  `git remote set-url --push origin <address>`. Where ssh would ask for a passphrase or about an unknown host, it ends
  with an error. A `GIT_SSH_COMMAND` of yours starts in place of ssh; `core.sshCommand` does not. With the App, GitHub
  stays on https.
- **New guards of contracts for an older compiler or chain are tried too.** Below solc 0.8.18 the switch reads `block.difficulty`, the name that this compiler knows. Where the tests run on a chain before `paris`, by the `evm_version` or by an older compiler that `foundry.toml` names, the run sets the block by `--block-difficulty`: before, no switch turned anything off there, so each guard counted as untested. A contract that reads the word of its block itself is found by the compiler's syntax tree: a comment or a field of that name no longer keeps a project from the run.
- **Long comments and reviews come into a chat whole:** what one message can't carry comes in the next one. An edited
  review is told as edited also where the repository's name has capitals, and an edited comment however many came after it.
- **`co run add --mac macos` of a member ends with the message for the manager,** where another machine takes the
  repository's other runs. Only the manager runs what cannot run on Linux.
- **The tests of a version on macOS leave a small build folder.** They are built without incremental files, and of the
  repository's own packages only what the last build compiled stays. The folder's bound is 12 GB, in place of 30: where 8 GB
  are taken as a build begins, what was compiled goes first; the packages stay.
- **The line of how a request stands** has each check's name in backticks, cut at 60 characters, and names when it was read wherever the last
  look did not read all of it. Of more lines than fit beside a message, the first ones are told. A session's start says whom a request
  waits for also while the rest is untold, and the line of the request at the end of a verdict or a hand-in waits for no daemon that
  restarts.
- **The new guards of a contract are tried without anybody asking:** once a request of the company is ready and the
  compiler has read both sides, the daemon has each guard switched off in turn on the other machine, behind every run that somebody
  waits for. It does so once for a request, at the first ready head that adds a guard: no push after it, and no run that was taken out,
  starts it again. Nothing waits for it. A request into another branch than the default one gets no such run by itself.
- **The end of such a run names each guard without which every test still passes,** with its file and line, and leaves it to
  the author whether to add a test. Before, the author had to type `co pr link` again to read them.
- **`co-callers compile` asks for `--fenced` or `--others`:** without one of them it built outside of a sandbox, which nothing
  that ships does any more.
- **No team lead hears that a member has no row left to start.** The member itself is told the free rows, as before, and
  `co next` names a lead the features that nobody builds.
- **No step of a row asks its author for a written summary.** A take of the next row, the end of a turn and `co leave` ask
  for none where the chat's conversation is stored, since that comes back with its row. The one ask left comes shortly
  before the cache of an unfinished conversation ends, also for a row let go until an answer. The parts of `co leave`
  (`--done`, `--left`, `--tried`, `--known`, `--changes`) can be left out there. Where the conversation is not stored,
  `co leave` asks for `--done`, with a clone too: that of a team lead or the manager, of a member whom `for` of
  `exchange.toml` leaves out, and one that the staff log does not know.
- **The brief on new rows asks for no answer.** Before, each member had to write a line that it had begun, which its take
  says. `co` wakes the owner of a row once that can start, a new one that waits for nothing and one that was held included.
- **A long conversation is no longer replaced by an empty one while no summary stands of what was done in it.**
- **No team lead hears that a request from outside waits for a fault of the tool.** The daemon compiles none of these by itself,
  and its author merges it. A request of ours that no open task links is told as before.
- **The ringer leaves out a member that only closed tasks name:** nothing reads its messages, and each start of the ringer
  warned of it. A standing member is rung as before, whatever closed task names it too.
- **Nothing wakes a member at rest any more, a message by its name neither.** It first ends an
  open request, and answers an ask that was sent to it before its rest or that it read. Then its messages wait until `co staff
  rest <name> --end` or a larger size, and their senders are told so. Who sent a member at rest one job by a message ends its
  rest first. What `co` tells the team lead of a task goes to the next one who may lead it while that lead rests, who decides
  for the task meanwhile too, and to the company's managers while all of those rest or are kept off. A second `co staff rest`
  of a member at rest changes the reason alone, so it wakes nobody. A question stays with whoever it was asked of, though they
  rest, mark or answer its message, or hand it on, which lets its new reader answer it as well, and though the task's own lead is
  back. The last manager at work can't be put to rest; one whom `limits.toml` keeps off doesn't count as at work.
- **The tests of `npm exec vitest run` are counted:** npm keeps the words that ask for a report, so there was none and the
  number was not known. The program's text gives it now.
- **What old versions left goes by itself:** once a version serves, the folders of all but the last ten are removed, with
  each compiler that none of the kept ones names. The version that a way back leads to stays, and so does one whose request
  is open.
- **Every list says whose move a pull request waits for by one rule, in the same words.** `co task list` and
  `co task show` take the daemon's judgement, as the page does, and else what the thread tells: "its author: make the
  changes that are asked for", where they said "author". `status.md` and a merge without GitHub go by the thread. The page
  counts the approves that a merge of the base carries.
- **The document of `co task list --json` has version 2.** A pull request has its `state` and its `mover`, as
  `{"author": "answer"}`. Its `turn` is `null` once it is merged or closed, and holds what the thread `asks` in place of
  `who`. `co usage --json` refuses a kept document of version 1: print it anew.
- **The checks of a commit that GitHub does not show yet all run in one job,** also where they begin at different seconds: the
  commit made for a run has the date of the one it stands on.
- **The runs of one commit end in one message.** It comes once the last of them is over, a failed one included, and has each
  place that failed on a line of its own, as the message of a push does. Runs of another commit or clone are told by
  themselves.
- **A merge waits for the reviews that the settings and the tags ask for now,** the same that `co` calls the reviewers to. So
  far it went by those that the last verdict wrote down: after a change of the settings it waited for a review that nobody was
  called to, or did not wait for a new one. Those written down still count for a change of one pinned line, and where GitHub
  does not list all files.
- **A push or a comment has GitHub asked one question about its request.** The answer tells whether it merges, what was
  written on it and where its two ends stand. Before, each was a question of its own.
- **`co shape ask --body-file` has the architect read the newest files of the repositories that the row's files name,** in
  whatever folder it is typed. For a row that names none it reads all of the task's, and is told so.
- **`co shape ask --code` prints the answer that is there about the request's newest commit,** whoever asked for it, the daemon
  too. A question about a request waits for the one that runs. An empty answer counts as none.
- **A company with one member takes a change to its merge.** The owner approves it with `co yes C-0001 --sha <commit>`,
  or with the link of its pull request, in a terminal of their own. `co change merge` names the command once the tests and
  the lints passed. The yes stands for each review of that commit; the next one needs its own, or a second member's review.
  Before, `co` refused to open the change of an only developer. No member gives this yes, and with two members `co` refuses it.
- **`co change merge` asks for a missing review last,** after the tests, the settings and the lints.
- **The limit on open requests holds for `gh pr reopen`, and for `gh pr create -R` from a folder that is no clone.** Both went
  past it. A `gh api` call that opens a closed request again is refused, as one that opens a new one is, and names the command.
- **One member of each role reads a change at a time:** `co verdict` refuses a second one while the first reads or once they
  judged the same commit, and names them. After a push another may read in their place: from then on the first one's approve
  or `changes` counts no more, and the new reader judges each finding that is still open.
- **A member is offered another row only once its piece is handed in or parked.** A build or a test that goes on for a row, or a
  finished draft that nobody handed in, no longer makes its member free, and `co take` refuses a second row in one sentence, one
  of the same feature too.
- **A conversation is not emptied while its member has a row in work,** whenever it took that row. One that it took beside
  another counts with it: the conversation ends at the next piece after both are handed in.
- **How the checks of a pull request's head stand is read once for the whole daemon:** each of its parts and each member's
  command gets the answer that is kept, until GitHub tells of a push, a check or a suite. Where a repository's events do not
  come, each still asks GitHub, and so does a merge just before it merges.
- **A pull request that merges, closes or is made ready has its checks read no more at the same head;** another title or base
  has them read again.
- **A change goes into an open request only where the repository has as many as it may:** shared files alone refuse no request any
  more. They choose which one the change goes into: the one that shares the most files with it, among the ready ones as among the
  drafts. A repository keeps the old rule with `same_files = true` in its `[[main]]` row of `runs.toml`: there one goes into an open
  request that changes the same files or serves the same feature.
- **`co cargo`, `co forge` and `co playwright` with options alone** start at once only where they ask for a help, a version or a
  list. Before, any such line did.
- **A run on another machine that keeps to the tests of its change needs no Python there.** The `co` of that machine names
  the tests in its place. There is nothing to set.
- **Places alone are no reason in `shown`:** `src/net.rs:99, src/net.rs:3`, `src/net.rs: 88`, `src/net.rs line 88` and
  `src/net.rs:99 and src/net.rs:3` are refused, as one line goes into each entry. They counted as a reason in words, and
  nobody looked whether the lines are there. A path may hold brackets itself, as `app/(marketing)/page.tsx:12` does.
- **A run's end is told without waiting for runs over other files.** Runs of one commit in one clone are told together only
  where their uncommitted changes are the same too.
- **The sessions that judge a note and list a day's ideas work at medium effort**, where they worked at high.
- **A joint request merges by a merge commit:** each part keeps its commits on the main branch, and what the request joins counts as
  merged. Where the repository allows no merge commit it merges by the repository's own method, and its merge line says that nothing
  it joins counts as merged. The rows count whichever tasks they are of, and a merge line names the method that its merge asks for.
- **`co run show <id>` prints how a run ended,** with each place that failed: what the message to its owner says.
- **`co settings project` answers for TypeScript, Solidity and mixed clones.** For each language it says what the project gets
  and what is missing. Where this machine lacks the TypeScript reader or the project's `solc`, it names the one command that
  brings it, and so do the lints.
- **A TypeScript project whose `tsconfig.json` has `references` gets its index in the sandbox.** Where none of its settings hold one of its scripts, such as a tool beside the code, the build ended with "operation not permitted, uv_cwd", and the project had no index and no lints.
- **`flags-for-one-state` leaves out the signs that a loop gathers.** A variable that loops alone set, by `||=`, is a sign of its own, and
  several can hold at once: `late ||= cause.name === 'Late'` along the causes of an error. One that anything else sets too is still told.
- **Small faults are gone:** a write that the store's journal missed is read at the next look; a call to the other
  machine that stays open after its last line ends at a limit, and one that is lost because its files did not all go
  says why; a JUnit report that breaks off gives no number of tests, and a command that only names Playwright is no run
  of it; `co recall` names each place that it could not read, and the word `--all` of another command on the line of
  `co msg inbox` changes nothing; the report of a full disk says which files it does not count.
- **A run on this machine keeps how many tests ran:** `co run list` says it as the message of its end does, in place of `not
  known here`.
- **Tests that start in several packages at once are all counted:** `pnpm -r exec vitest run` gave the last package's number. A
  test that pytest expects to fail counts as one that ran.
- **A member is asked about GitHub's hourly limit only where their `gh` made at least as many calls as went uncounted.** Else a
  developer is asked, and the alert says first how much no counted call accounts for.
- **A version that costs more all the time is told:** once it served five full eight minutes, the middle of them is set
  against the middle of those of the three versions before.
- **An ask for an act that can't come ends in each case:** the link of a request that merged or closed, the link of a row that somebody
  else took since, the take of a row that its reader holds already, and an act on a row that ended and was looked at.
- **An ask that names a row which no plan has is refused** where it is sent.
- **The daemon's call for a review, handed on, ends with the verdict** of whoever took it. A question that only mentions a merged
  request is told as any other that nobody began.
- **A request that stands on another open one is no joint request:** it merges by itself once the lower one did.
- **A joint request without a merge commit:** its merge line, `co pr merge` and the owner's button say that none of the requests which
  it joins counts as merged.
- **`co pr join` refuses a request with an open finding of a medium or high severity,** which no reader of the other request would see.
- **`co run add` picks the right tests in a repository with several cargo workspaces, or with one below its top.** Before,
  a new `Cargo.lock` or toolchain file there picked nothing, and tests were named by the folders that cargo looks in, not
  by what the manifest says.
  - A `Cargo.lock`, a workspace's `Cargo.toml` and `.config/nextest.toml` run the tests of their own workspace and of
    the packages elsewhere that use it. `.cargo/config.toml` and `rust-toolchain.toml` count for all workspaces below.
  - A run keeps to the workspace that its folder lies in, and says how many tests lie in another one.
  - Two packages of one name in a repository run every test, and `co` says so.
- **`co callers` names a program as cargo does,** also where the manifest gives it a `path` of its own. A command whose code
  gives its program no name goes by the manifest too, no longer by the folder of its package.
- **`co run add` starts each command that runs a project's tests** without a line in `lanes.toml`: `cargo test`,
  `forge test`, `npm test`, `pnpm test`, `yarn test` and `bun run test`. `programs` may be left out, and names what else the
  queue starts. Where `by_hand` is set, none of these is started past the queue
  unless it names it.
- **`co` knows how forge, vitest, jest, pytest, unittest and `go test` tell how many tests ran,** beside cargo, nextest and
  Playwright, for a run here and on another machine alike. A row of `tests.toml` names another runner, or takes the place of
  the one of its name; with `report` alone it counts the lines as before.
- **A draft that waits for its build is marked ready as soon as that ends,** in place of up to a minute later.
- **Where the image is missing that Docker's disk is looked at from,** the check `docker_disk` and `co disk --give-back` name
  the `docker pull` that fetches it.
- **The question about a design is asked right after a merge into the company's repository.** `co shape ask` and the daemon read the
  architect's card from main's newest commit. Before, they refused until somebody had run `co roles card` for that commit.
- **The branch of a run whose process died is deleted** also where the company's checkout has a `pre-push` hook that refuses it. One that can't be deleted keeps no other one, and neither does a repository that gives no answer.
- **Your build server gets the `co` of each version by itself.** The daemon builds it there at its start. A run that comes before
  waits for it, and says why where it does not come. Runs and the readings for the lints go by that program alone: the scripts
  `run.sh`, `send.sh` and `files.sh` are gone.
- **The start card asks for `co msg wait` only where no mod listens for the session:** where one does, it brings the
  messages by itself. A member of another harness keeps the wait.
- **`co settings check` names a misspelt word in `next_piece` and `news` of `routing.toml`:** each is a role or
  a member. Before, the check found nothing, and those whom the word was for heard nothing.
- **The checks of a push get the next free place of the other machine,** before every run that a member started by hand; only a
  run with a reason to go in front goes before them. They take no part of their member's share of the places.
- **The checks of a `git push` start.** The run of a push asked which session starts them, and it has none, so each push that is
  checked ended with "did not start". Its checks and the stop of all work now go by the member who pushed.
- **Where the commit before a change does not compile, `co` names that commit and why.** It said that the tool was at fault, that
  the compiler read the file at neither end, and that it tries again by itself.
- **The application in Slack reads files:** pictures (PNG, JPEG, WebP, GIF), PDFs and texts such as a log, beside the
  question, in its thread, or alone. It reads four for a message, 7 MiB together, and says of each by its number what it
  read or why it left it out: another kind, too large, a password, a credential in it, or not handed over by Slack.
- **A file goes to the team with its task or its question,** where whoever wrote that sent it too. A session without tools
  looks at each picture and each PDF first, and one that may show a credential stays out. The message names the path of each.
- **`co slack forget` deletes the files of a message too,** but for one that another message holds as well. What a session has
  read of it stays there.
- **`co slack ask` takes files:** `files = ["error.png"]` in a `[[question]]`, from the folder of the TOML file.
- **The application in Slack answers from the version that users have.** A source of `slack.toml` names their site,
  `at = { live = { site = "https://example.com" } }`, and is read at the commit that the site's scripts name, whichever
  way it went live. Where they name none of the main branch, or several, the source stays out. A private repository is
  read where its source says `private = true`, signed in as the App. The answerer hears each repository's version, and
  which it can't read now.
- **A source of `slack.toml` can open several parts of its repository,** each to its own askers:
  `open = [{ paths = ["docs"], level = "company" }, { paths = ["."], level = "work" }]`. A source with `paths` and `level`
  on its own row reads as before.
- **Nothing that a command lays inside the folder of the commands' times stops their count for good.** A folder there goes at the
  next look, and a file with a second name is not counted again at each one. Where that folder can't be made, the daemon's own
  costs are counted all the same, and no command writes its time through a link in its place. While something else lies in the
  place of the folder itself, the commands' times are not counted: remove it, and the count goes on.
- **The daemon holds less memory:** a write to a task shares the events that it leaves as they are, comparisons of commits
  wait on disk, and a long turn keeps its last requests alone.
- **The daemon needs less memory for an index of callers:** it parses one as it reads it and packs one as it writes it,
  without the whole text or a second copy beside it.
- **The daemon rings and wakes the members.** `co msg ring` read the staff a second time and asked the daemon over seven routes.
  A hold that came while neither ran now ends the wakes it covers before the daemon serves anybody. A wake outlives the daemon
  as it outlived the ringer, and the next one takes it over. Its log is the daemon's.
- **No wake begins while a member's chat is being exchanged, and no chat ends while its member is being woken.**
- **A change of `limits.toml` or `wake.toml` holds for the next wake,** with no start of a program.
- **The daemon works out less anew after a write:** a task takes the new lines of its log alone, the logs are looked at
  only after a write or a minute, and who begins anew is worked out for the member that asks. After a new version it no
  longer works out the same steps once for each row that waits for its look.
- **A changed bar of the daemon's cost is judged at the next look that has a thousand commands:** over it, the check
  tells so, also where the daemon was over the bar before.
- **`co` finds a repository's default branch and takes none for `main`.** The settings name it for a repository that stands on
  this computer, GitHub for one that it holds, and the clone where only files are read. This covers the start of a change
  (`co change open`, `co callers`), the files of a request that is opened, the branch of a design, the commit that a merge
  line was tested on, the note reader, the report of versions, and runs on another machine.
- **A clone that does not know it says so:** `git remote set-head origin -a` asks origin for it. `git clone` has done that
  already; a clone made by `git init` has not.
- **A merge line names the commit it was tested on by the branch that the request goes into,** not by the default one.
- **The check `docker_disk` goes by the space on Docker's disk,** as the disk tells it. Before, it added up what Docker counts,
  where images that share layers count for each of them, and so told of more than the disk holds. Its row needs `percent`
  alone; `gb` may stay for an earlier version.
- **`co settings check` tells of an entry of `unreleased.toml` whose switch this version no longer has,** and refuses it no
  longer. The version before asks for that entry as long as it serves, so no text passed both. Take the entry out once this
  version serves.
- **The lints read the first code of a repository.** A branch that begins from a commit without code is compared with nothing,
  so that all of its code counts as new. Before, each of its files was told as not read, and no later try helped. What of
  such a change can't be read is now told as its own fault, and the guards of its contracts are asked about.
- **The first `co self-merge try` of a request answers at once too:** after a new start of the daemon with the words of the
  last judgement, marked as old, while it judges anew beside. A linked request that was never judged, a draft too, is judged
  at its first event on GitHub, before anybody asks.
- **A review ends with one call.** The first `co verdict` records the verdict, and prints then what the conversation lacks
  of the request's comments and thread: first what people say, or a decision settles, on a file of a finding. Only where that
  changes a finding is there a second one: `co verdict <link>` writes its form.
  The author hears of `changes` two minutes after the last of them at the earliest, also one who asked for the review by hand,
  so a finding can be taken back before. An approve that its reviewer replaces within those two minutes counts as no miss.
- **`co msg send --help` names the size at which a file is refused:** it says 53 MB, as the refusal does, and no longer 50 MB.
- **The index of callers of a commit that a review was given at stays while its request is open and three days after it merged
  or closed,** so `co code --at` and `co callers` tell of it as they did during the review. `reviewed_days` under `[keeps]` of
  `compiles.toml` sets the days. Those of our
  requests to one repository take 1 GB together at most: past that the oldest goes. Before, it went at the next version of `co` that reads code otherwise, or once newer ones filled
  the room. One that another form of the index replaces still goes.
- **A team lead's word on its own change makes it no judge of that change:** a complete request goes to the leads that
  reviewed it.
- **The count of what came of each lint's finds reads fewer files.** It read the old `answers.jsonl` of every task with a request, also where each request has a file of its own. Now it reads that file only for a request without one.
- **The lint `loosened-check` is gone:** `co pr link` asks no more about a contract's setter that changes what another function
  checked. A `[lint.loosened-check]` in `lints.toml` still reads and does nothing; take it out.
- **`co callers lints` and `co pr diff` name the code that no lint reads:** its languages, how many files each has, and the first
  few names. It goes by the endings of the languages that `co` knows; a file with another ending, or with none, is not named.
- **`copied-block` asks nobody about a file that a program writes,** where `.gitattributes` of the default branch calls it
  `linguist-generated`. A copy of it that stands in another file is asked about. For a request into
  another branch, or from outside, the default branch counts too, at the commit where the request left it.
- **`copied-block` names a copy once,** at the first of its places that the change adds, and no longer in each file.
- **`nested-deep` and `nested-too-deep` count from the function's own block,** past four and five levels. A module or an
  `impl` around it no longer counts, so a free function is asked about one level earlier than before. Each function has one
  find, which says how many more such blocks it has.
- **`value-written-twice` passes over a number whose name a third file exports with another value,** where the two files
  export it as well. This holds for scripts, not for Solidity.
- **`no-caller` passes over a function that code left out by a `cfg` names,** such as `entrypoint!(process)` for another
  system, in the same package or in one that uses it.
- **The machine that `machine` under `[leaves]` names reads the commits of your repositories for the lints, too.** It builds
  the index with the same `co callers make`, from the commit that your `co` is built from, and this Mac compiles nothing for
  it. The pushes of two branches wait for each other no more. What comes back is checked before it is kept: its size, what
  was asked, each part that the lints need, and that each file it names is a regular one of the commit. An answer that does
  not pass counts as not read, and the commit is read anew once. While that machine is off, a commit stays unread until the next try, and nothing is built here
  in its place. This Mac still reads the repositories in `here`, those with submodules, the code of others and what
  `co callers` is pointed at. Where a build there fails and `compiles.toml` names a
  folder under `[reads]`, the reason says so: the other machine has none of these. Without `machine` all stays as it is.
- **What Clippy finds in a push then comes from that index, without `clippy = "here"`** in the repository's row of `lanes.toml`,
  where its command is `cargo clippy` with no other words than `--workspace`, `--all-targets`, `--locked` and `-- -D warnings`. A
  command that asks for more, and a repository with submodules, run on that machine as before.
- **The lints read each open pull request that a task links,** that of somebody outside the company and one from a fork
  too, in Rust, Solidity, JavaScript and TypeScript. A process in a sandbox parses its texts, for 45 seconds at most,
  without a network, and starts nothing of the project. Where the system starts no sandbox its files count as unread.
  `co pr diff` prints what the lints say, for its reviewer. A find of a lint that refuses, or a file that such a lint
  did not read, keeps its merge as it does for one of yours. A team lead lets a file pass by `co pr pass`. That holds at
  this commit alone: a later push asks its team lead again. A file whose path has a sign that is not shown, or is too
  long, passes by nobody: its author renames it. The request is never made a draft for it, and nobody writes to its
  author.
- **A changed file whose path has a line break in it, or is no text, counts as unread:** no lint read it, and nothing
  said so.
- **The lints read each open pull request, linked by a task or not,** in each repository of a project,
  and in each other one on an account that your App is installed on once a member runs something in a clone or pushes a branch.
  GitHub lists them, the hundred that changed last in each, and the repositories that `projects.toml` names by a glob as
  `acme/*`. One that no task links counts as one from outside, whoever opened it: it is read in the sandbox and
  nobody is told of it. Once a task links it, it is read as before.
- **`co pr diff` prints what the lints say of a request from a fork** that your own login opened, as it does for others from
  outside.
- **The lints run in a company that has no `lints.toml`:** each does what it starts with, and the author of a change is
  asked about its finds. Before, `free-function` alone ran there, and refused.
- **No lint refuses until the settings say so.** `free-function` starts as `told`, like the others. To keep it as it was,
  write `mode = "refuse"` under `[lint.free-function]`.
- **`asked = false` in `lints.toml` means that no lint runs.** Before, `free-function` still refused there.
- **The staff log says who has which review.** The daemon writes a line where a member gets a seat, and one where it ends without
  a verdict. Who works on what is read from the logs alone, by one rule for the mail, the next piece of a chat, the free
  members and the watcher's calls. A restart, a version that words its calls otherwise and a call that was never sent change
  nothing about it. The calls that the version before this one made are written into the log at the first pass.
- **A line on what a conversation knows counts for a review only where the member has it:** nobody takes a review by a line of
  their own.
- **A decision is told again in a conversation that began empty, and in no other.** One that came back in another chat, or that
  was given a second row, counted as new.
- **The tests for macOS alone never hold up a version:** they begin while no build of one waits or goes on, and a build that
  has to wait for a place ends them. A test that failed starts no new run by itself: only a change of these tests, or of what
  they answer for, does.
- **`co disk --free` deletes all that `co disk` says could go,** and `co disk --free <entry>` the one entry of that name: what
  the button on the page deletes, for the manager and without a press. It prints how much came back. Each entry is looked at
  again right before it goes, and one that is in use or changed by then stays, with the reason. The log of the runs names who
  asked.
- **The next piece of work goes on in the conversation of that piece,** whatever the one before still waits for, for the members
  that `for` of `exchange.toml` names. `co take --joins <row>` takes a row into the request of one that you have open and keeps the conversation.
- **`co summary <task> <row> --body-file -` writes how far a row is,** and without a body it prints the newest, which `co leave` writes too. It
  takes the place of a file `next.md`, which nobody is pointed to any more.
- **The note that the task store has a repository of its own lies in a file of its own,** `refs/co/tasks-moved` in the checkout's
  git folder, also after git packed the refs. The daemon lays it there again within five minutes.
- **`co msg ring` and its launchd job are gone.** The daemon rings the members, and `co update` starts four jobs anew.
- **The records of calls and of asks at a piece are read in one form.** What versions of before 30 December wrote there is no
  longer brought over.
- **What a word of the owner's changes for those at work is told at the row it is about**, no longer to a worker by name: a
  paused task at each of its rows that a chat runs, a row that was moved or given to somebody else at that row. Whoever goes on
  with the row reads it there. The team leads of the task still hear each of them by name.
- **A chat that is on a row hears that it stops.** Of a cancelled row it reads so there, until it goes on with something else;
  where no chat runs it the team leads alone hear. Of a row given to somebody else it gets a notice of its own, and what lies at
  the row waits for the new member.
- By name goes the word that a member stops whose chat always keeps its conversation: nobody knows whether that is still on the
  row.
- **`co staff overview` tells of each open request what is known,** where one thing that was not told hid the rest. It names
  what is not told, and says when a part was read that is five minutes old or more.
- **The requests of the tasks that you lead and that lack something stand first there,** and so do the rows that somebody can
  take: those that wait, that somebody works on, or that are for named members alone come after them.
- **The tests that run on macOS alone find each program that their build made.** Where the daemon runs them for a new state of
  main, those that start a stand-in of `gh`, `claude` or another program failed: a build script makes it, and it was left out of
  what lies there while the tests run.
- **The list of tests of other people's code is made in an empty build folder.** It began with a copy of what the build of
  their main branch had left, which could take a test out of the list. The first answer in such a clone takes a whole build.
- **The tests that start a fence run on the company's own Mac, for each commit of `co`'s main whose checks passed:** macOS
  starts no sandbox inside another, so a session cannot run them. The daemon starts them where `version.toml` has the
  machine build the versions (`here = true`). Their programs are built in a fence and started outside of it, with an empty
  home and none of the daemon's variables. A team lead hears when other tests fail than before, or
  when others are left out since the machine has no program for them. Nothing waits for them.
- **A module `sandbox` of a test program holds such tests.** No other test runs there, and a list is not kept.
- **What a command writes in the place of the commands' times stops the count of costs no more.** A byte that is no text costs its own
  line alone. A link or a pipe laid there is passed over and goes at the next look, and of a file longer than 4 MiB the rest is not
  counted. No command waits on such a pipe as it ends.
- **At most three drafts are open in a repository, without exception.** The line `Alone:` in a request's text says nothing
  any more. Each draft that the App or the owner opened counts, linked or not, and so do a design, a version, a page and a mend
  of the red main branch: none of them opens a fourth. One that no draft takes in waits too. The refusal names the three and
  says how a place comes free: two drafts are joined into one, by `co pr join`.
- **`co version` opens no request beside three drafts,** by the daemon's own call too. It stops before the trial, and a team
  lead hears of it at once, with the links of the three.
- **A ready request goes back to a draft only where one more may be:** `gh pr ready --undo` is refused beside three. One that
  the lints refuse stays ready there, and does not merge until it is mended.
- **On Linux, an edit right after another one is seen,** also where the text keeps its length: a file's stamp is given only
  once a further write gets a later time.
- **Two open requests with one head that go into two branches are looked at once each:** where the head touches no code,
  each pass of the index compared both again while they stayed open.
- **`co unreleased` and `co settings` name two more switches that are off:** `[speech]` and `stumbles` of `page.toml`.
  `co settings check` asks an entry in `unreleased.toml` for each.
- The line of a member's own request, at the start of a session, tells the verdicts before the merge and the checks, those that ask for changes first, so that long names of checks push none of them out. The heading above names `co pr state <link>` for the rest of a line that is cut.
- **`co` builds its next version over what it compiled for the one before,** with the profile `work`, in one folder. The
  tests for macOS alone run only for a version that changes them or the code that they answer for. The folder is emptied for
  another compiler, on a short disk, and by `co run anew` of `co`'s own repository.
- **`co pr hand` writes your own review, and how to see a row live, again once you changed them in the form at the same head.**
  Where you left the words on a row as they were, newer ones in the task stand.
- **An author hears once of a failed check,** however many others still run beside it.
- **Whoever linked a request of a bot that the settings do not name hears again that every review is in,** with the command of
  its merge line.
- **The text of a change names a binary file and how long its patch is,** in place of its bytes, and cuts a line that is longer
  than a part, with a word on how much of it stands in the file alone. Code with a zero byte in it is shown whole.
- **`co verdict --last` goes on where it asks its giver to write to the author,** as after a `changes` beside the seats: the turn no longer ends over that line.
- **The end of a workflow's run reaches the member who started it,** also where the call that started it ended behind the turn's last act.
- **Every finding that a merge left open becomes a row of the plan, a medium or high one too.** With one of those the row stands first
  in its task, and it is named for the request's author. The findings on a request that `co pr join` closed go with the one it went
  into. Such a row is called `Left` and the request's number.
- **What a push hands over for its build goes in every case,** also where no build of it begins or the daemon starts anew meanwhile. In a
  large repository each took some MB of the disk for good.
- **The first lines of a review count each caller and user that has no line.** Who may run a changed `drop` was not in the
  number where the users of a changed type took the room.
- **A caller with several changed names is told as unsure where any of these uses goes by a trait or a closure.** Before, the
  first line alone decided it.
- **Four more words of the daemon that ask nothing wait for their reader's next turn:** that a wake read more than its
  conversation is compacted at, that a draft in line could not be read and is looked at again, the managers' copy of a done
  row that does not work, and the drafts of a design for all but its writer.
- **A part of a repository that can't be read takes no other part with it.** Each cargo workspace, each crate and each language stands for itself: `co callers`, the traces and the lints use what was read, and one line names each part left out, with its own error. No function counts as one without a caller while code that was not read names it. Before, one crate that didn't compile left the whole repository unread. In other people's code, a `Cargo.lock` that fell behind its `Cargo.toml` is brought up in our copy. What was left out for a cause that may pass, such as no network, is tried again after an hour. Rust that asks for a nightly compiler is read too. So are examples and benches, as tests are. Where a build script fails, the line has the script's own words, such as which program it did not find.
- **The end of a run, a merge, a merge line that stands and a row over its time are told at the piece that they are about.** A
  run remembers the row or the review that it was started from. What is about two pieces is two messages.
- **A plan write tells each changed row at that row.** Where it ends a row, it names the worker who was not told, and how to
  reach them.
- **An approve that waits for answers is told at the row of its request,** to whoever goes on with it.
- **A team lead hears what a version costs more, that a release was built and that a trial is over,** and no worker by name.
- **What `co` itself says of a piece of work waits at that piece:** the end of a run that was added with `--row`, a red check,
  what reviews found, and the ask of who took a review. Whoever works on the piece reads it, and a member that works on
  something else is not interrupted. One at rest that has the row hears at once that something waits there. A message about two
  pieces or none goes to the member, as before.
- **A word on a decision, a draft and a later look are pieces too:** `co msg send architect/cover/acme/shop#7` and
  `co msg send developer/look/T-0001/Menu` reach who has them.
- **Open asks move once,** as the first daemon of this version starts: one that a member has of a single piece of theirs goes to
  that piece, and stays read where it was. A parked ask stays where it is.
- **`co msg hand` and `co msg park` are for asks that came by name:** both refuse one at a piece, which goes with the piece.
- **Who left a row for another piece is not asked about its time** before going on there.
- **Whoever reads of a request reads how it stands:** a message or a prompt that names open requests comes with a line for each, up to
  five: whom it waits for, its whole head, its verdicts, whether it merges, its checks and what is missing, from what the daemon
  keeps. A verdict and `co pr hand` end with that line too, once the daemon knows the head.
- **No duty of `co` tells a worker by name what belongs to a piece of work**: their chat may work on something else by then. What
  names no piece goes to a team lead: a folder to clear, a weekly run, a used-up limit of GitHub. By name go what a chat has to do
  itself, as with its hold of Docker's machine, and the notices to a member whose chat always keeps its conversation.
- **What ends by itself soon is told to somebody who reads it.** A free place in line, and the question whether work on a row
  goes on, go to the team lead while the row's builder works on something else.
- **An ended merge line, an item of the owner's list and a message that nobody read or answered** are told at the row they are
  about, else to the team lead of its task. A parked message that comes back is told at that row, else to the member whose queue
  it is in.
- **Until the daemon knows who works on what, no duty of it tells a worker anything**; its next look does. What tells
  nobody, or leads and managers alone, goes on meanwhile, and so does the exchange of chats. What it can't put off goes to a team
  lead.
- **What people of the repository write on a pull request comes into the chats by itself,** quoted: a comment and a
  review reach its author with their words, those at single lines too, and each reviewer who judged the newest commit.
  A review's hand-in prints what its conversation lacks of them and of the request's thread, once. Of anybody else the link alone comes, as before.
- **Cargo and the compiler tell which tests a change affects:** a file that a raw text, a text over two lines, a macro or an
  attribute names picks the test that reads it, and a word in a comment picks none. A build script counts by what it prints
  to cargo, under any name of its file. A program below a folder `examples` is a program, and a feature such as `testnet` is
  none for tests.
- **A member approves a pull request on GitHub only as a team lead of its task or as a reviewer who approved it, and only once its reviews are finished.** The gh of a member's session refuses every other approval, by `gh pr review`, `gh api` or GraphQL, and says what is missing.
- **`co pr merge --decision P-…` gives the approval that GitHub still asks for** once its merger has read a decision that does not link the pull request. Before that it prints the whole command that goes on.
- **`co verdict` with `changes` names who hears of it while nobody who leads the task is at work:** the managers. Beside the
  seats, where nobody is told, it says to write to them.
- **A manager outside the task reads how its reviewed change gets merged:** whose rest to end, or how to join the task. The
  message named `co change merge` alone, which refuses them.
- **A review tells who may run a changed `drop` apart from who uses a changed type.** What names the type of a function that
  another repository's trait runs has a title of its own. Who names a changed type is no longer marked as unsure, as if a
  trait stood between. Each index is made anew once, in a new form; until then nothing is told of its callers.
- **A manager who hears that every review of a change is in** reads which roles merge it, by the settings, and who of them is at work.
- **Whoever records a decision says that it settles something:** `co decision add` without `--settles` records nothing and asks for
  it, and names `co decision none … --because question` for words that only ask. No line is taken for a question by its first
  word or its question mark any more: not there, not in `co decision sort`, and not in what follows a choice of `co ask`.
- **The table shows who reviews each open request:** for each review that it needs, who reads it and since when, that it is free,
  that it waits for the answer about the design, that nobody can take it, that its work is stopped, or who approved it or
  asked for changes. What each reviewer answered in it before stands there too. The table is told anew as a review is taken,
  passes on or comes in.
- **GitHub's hourly limit is counted for a member's `gh` too:** a call that takes a token of the App from the daemon stands
  under its member in `co github`, by its route and without its values. When a limit runs out, the alert names the largest
  caller of all, and where that is a member, they hear of it at once.
- **`co github` and `co costs` read the daemon's own folder** where another harness sets `HOME`, in place of "nothing asked".
- **Whoever waits for an answer or a run takes another row meanwhile:** `co take`, its list of free rows and the piece named as a
  turn ends count the same rows as waiting, so none of them names a row that `co take` refuses.
- **An ask keeps the row that waits for its answer:** the one that `co msg send --row <task>/<row>` names, else the one that the
  text names, else the one of a request linked there, else the only one that its sender holds. The send says which it is.
- **What excuses a row is about that row:** an ask, a question or a run for another one does not, nor a run without a task. One
  for a whole task excuses the only row held there. An ask that tells no row spares its sender the reminder alone, and
  `co take` names it in its refusal.
- **Whoever took a row that a request carries is one of its authors,** of whatever task the row is, also once they let go of it:
  their review of it is recorded beside the seats, fills none and holds no merge. What they said before their row went in, an
  approve or a `changes`, counts no more. The same holds for one who let another go on with the request.
- **The whole functions beside a plain read or search stand behind the command's output,** between two lines that say that `co` added them. There they have all that a session shows of an output, `CO_OUTPUT_SHOWN` or 30,000 characters, in place of the 10,000 of a hook's text. Behind an answer of the Read tool it is 128,000, and behind one of the Grep tool 20,000, as Claude Code shows no more of it. Each function with a hit stands whole, without a bound of 60, and those past that room are named. The command's own output stays as it was. Of an output that is cut to its two ends, these bring their functions too. A look that takes too long says so in one line.
- **A run is refused where it holds a commit that GitHub has in no branch, no tag and no request**, as it does what a stranger pushed
  over, also where the runs stay on this machine. What a branch or a tag of the repository or an open or merged request of its people
  holds goes on. So do commits that were made in the clone, unless a stranger's open request lists them. For another one of yours,
  `git push -o unchecked="<why>"` to a branch says whose it is.
- **A stranger's request that lists commits of your own branch or merged request stops none of your runs**, also without another
  machine and in a clone behind its branch: before a run is refused the clone gets the branches and tags it lacks, and none of its refs
  changes.
- **`co callers` hands over no change that holds a stranger's commit**, be it below the last one or of a closed request.
- **An approval from the owner's account is the company's by one exact line:** `Approved at <commit> by the company agent.`,
  with the whole commit and nothing before or after it, as `co` writes it. Any other text there is the owner's own word.
  Whoever approves by hand for the company writes that line.
- **"Changes requested" as a first line counts on a review that only comments.** An approval that begins so is an approval.
- **A review of a draft lies in its form alone,** `<work>/<member>/forms/<repository>-<number>.json`: `co verdict` on a draft
  writes it there, `co` tells the reviewer once the request is ready, and `co verdict <link>` hands it in. Reviews of drafts
  that `co` kept elsewhere are moved into forms at the first start.
- **A new lint, `words-decide`,** names each place in Rust where code goes by the words of a text: a sentence in
  `contains`, `==`, a `match`, a list or a pattern, and each word looked for in what a program printed or an error says. It
  tells of the places that a change adds. What `FromStr`, `TryFrom` and `Deserialize` read of a text is left out. A project
  sets its mode in `lints.toml`.
- **A row that comes back finds the conversation that knows it.** A row's end begins no
  empty conversation any more: only `co take` of a row that the present one does not know leaves it. A review
  that a conversation gave counts for no row.
- **Who waits for somebody else may take the next row at once.** A row that waits for a run of its own frees nobody, however
  long the run takes.
- **A member at rest is asked for no summary at a turn's end.**

## 0.11.0

**What you have to do**

- **Raise four limits of `lanes.toml` by 7.4 % after the update, to keep them where they are:** `programs_need_gb`, and
  `least_gb`, `most_gb` and `clear_under_gb` of `[copies.room]`. A GB is 10^9 bytes there now, as in every other setting
  and message, where it was 2^30: 40 becomes 43.
- **`co task new` without `--goal` is refused,** and printed again with a place for it: a script or a text of yours that
  opens tasks names what each is for. With `--into <task>` the open task keeps its own goal, and none is asked for.
- **Before the update, write into the cell `feature` of each open row what it builds, or `none`,** where `before` in `[points]`
  of `questions.toml` asks about the owner's points. A dash or an empty cell was the word for a row that builds nothing of
  the owner's; from this version on such a row is offered to nobody and refused at its take, also where `co pr link` would
  take it. One that somebody took already goes on. The lead of its task hears of each free one.
  Add the column to the table of `build/templates/task/plan.md` too, or every row of a new task leaves it open.
- **Take the set `designed` out of `questions.toml` before the update,** and every scope `designed` that a set names:
  this version knows no such scope and refuses the file while one stands. The question on each point of the owner takes
  its place.
- **Say in `unreleased.toml` why each switch is off that `co settings check` names now:** it reads the switches from
  the settings themselves, so it finds ones it missed: `enforce_reviews`, `gate.merge.self`, `lock.on`, `news`,
  `named_rows_free`, `reviewers_called`, `fresh_start`, `next` and `follow` of `version.toml`, the page's `providers`, `for` and
  `rest` of `fresh.toml`, `programs_need_gb` and `silent` of `lanes.toml`, `day` of `reader.toml`, `long_run` of
  `triggers.toml`, and `closing`, `ways`, `traces`, `bonds`, `points`, `points.before` and `uses` of `questions.toml`.
  `co unreleased` prints each that has no entry. `off` in an entry is read past; take it out. A feature on trial stays
  under "On trial" until its entry goes, also while its switch is on.
- **Take the table `[versions]` out of `page.toml` before the update:** this version refuses the file while it stands.
  `co` no longer reads which versions a repository pins for two networks. The question `versions.read`, the view of the
  page and the page `versions` that a mention in Slack could quote are gone. A check in that repository can tell it.
- **Take `.github/workflows/callers.yml` out of your repositories before the update:** the workflow that it calls is gone.
  The daemon makes the index of each repository that a project in `projects.toml` names. `co settings project` lays no
  workflow, and says where a project is missing.
- **Name `started` in `kept` of your `[lock]`,** in the daemon's state `~/.local/state/co/<id>`, and lay the lock before you
  take this version, also where you start nobody by `co start`: that folder says which program is which member, and this
  version asks it about each caller. Where `kept` names the whole state folder, `started` is in it already.
- **On a machine that is no Mac with Apple's chip, install the toolchain that reads your code of Rust** before the update,
  where the daemon runs: `rustup toolchain install 1.100.1 --profile minimal`. Without it no request gets the lints of Rust
  or call paths there, and a request from outside that was tried without it gets them only with its next commit. On a Mac
  with Apple's chip `co` lays that compiler itself.
- **The lints of JavaScript and TypeScript ask the compiler of TypeScript itself,** on each branch of a repository that has a `package.json` or a `tsconfig.json`. The author of a change hears of branches on one value, with the cases of its type that none names; of flags that stand for one state; of a loop in a loop over the same data; of a request in a loop, through the functions that send it; and of a name that nobody uses. Only what the change adds or makes worse is told. The commits of outside authors are read in the sandbox of macOS.
  Take `[lint.unused-code.entries]` out of `lints.toml` before this version serves: it no longer reads that key and refuses the file. Which files start is read from the project.
  On the daemon's machine make the folder `~/.local/share/co-typescript` with `node`, a link to Node 22 or newer, and `typescript` 7.1.2 by `npm install --prefix ~/.local/share/co-typescript --ignore-scripts typescript@7.1.2`. Without it a line says that the scripts were not read.

**What you may add**

- **`co change open <task> --body-file <text>` has a branch reviewed without a pull request:** it gets a number, `C-0001`, and its reviewers are called as for a pull request. They take it with `co change take C-0001`, read it with `co pr diff C-0001`, or with `--since` what changed since their last verdict, and give their verdicts by the number: `co verdict <task> C-0001 approve --sha <commit>`. Opened again after more commits it keeps its number and is read at the new commit. `co next` names it to whoever moves it next, up to the team lead who merges its branch. `co` does not see that merge: the change stays open, and `co next` goes on naming it to the lead, until a pull request shows it and is merged or closed. The questions to authors and reviewers are asked once a pull request shows it. `co pr link` on that branch makes the pull request a second name of the same change, and the verdicts given before count on. Once a store holds a number, a `co` before 0.10.0 misses it: do not go back to one.
- **A change goes into the open request that fits it,** a draft too: `gh pr create` is refused where half of the files of the smaller one are files of both (one file alone counts only between two changes of at most two), or where the rows of both serve one feature, and names that one with `co pr join`. A line `Waits: <why>` or `Alone: <why>` in its text opens it all the same.
- **At most three drafts are open in a repository beside its ready requests.** A fourth is refused with the one that lies nearest. A fork's, one of nobody on the staff and one that says `Alone:` or `Mends:` do not count. `most_drafts` of `[[main]]` in `runs.toml` sets another number.
- **A reviewed change goes into the main branch of a repository on this computer:** `co change merge C-0001`. The daemon
  merges the very commit that the reviewers approved, once every review is in and each test of `[[gate.merge.tested]]`
  passed on its files. It overwrites no file that somebody changed in the checkout. In a new company the manager and the
  developer may merge.
- **`co callers tests` prints the tests that a change can affect,** how many of how many first. It needs no index of the change: the
  index of the nearest commit of main that has one tells what each test can run, and git tells what differs. A program that a
  test starts counts, and so does an implementation of a trait where the test calls the trait and reaches the type. A new test
  is among them by its name. A file that no code reads affects none; `Cargo.toml`, `.cargo` and what else builds everything
  affects all. Where the index cannot tell, it names all tests of the package and of those that use it, and says why.
- **`co init` opens the first task, `T-0001`.** Outside a Claude Code session nobody manages it yet: the first session that
  opens another task manages both. Its plan has one row, `First`, free for a developer, who joins the task by
  `co take T-0001 First`.
- `login` under `[owner]` of `company.toml` may be left out in a company whose owner has no account at GitHub. No comment,
  review or merge on GitHub then counts as the owner's, the board searches nothing by their login, an act on their account
  is refused with the setting that is missing, and `co settings check` says so in a line.
- **`co init --project <folder>`, once for each, makes a company that works on projects of yours on this computer.** Each is
  a git repository below your home folder and gets no file. It stands as a `[[repository]]` in `company.toml`, with the
  branch it stands on as the one its reviewed changes go into. In the folder of a company that stands already, the command
  adds the projects there.
- **One member may hold every row of a feature.** `co take` gives a member a row of the feature it is at, also one that waits for a row of its own, and a team lead's plan may name it for each.
- **`co pr pass <PR> --file <file> --because "<why>"`** lets a team lead of the task pass a file that the lints can't read for a fault of the tool. It holds at later pushes too, for that file and these lints. The task's log keeps the reason.
- **`co callers of`, `traces` and `uses` take the link of a pull request as well as a commit,** in any folder: they read it from the daemon's copy, from the base that GitHub names, and fetch beside it what the copy lacks. `traces` prints the traces that the daemon kept of the request, as before, and follows it where none are kept or `--since` is given.
- **`co callers` says what is missing and what to type next** where a commit, origin's main or a clone is not there.
- **The lint `program-start` asks about each place in Rust where a change starts a program by the standard library itself.**
  It is off; `mode = "told"` below `[lint.program-start]` in `lints.toml` turns it on.
- **A member at rest begins an empty conversation once the cache no longer holds its long one:** `[rest]` of `fresh.toml`
  says above how many tokens (`over`) and how long after the last call (`cached = "1h"`). It holds too where an account
  reached its limit since that call, by the file that `budget.toml` names. The end of a turn asks for the note while the
  cache holds the conversation. Nothing is cleared without that note, while the member writes a row or owes or awaits an
  answer, or for a manager or a team lead. Without the table nothing changes.
- The page can put a member on one row of a task's plan (`assign` with a `row`). The program writes the member into the row's owner cell, whoever the row was for or had it, and tells the member, the one who had the row and the task's team leads.
- **`co change merge` can ask for a passed run of every test of a project,** by a row `[[gate.merge.tested]]` with
  `repo = "*"` alone; a new company has it. An older one names the commands in `programs` of `lanes.toml` too, or the queue
  starts none. `co` finds the command in the commit: `cargo test --workspace`, `forge test` or the script `test` of `package.json`,
  each in the folder of its project, and a project with several needs a run of each. A run that keeps to picked tests does
  not count. Where it finds none, the refusal gives the row to write. A repository with a row of its own goes by that alone,
  and a change of the company's own files by the check of its settings.
- The page tells of a press that got no answer: which kind it was and what came instead, never what was typed.
- **`co callers make` needs no clippy beside it:** it lays the one that `co` carries, so a trial of a new version shows that its builds work.
- **A member needs no Claude Code:** `co start <role> -- <program>` runs any program in the terminal as a member, such as
  `reviewer-1`, or by the name that `--name` gives. The daemon knows it by its process, never by a variable or a flag. The
  name can be started again once the program ended.
  - **Refused:** a start from inside a member's session or from a macOS sandbox, a name that somebody else has, and a role
    that `[lock]` of `shell.toml` leaves out.
  - **Without `[lock]`,** nothing tells a program that left its session behind from one that you started.
- **`second-look.toml` names files that only some roles read again after a push:** `[[only_read_by]]` with `files` and
  `roles`, also for a new file and one of `all_read`; with `roles = []` such a file calls nobody. An approve that names
  the file is called all the same. `[[always_read_by]]` names files whose change these roles always read. A role whose
  verdict nobody gives is refused.
- **The index of who calls whom has a reader for each language,** and a repository with two gets the parts of both. Where one
  gives none, a line says why, and the other part stays. JavaScript and TypeScript are read by the compiler of TypeScript
  7.1.2 in `~/.local/share/co-typescript`, in one run with their lints: all scripts below a `package.json` or a
  `tsconfig.json`, at the top or in a folder, without the project's packages, and nothing of the project is started. A name
  of one of the project's own packages leads to its source. Without the compiler a line says so. Scripts of a request from
  outside the company are read in the sandbox of macOS.
- **`[store] writer` of `approvals.toml` may be left out:** the company's main checkout then writes its task store.
- **Have `co take` ask about the owner's points,** with `before = "<the question>"` in `[points]` of `questions.toml`,
  after the update: an older version refuses the field. Without it a take asks nothing about them.
- **`co init` makes a company of an empty folder below the home folder:** it makes the git repository and writes the
  sample company that the program carries, with a repository on this computer alone named after the folder, and the
  folder itself where the sample says `your-company`. Its settings stand in `build/company.toml`, beside a copy of the
  program in `bin/co-current` and a link to them, which git leaves out. The owner's name comes from git's `user.name`,
  the address is the one git signs a commit with; without a name or an address it writes nothing and says which
  `git config` to run. A git older than 2.42 is refused before anything is written, with where to get a newer one. It needs no account at GitHub and names none. It commits, with the version of `co` in the message,
  and names the next two commands.
- **`co run list <number>…` tells of these runs alone, the ended ones too.** It reads their files and no other's; `--all` reads those of every run.
- **The first build of an open request compiles what it changes alone.** Its folder begins as a copy of main's, and each
  folder of a repository now stands at one path while it builds, so cargo takes the packages of main's build as they are.
  Two builds of one repository follow each other. A folder that can't be removed keeps no other from going.
- **Ask the author about each point of the owner that a row of the request builds,** with `[points.question]` in
  `questions.toml`, after the update: an older version refuses the section. Its `name`, `text` and `card` are those of
  any question.
- **A project that builds a library in C with `make`** gets its lints and call paths on a Mac with Xcode.
- **`co` sees which sessions go on with older settings.** `co settings stamp` writes into `.claude/settings.json` a stamp of the file itself, `CO_SETTINGS_STAMP` in its `env`; each session's hooks hand it to the daemon. `co staff list` marks a member whose session ran with another stamp at its last call, and the team lead hears once of one that calls on with it ten minutes after the main checkout had the new file, also where nothing else moved: such a session compares its settings every ten minutes. Add `"CO_SETTINGS_STAMP": ""` to `env`, then run the command in the checkout after each change of the file: `co settings check` refuses a stamp that does not fit.
- **A member in another harness reads no `.claude/settings.json`,** so it has no stamp and is never marked: its rules are those of its own harness.
- **Keep the changes of some roles on this machine:** `guarded` in `[leaves]` of `lanes.toml` names roles and repositories.
  Changes that such a role tests there stay until they are pushed, though those of others go. `co run add --server "<why>"`
  lets one run go.
- **`no-caller` leaves libraries for tests alone:** it asks only about crates that a program calls, itself or through others. A library that tests alone use was asked about where it starts a thread or serves a route, or where another such library calls it. A function that serde's attribute names on a type inside a function has a caller now.
- **The daemon records what each test runs, so a change picks fewer of them.** At a commit of main it adds the run
  `co-recorder <commit>` to the queue, in the lane of the build server: once the last record is more than 20 commits behind or
  a day old, and while nobody waits for a place. It ends that run once somebody waits, but for one a day, which goes to its
  end. A test then counts as affected where it ran a changed function there; without a record, where its code can reach one,
  and `co callers tests` says so. A repository whose recording gave none rests for a day.
- **For it `lanes.toml` names `co-recorder` among the `programs` of `[leaves]`,** and the server's image holds the program and
  `cargo-nextest`. `[record]` sets the limits: `commits = 20`, `after = "24h"`.
- **The disk frees itself:** with `[by_itself]` in `disk.toml`, the daemon starts the run of the page's button without a
  press once less than `below_gb` is free, for the `kinds` named there and only for what nobody used for the time `unused`.
  What no member's command may remove stays, and so does a cache with `by_press = true`. The manager gets one line on what
  went; a stop of all work holds it back.
- **`co settings` says which parts a company may still add,** on standard error behind the names: GitHub, the App, launchd,
  Claude Code's hooks, Docker, a build server, the page and the model files, each found or off, with what it brings and how
  to add it.
- **`co unreleased` lists what is built and does not serve yet:** what a setting switches off, what is on trial, and what
  `main` has beyond the version that runs. For the first two write `build/unreleased.toml`: for each switch what the feature
  does, why it is not on, what it needs, who turns it on, and for a trial its last day and its lead. Past that day the daemon
  asks the lead once. With the file there, `co settings check` refuses a switch that is off without an entry, and an entry
  whose switch is on.
- **The contracts of a Foundry project get the traces too:** each function, modifier, variable and type, up to the
  functions that somebody outside can call. The daemon's machine needs the versions of solc that the projects name,
  installed by forge; one that is missing is named. Libraries that stand in submodules are fetched from GitHub by their
  commits, without a sign-in. Nothing of a project is started. A step whose code is chosen as a contract is deployed or
  called is marked unsure, and so is what a change does where no function stands.
- **Whoever is called first for a kind of file is called again when it changes:** an entry of `[[always_read_by]]` in
  `second-look.toml` may name `importance`, beside `files` or in their place. Its files are then those that the
  `[[review.path]]` tables of `routing.toml` give that importance. One that `routing.toml` does not have is refused, and
  so is an entry with neither.

**Changed**

- **A request whose base branch a merge deleted gets its index and its traces,** compared with the main branch. Before, the pass over all requests ended with an error.
- **An approved request that a bot opened waits for its merge line,** in the note on approved requests too: that one named
  the bot as whoever merges it.
- **A build in the sandbox names the oldest macOS to build for,** by `MACOSX_DEPLOYMENT_TARGET`, as the compiler gives it. The packages that compile C asked `xcrun` for it, up to 41 seconds each time.
- **A build of an index outlives the daemon:** it goes on over a restart, whatever changed, and the daemon that comes next
  takes its result. `co update` waits for no build, and leaves the program and the clippy of one that goes on in place.
- **A merge that changes nothing the daemon read no longer restarts it** once it read `docs/org.md`.
- **A build of the index can start programs of this machine that its sandbox hid,** such as another language's compiler. `build/compiles.toml` names their folders in `starts`, and folders of files under `[reads]`, each by the variable that tells a build where it is. `co` refuses a folder that members can write, one near a closed place, the home folder and its own state. A request from outside gets the programs, never the folders of files nor what main's builds made of them: its build then begins with an empty folder. Without the file nothing more opens.
- **A build of an index that a signal ended says which one.** Its reason was a line of its log, as if that step had failed.
- **A change without code builds no index of who calls whom.** The head of a request that touches only texts, settings of a
  build or the versions of dependencies is not compiled, and `co callers` says that it touches no code. The newest commit of a
  main branch with nothing else since the last index waits until a request with code is compared with it.
- **A point answered `changed` at `co take` goes to the owner before any code,** with his words, what is proposed in
  their place and why. That row rests until he answers, and the others go on. It rests too where he could not be asked,
  or his question was taken back, until `co point` asks him.
- **`co take` refuses before it gives a row** a proposal or words of his that are too long for one question, and a point
  that is left to a row which leaves it back.
- **`co point <task> <row> "<point>=<answer>"`** answers a point anew while the row is in work; the newest answer holds,
  and a new proposal is put to him.
- **What differs from the owner's words is put to him:** a point answered `changed` at `co pr link` goes on his list as
  one question, with his words, what is proposed in their place, why, a yes and a no. The approve of the reviewer that
  judges the points and the merge wait until he says yes; the other reviews go on. After a no the point is answered
  again. That reviewer reads his answer at each verdict, with what he adds to a yes. His words are never cut: longer than
  one question holds, `co` says how to name the part. The same proposal is asked once, and he
  is asked about none while another can't be put to him. A new answer names the question that still asks about the old
  one, with the command that takes it off. The leads of the task hear of it
  once, and the managers read it with their next call.
- **A row that names no feature is told to the task's lead** too, where somebody else writes the plan: by the feature of
  its row alone a point of the owner reaches a request.
- **An index that was being built when a new version of `co` came is kept.** The clippy that `co` carries is named by its
  source, compiler, system and way of building. Before, its bytes named it, and they differ between two builds of one source:
  the finished index was built again, and every crate of every project compiled anew.
- **`co git commit` formats a file by the edition of its crate,** as `cargo fmt` does. It went by the `edition` of
  `rustfmt.toml`, so where the two differ the commit held imports in an order that `cargo fmt --check` refuses.
- **`git commit` formats the Rust files it takes** where `format` in `lanes.toml` names the toolchain. A file with changes that are not staged is formatted as the commit holds it, and the folder keeps its own. `--no-verify` leaves the format out.
- **`co callers` of a commit without an index names the last commit of main before it that has one.**
- **On a Mac with Apple's chip, `co update` and the index of callers compile with a compiler that `co` lays itself,** in `toolchains` of the update's folder, from the archives of the Rust project and by their SHA-256. The first use fetches about 216 MB and takes 1.1 GB of the disk. A machine with another system keeps the compiler that rustup has.
- **Every lint asks about the same contracts.** One in `mocks/`, `lib/` or `node_modules/` is no longer asked for a test, and
  one in `scripts/` or `e2e/`, or named `.test.sol` or `.spec.sol`, is no longer asked about by the others.
- **Each git that co runs in a copy, a lent repository or somebody's clone takes the same switches:** no hook, no attribute
  and no setting of that repository starts a program or changes what a file's bytes are. A run on the other machine gets each
  file of its commit, one that `export-ignore` names too.
- **The folder that a build of an open request copies stays while it does.** A look at the ended requests meanwhile removed it, and the build waited for its next turn.
- **The index of callers builds again after a build that was cut:** the locks that git left in its checkout go first.
- **A damaged index of callers is made anew.** One that a power cut had left short ended each look at its repository with an
  error, or answered nobody for good. An index is on the disk before it takes its name.
- **A damaged record of a started program in another store no longer stops the commands that a terminal alone may give:** it is
  passed over, and the log names its file. One in the store of the command refuses them as before, and the refusal names the
  file. So does a store that is there and does not open.
- **Each feature a decision asks for is a point, `P-0001.2`,** numbered in the order it was first named; the number
  stays when the features are written again. `co decision add` and `co decision work` take `--asked <feature>=<words>`:
  the part of the owner's line that the feature answers, as he wrote it, found on the line its source cites. Both
  print what of that line no point of any decision from it takes up: each sentence no point touches, and the longer
  pieces that a point leaves of one. `co decision show` prints the points. A decision written before has points without words; a version before this one reads the new rows and passes
  over the words.
- **A new decision wakes nobody,** be it for the company, a task or a row: each member it holds for reads it beside the next message, command or start, once. Where it takes the place of another and holds no longer for a member's open row, that member reads there that the old one is over. `co decision add` prints `told:` for each such line, and `woken:` no more.
- **A design is no row's work:** a design whose link names no row no longer counts as the work of a row that its author has. `co next` goes on naming that row to its member, and the row comes free again when nobody works on it.
- **`co pr link` is typed once.** Where a change has no index of who calls whom by then, `gh pr ready` asks its author about
  the call paths, and so does `co` before it marks a draft ready.
- **One `gh pr ready` is enough:** a draft whose last commit is not built, or for which no place is free, waits in line, and `co` marks it ready once both are there. Where something else holds it back by then, such as what a lint found, its author hears what. One whose lints could not be read waits, and its author hears why.
- **A draft never counts among the open requests of its repository,** also one whose checks passed: only those that are ready do, and the places that were promised to somebody in line.
- **A draft whose branch only merged `main` since its author approved it is still finished:** it waits in line for a place
  without a second approve. Where GitHub has not told of its last commit yet, the approve at that commit alone counts.
- **`co pr diff` and `co verdict` fetch only what your clone lacks:** where it lacked the head they fetched the whole history, about 10 s for a large repository, and now under 1 s.
- **A request waits for each file that a refusing lint can't read,** at `gh pr ready` and before the merge. Where the cause lies in the tool, such as a crate that can't be fetched or a build that failed for want of a compiler, it is tried again by itself, and the task's team lead hears of the file once, of a draft's too.
- **A later push that brings a refused place, or code that a lint can't read, turns the request back into a draft.** Its author hears why, with the compiler's words.
- **A file that a request touches for the first time calls each reviewer again,** also one that `main` held before, or
  the old path of a moved one. Until now only a file that is new altogether did. A file that the request changed before
  the approve calls those who named it, as before, and the lists of `second-look.toml` go on sparing theirs.
- **The index that an author waits for is built first:** that of a draft whose `gh pr ready` was refused for want of it, in the order of the refusals. Finished requests follow by their newest push, then the other drafts by theirs, whatever order an older version left. A restart of the daemon leaves a request its turn; one whose build went on at a crash goes behind the others.
- **That refusal says how many builds stand before the request's own,** and about how many minutes they and its own take.
- **The first start of a version keeps every comparison that git makes:** two made at once in one repository no longer take each other's folder away.
- **The index of a request no longer waits an hour because the folder of its build was full:** a folder goes once another
  build that adds as much would pass its bound, and a build that still passes it is made once more at once, from an empty
  folder.
- **A generated file counts in no read of a change.** `co pr diff` names each file that the `.gitattributes` of the default branch mark `linguist-generated` with its size, in place of its text, and the limit of a read since the last verdict leaves it out.
- **A guard of a contract is tried without its check also where only its condition changed,** that of an `if`
  around it, that of a modifier, or what the function gives the modifier.
  Before, only a guard with other words counted as new.
- **A refusal through a helper is a guard too:** the call below an `if` of a function that never comes back, by what the
  compiler tells of that function.
- **A guard without a test is a hint that is right or not given.** What a `require` calls happens while it is off too, a
  modifier that another contract overrides is not tried, and where a test fails anyway or sets the block itself, the guard is
  named to look at by hand. `co pr link` names what gets no switch.
- **A package that cargo left half unpacked is unpacked again under the lock:** before `co cargo` starts a light
  command, it moves each package folder below the sessions' cargo sources that has no `.cargo-ok` to `registry/aside`
  in that cargo home, while it holds cargo's own lock on the package cache. A file in it whose name the lock closes, such
  as `.env`, made every unpack after the first fail. While another cargo holds that lock, nothing is moved: that one may
  be unpacking.
- **The daemon compares a head once for all bases that it left at the same commit.** Each time `main` moved on, git was asked
  again for a change that had stayed the same.
- **`co callers of` and `traces` name the command to type again** where the head of a request has no index yet.
- **`co disk` and `co settings check` name each path that `keep` of `disk.toml` holds and that is not there.** A run deletes nothing while one is missing; before, only the run said so, and only of the first.
- **The daemon takes a rest and its end from a team lead too:** `co staff rest` failed for a lead with "may not hand in a line `rest`".
- **A team lead who is switched off in `limits.toml` runs no task meanwhile:** its other lead, else its manager, gets the
  notices, the moves and the merge lines. Until now some notices went to the lead who is off, where nobody read them.
  The lead keeps the right to change what the task decided.
- **`co pr link` and `co change open` ask about each point of the owner before they take a free row,** as `co take` does.
  They write nothing until each has its `--point "P-0001.1=as asked"`; a point answered `changed` goes to the owner, and
  the row rests until he answers. Before, a row taken by a link was asked nothing.
- **The daemon compares two commits once for the lints too.** Each `co pr state`, link and verdict made it start four
  programs for a compare that it had already.
- **`co settings check` under the lock of macOS no longer calls `compiles.toml` wrong:** it says that the folders are not
  checked, since the lock keeps it out of the closed places.
- **Among the main branches, the index of the repository that somebody pushed a request to last is built first,** in each
  pass. The one built the longest ago went first, which is where nobody works.
- `co decision none` takes a line of the owner's words off the list of `co next` only once a second person confirms it:
  the task's lead for a manager's word; another manager for the lead's, and in a task without a lead. That person sees
  the line whole, beside the words of the decision it is said to confirm, and types `co decision confirm <line>`. Lines
  marked before wait too.
- **A pull request that was closed, opened again and merged is recorded as merged,** also where nobody saw it open. Its
  task kept the close, and what waited for it read "closed without a merge".
- **A request does not merge with a place that a lint refuses, nor before the lints have looked at its last commit.** That holds for a merge by hand and for one by itself, also where a later push brought the place. The owner's button shows it as a note and merges. The request merges by itself once the place is mended or the look has come. An approve waits for the look alone, and names what the lints did not read.
- **A file that does not compile keeps its request a draft, and from the merge,** as the lints can't read it.
- **What the lints did not read is told by its files:** each file with the reason, in place of one line for the whole change.
- **A pull request is read before its merge, and not once more after it.** `co take` without a row lists the free rows alone, and so does the word at the end of a row. `co look` still names what waits to be seen live.
- **`co callers of` and `co callers traces` refuse a name that the change does not touch,** given with `--name` or
  `--stricter`, and list the full names that end with it. They answered as if nobody called it.
- **A new version of co compiles no crate again for the index of who calls whom,** as long as it brings the same clippy. Cargo took each version for another compiler, by its path, so the first build of every repository and request after an update compiled all its crates from nothing. A version with another clippy still reads all of them anew.
- **`co callers` reads a packed script in one pass.** Where a sign beyond ASCII stood in its one line, each name was looked for
  on the whole line.
- **A line in a `Cargo.toml` and an example no longer have whole packages tested again.** A dependency that comes or goes as `name.workspace = true` picks tests by the changed code alone where another package asks for the same one all along, and so does a line of the workspace that no package names. An example picks the tests that start one.
- **A test that puts the path of a file together as it runs is picked where its code names the folder or the end of the path.** `co callers tests` lists each changed file that no code names.
- **A member of another harness whose plan refuses its turns counts as at its limit,** as one of Claude Code does: it is not
  asked why its work rests, and keeps its row until the limit lifts.
- **A point of the owner waits on a change of any size.** Before, `asked_at_once` counted the points among its questions,
  so a large change was approved and merged with its points unanswered.
- **On a Mac no program keeps the input of another one open:** `co` starts them one at a time there. Two that started at the
  same moment could share a pipe, and the one that read its input to the end then waited until the other ended.
- **A verdict on the request that a question links no longer answers the question:** it waits for words. The same holds for
  the owner's words and those from a chat or a meeting.
- **A refusal of the lints names the lint at each place,** and says what to do where a lint is wrong: write the code another way, and name the place by `co gripe`.
- **A point that its owner did not say yes to is open again.** `co take` of the row and `co point` show it with the owner's
  words, and neither takes the refused proposal a second time.
- **A repository of a project gets the index of its main branch as soon as somebody works there:** at the first `co run add` in
  a clone of it, or the first push of a branch. It is kept up to date for four days after the last of them. Until now it took
  a pull request that a task names.
- **A Rust repository without a `Cargo.lock` is read too:** cargo chooses the versions and writes the file to our own checkout alone. Such a repository had no index of callers.
- **The index of an open request is built before that of any main branch,** whichever the repository. A build that went on as the daemon crashed goes behind the others. The build of a main branch no longer runs on the slow cores of a Mac.
- **`co pr state` tells what `gh pr view` and `gh pr checks` were asked for:** the title, the branch, which checks run, and when and as which commit it merged. It takes several links, and without one it tells of the request of the folder's branch.
- **A restart of the daemon keeps what its builds left,** so the next index of a repository compiles what changed alone. Before the daemon had read any open request it took every repository for out of work, and removed the builds of all.
- **A row that leaves its feature open is offered to nobody, and `co take` refuses it,** where `before` in `[points]` of
  `questions.toml` asks about the owner's points: without one nobody is asked about them. The refusal names who fills the
  cell, and features of rows with the same files. `none` says that a row builds nothing of the owner's; an empty cell, a
  dash or a table without the column `feature` says nothing. `co pr link` refuses to begin such a row too, and `co plan`
  names each at its write. The sample's table of rows has the column.
- **A run, and a script by `co run hand`, finds cargo and forge itself.** `~/.cargo/bin` and `~/.foundry/bin` stand last on its PATH, whatever the PATH of the shell that calls. Such a run ended with `nice: cargo: No such file or directory`.
- **`co run add` asks each thing once.** GitHub is asked for its jobs while the rest goes on, for all runs of the commit at once, and the runs that the settings put beside the first share the answer. The code for macOS alone is searched once.
- **`co run add -- cargo test --workspace` runs only the tests that the change in the folder can affect,** in every repository of
  which `co` keeps an index, committed and pushed or not. It prints how many of how many. Where the change affects none, it
  says so and starts nothing. `--all "<why>"` runs every test, with those in the comments of the code. A folder whose main has
  no index yet runs every one too, and so does a command with a `--`: the line says why.
- **A run on GitHub's Mac is told by its last try:** where no machine came for the first try and the second one passed, the
  run was told as one whose tests gave no result. The later tries are now known by the names GitHub gives them while they
  run, and a run has no result only once GitHub's whole workflow run has ended.
- **`co run out` names the tests of a run that go on at GitHub,** and the command by which the manager ends them.
- **A run that is taken out tells when it ended,** so its minutes count as tests and no longer as writing.
- **A row with an open request is never called free,** also where another member linked the request.
- **On a full disk the programs of a run that died go after two hours too,** as those of a run that ended do; they stayed a
  day. Those of a run that goes on stay, however long it takes.
- **A build for `co callers` waits for a run whose process ended while its command goes on,** as the queue does. It began
  beside it.
- **`co run add` answers sooner for a commit that GitHub tested:** the log of an ended job is kept in the queue's folder
  for a day, so a second ask about the commit does not fetch it again.
- **Each claude that co starts without a window writes its cache for five minutes, not an hour.** Such a write costs $5 a
  million tokens in place of $8 on the newest Opus. `co shape ask` on a large change ran into its limit for that.
- **A short disk takes only what it lacks of the builds for the index of callers:** those of requests before those of main branches, the longest unused first. The daemon's log names each.
- **The end of a row asks about a run that was ended for its silence or its time,** as about any other that failed.
- **A start names only what is worth its reading:** of a member's `open.md` and its newer `next.md` the card names the newer
  alone, and tells whoever keeps a note of more than 16 KB to cut it. The role card is named by its file, so nobody asks
  `co roles card` for it first. `card/read.md` of the templates may hold `$card` for that.
- **"Answers later" wakes nobody:** whoever asked reads it with the next message.
- **`co cut` lets a member go on under a stop that excepts one of its rows,** and one that has no row left to do: it
  told each of them to wait. A member whose open rows are all stopped still waits.
- **`co take` asks about each point of the owner before the code:** for a row that names features which a decision in
  force asks for, it prints his words and gives nothing until each has `--point "P-0001.1=as asked"`,
  `"P-0001.1=changed: <what>; why: <why>"` or `"P-0001.1=in <row>: <why>"`, that row open and naming the same feature.
  The answers stand in the task's log under the row, the newest one holds, and a later taker is not asked again.
- **Templates in templates are read however deep they stand** in a script of JavaScript or TypeScript, and a script of more
  than 4 MB is no longer read for its buttons.
- **The end of a turn costs the daemon less:** it keeps each task's steps and the orders until their files change, and
  counts no row's time where only the next piece is asked for.
- **`co verdict` names all that keeps a verdict from the record at once:** the open questions, the answers still to judge,
  each wrong field of the findings file, and what the reviewer has to read first. An author who asks it for questions
  reads its own, those `co pr link` asks.
- **A version is published only once its program went a stranger's way on GitHub's Mac:** from an empty folder to a reviewed change on the main branch, without a network and without `gh`. The log of the build names each step and how long it took. A state of `main` that fails there is published all the same, and its run ends red.
- **`co version next --done` and `--again` are taken while the version before is still looked at,** where the daemon brings
  the versions: the next version is tried at once, not after the look. An answer that nothing asked for is refused with
  `nothing waits for --done or --again`.
- **`co version next --done` and `--again` keep the answer, and the daemon goes on** where it brings the versions: the trial
  no longer runs in the session of who answers, which may start no sandbox. The call names the log that says how far the
  daemon came. With `--row`, or where members bring the versions, the call goes on itself as before.
- **An ask is taken by what its reader writes.** Once each request and row it names has a verdict, a link, a join, a take
  or an end by its reader, it leaves the reader's queue, and its sender reads in `co next` which write took it. `co next`
  names what is left of one that is done in part. `co msg send --ask` goes with a new message too: only words answer
  that one. An ask that names nothing, a merge line and the owner's words wait for an answer as before, and
  `co msg send` tells the sender of an ask that names nothing.
- **An ask that names a change by its number,** `C-0001`, is taken by its reader's verdict on it too. Its number and the
  link of its pull request are one: a write under either name counts for both.
- **`co run add` sees an edit made in the second of the last commit** that left the file as long as it was. Before, the run took
  the committed file.
- **A taken row stays in the repositories that its take recorded:** an edit of its files cell no longer moves it. A push that
  joins a request, the bonds between rows, what an asking member hears early and the notice on files changed beside its own
  read it so.
- **A comment edited on GitHub waits for an answer again:** the member hears who edited it and when, once for each edit. It
  was told only when it was written.
- **What the builds of a merged or closed request left goes before the next build,** and one repository whose open requests are not known keeps only its own. Before, it went at the start of a pass alone, which can last for hours while new heads come, and one such repository kept that of all.
- **A request keeps its rows when its author's successor gives the first verdict on it.** That verdict makes the successor
  the author, and cleared the rows the request is for.
- **The end of a turn takes less time:** to offer a row, `co` reads only the file that holds the question before its code, and no longer compiles the expressions of `scopes.toml` each time.
- **After an update the answers about callers go on:** the index that the version before made serves until this one has read
  the same commits. An update deleted every index at its start, and for minutes there was none.
- **Fewer updates make the indexes anew:** the program `co-callers`, by which the daemon makes none, counts no more.
- `co next` shows a task's manager each line of the owner's words in its intake that no decision holds, by its line
  or by its words: the beginning of the words, after the rest of the report, and the two commands once below them.
  `co decision none <line> --because <question, confirms P-… or rule <where>>` says why a line holds none, and the
  line leaves the list.
- **The daemon asks GitHub about an open pull request once it moved.** Whether it merges and what was written on it were
  asked each five minutes. Where GitHub's events come, they now stand for an hour, as its checks do. One event from an
  account of `app.toml` shows that they come from each of its repositories: a quiet one is no longer asked about each
  five minutes until it has an event of its own. The same holds for what `co needs` reads
  of the requests that no task links. Beside a commit status, `co pr state` asks GitHub at its own moment.
- **The lints read build scripts.** A changed `build.rs` was named as a file that no compiler read; now the lints that look at one file, at copied blocks and at stored types read it too. Those that follow calls, such as the ones for a function without a caller or a program started in a loop, leave it out.
- **A commit without a project of contracts has no guards to try,** also where a Solidity file stands among the texts of its tests. Before, the lints of a request said that the compiler did not read its contracts.
- **A run with unpushed changes starts seconds sooner on the build server:** only what differs from the server's `main` goes over, where all files went before. All files still go where a difference would hold a file that is no text.
- **`co-callers <scip> <commit> <index>` is gone:** `co-callers compile` writes an index to a file, and
  `co callers keep <scip> <commit>` still reads a SCIP file.
- **`co claude` in a worktree of the company's checkout reads the main checkout's settings,** where it read the worktree's own, maybe older, copy. Like a session that co wakes, it reads no settings, `CLAUDE.md`, skills or agents of its folder; `--settings` or `--setting-sources` of your own choose otherwise.
- **`co next` shows whoever leads a task the rows that others took in the last hour,** in place of a message for each take.
  The member that a row named still hears who took it.
- **A row whose place among the others changed, or its points, sends its owner nothing.** What it builds, its files and its
  state are told as before.
- **`co pr state` says how many finished branches wait before yours for a place, and which a team lead put first and why.**
  Nobody gets a message each time a branch goes before theirs.
- **`co update` works in a company without a repository on GitHub:** it reads the settings of the main checkout's own `main`.
- **A cut loses no longer that the task store has a repository of its own:** the note that says so is laid again where it is missing.
- **The lints read the contracts of every open request,** beside the call paths and from the same run of solc, and need no
  clone of a member. New for Solidity: code that nobody uses, one value under two names, a body that stands twice under
  other names, flags that stand for one state, a loop in a loop over the same list, a loop over a list that anybody makes
  longer, and branches on one value that several functions repeat (`repeated-branches`). A mode that `lints.toml` sets for
  one of these lints holds for contracts from this version on. `[solc]` there has no reader any more and may go.
- **Each draft of a design answers each point of the owner that its row builds,** on a line of its own: `P-0001.1=as asked`
  or `P-0001.1=changed: <what>; why: <why>`. `co pr propose` refuses a draft that leaves one out. These lines do not count
  towards the draft's length.
- **A row that came from a design is not asked again at `co take`.** The take shows what the design answered to each point,
  with the owner's own words where he was asked.
- **Each point of the owner that a request builds is put to its author** at `co pr link`, with his words, all those of the decision where nobody named its part: every feature
  of a decision that holds which a row of the request names. The author answers it as asked with `shown`, with
  `"changed": {"proposed": "<what is built in place of his words>", "why": "<why>"}`, or with
  `"in": {"row": "<row>", "why": "<why>"}`, the row open and naming that feature; `cannot` is refused there. The request
  stays a draft until each is answered. One reviewer judges the answers, and its approve waits for them: the task's lead,
  or the architect where the lead wrote a row of the request or builds it; where that role has no seat, the reviewer
  that judges the answers about calls. The question on the design that a row came from is gone.
- **On macOS every program that `co` starts waits its turn,** a server, a session or a build as well as a command. One that
  started beside another could keep a pipe of it open, and whoever read that pipe waited for both to end.
- **`co cargo`, `co forge` and their stand-ins start the same light commands at once, and refuse the rest that the queue
  does not start:** a stand-in no longer starts `cargo install` or `cargo package`. The refusal names the way on. cargo's
  `add`, `remove`, `update`, `generate-lockfile`, `fetch`, `clean`, `info` and `search` and `forge fmt` are light now.
- **A light command starts a copy of the program that the daemon keeps,** with the toolchain of the folder and a
  `CARGO_HOME` of the sessions' own. A `+toolchain` word is refused: leave it out.
- **`~/.cargo/bin` and `~/.foundry/bin` leave the PATH of a session.** A folder of links reaches their programs, but not
  cargo, forge, rustup and foundryup.
- **A team lead or the manager puts a member to rest:** `co staff rest <name> --because "<why>"`, and `--end` ends it. At
  rest it gets no last look, no free row, no next piece, no call for a review, no reminder of a later look, and nothing that
  goes to its role; a message to it by name still reaches it. `co staff list` shows since when it rests, and why.
- **What precedes company messages stands whole once in a conversation,** and again after a compaction. Before later ones it is one line.
- **`co staff list` says what each member has to do:** a row to work on, a last look, or nothing. The offer of a row, a
  fresh start and the message on a free row read the same answer. A row under the owner's hold is no work to any of them,
  and a member put to rest hears of no free row.
- **A row is over once its state opens with `done` or `dropped`,** alone or with a note behind it, as `done (<link>)`
  has one. It is offered, counted, briefed and warned about nowhere any more, and `co finish` on it says that it is over
  and records no proof.
- **The files of a request say whether it is a design or work,** at its link and at every verdict. One of designs alone
  that somebody links by hand ends no row; one that gets code after its link does, and one that loses its code does not.
  Its `design:` tags decide only where the files were never read.
- **`co change merge` refuses by the same check as `co pr merge`,** and first tells of a stop of all work, then of the
  position. A change that is merged already hears so, a stop or not.
- **A git that fails is told as a failure** where two commits are compared: by the push check, the call paths, the
  contract lints and the runs on the build server. Some took it for "they share no commit".
- **`co pr join` asks what goes into one pull request, as the line for a place and the refusal of a new one do.** The parts
  of one feature go together, however many they are. Other changes do where there are three at most, of so many points
  together. One that changes a workflow or goes in by itself joins none. A team lead joins one more with `--because "<why>"`.
  A change in line keeps its rows and their points from the moment it comes.
- **A write that is handed over adds only Markdown files to a task's `threads/`:** a file of another kind there is refused.
- **The lints of Rust and the call paths come from one build of a request's head:** the daemon compiles each open
  request with a clippy that `co` carries, in a folder kept for that request, so a new commit compiles only what it
  changed. The lints read what the compiler knows, and no longer the text of the changed files. Until the build is
  there, both say that they wait for it, and `gh pr ready` leaves the request a draft; one that no open task links has no
  build, so it goes through.
- **Tests, entry points and the names of commands, options and fields come from the compiler too:** `co callers uses`
  says "not built yet" until the change has its build, names each changed file that the compiler never saw, and tells a
  route named by a constant by its path.
- **Every project of Rust is compiled by version 1.100.1,** whatever toolchain it names.
- **The author of a request hears once of each head that does not compile,** or whose tests alone do not, with the first
  error and the compiler's version. A draft is passed over, and so is what the commit that the branch began from does not
  compile either.
- **A build that failed for now,** by a full disk for one, is tried again after an hour; the lints of Rust wait for it and
  say why. They name each changed file that the compiler did not read.
- **A request from outside the company, one from a fork too, is compiled in a sandbox** while no build of ours is due: a
  build of ours stops it, and it goes on later. Each new commit begins from a copy of main's build, and a draft waits until
  it is ready. A build is tried again only after such a stop, or where this machine has no network either. `co pr diff` ends
  with what the lints of Rust find in it, or why it was not compiled, for its reviewer to post.
- **A change of the settings alone no longer restarts the daemon:** `co update` asks it, and it reads each file of `build/`
  again as it runs. A duty whose settings changed is made anew once its turn has ended; the others go on. A file that did
  not read at the start is taken once it does.
- **What the process is built on still needs a start,** and then all changes wait for it: `app.toml`, what the roles are
  called, the store's `writer`, `follow` of `version.toml`, `quiet` and `site` of `page.toml`, and a `docker.toml` that
  comes or goes.
- **The application in Slack starts in the sandbox that `co settings lay` lays:** it reads `build/roles.toml` there, and
  looks up its own account. `co settings lay` brings the new text into a checkout.
- **Contracts are read in the sandbox by the real solc:** it asks which folder it is in, which the sandbox refused, so no repository of contracts got an index.
- **The index of a repository with submodules is built with them.** `co` fetches the commit that each submodule names, in
  the sandbox and without a sign-in, from GitHub alone. Contracts and Rust take them from one store. A build that fails
  says which submodule it lacked. What was fetched
  goes with the folder of its build: that of a request once it closes, that of the main branch once the repository is
  followed no more.
- **`co shape ask --code` gives the architect the change itself,** each file's patch up to 200 kB in all, where it named
  the files and had each read whole. A try without an answer says why none came, such as the limit of its money, and the
  event `shape-asked` keeps that as `failed`. A version before this one passes over that field.
- **The daemon asks the question about a request's design by itself,** once for a request, before it calls the request's
  architect. The call says what an architect with an empty memory answered at which commit, or why no answer came. No
  failed or late question holds the call, and a waiting seat can be taken. `co shape ask --code` stays for the requests of
  people outside the staff, and for an architect who asks again at another commit.
- **The event `shape-asked` keeps the commit whose code was read** as `head`. A version before this one passes over it.
- **The end of a stop prompts only the members with work to go on with:** a row of their own that they can work on, an
  open pull request, a draft too, or an ask that they owe an answer to. Every other member reads it with the next message
  that prompts it. Where the rows do not read, it prompts everybody. `co staff lift` prints those that it prompted.
- **git runs in the cache of the personality with the switches it has in the store:** no hook of that folder starts, and
  git tidies nothing up there by itself.
- **The hooks around a command take less time.** A closed path's matcher and a trigger's expression are built only where the
  command can meet them.
- **A finished request no longer lies for want of one reader:** where one review is all it lacks and nobody took it for 20
  minutes after the last call, its task's lead is asked once to say who reads it, with whom `co` called and who takes such
  reviews. A take, a verdict or a new commit ends that ask.
- **Indexes that are due together are built by the last push:** the request that was pushed to last goes first, and so does the main branch of its repository. Before, the order went by the name of the repository. Whoever waits already keeps their place.
- **`co pr state` reads a merged request again.** GitHub's time of the merge was refused, and one merged request spoiled
  the answer for all that were asked with it.
- **`co callers` knows how a TypeScript project starts without a setting in it:** the effects of React and the listeners that
  an element of JSX names, a page that `createRoot` draws, a script that HTML or `import()` loads, a Cloudflare worker with
  its routes, and the `fetch` and `alarm` of its durable objects, as `wrangler.jsonc` names them. A listener for `abort` is
  no entry point any more: something else began that work.
- **`co unreleased` and `co settings` name three more switches that are off:** `[by_itself]` of `disk.toml`, `only_way` of
  `memory.toml` and `only_read_by` of `second-look.toml`. `co settings check` asks an entry in `unreleased.toml` for each.
- **The daemon asks git once where two commits part,** whichever of its copies tells it, and once for several who ask
  at the same moment.
- **`stored-form` asks about a change that breaks a reader alone:** a kind or a field that is gone or has another name, a
  field that has to be there now, a new one where the version before refuses what it does not know, or another way to tell
  the kinds apart. The name that is written and the one that is read are each compared exactly: an `alias` for an old name
  does not help the version before, so that is asked about too. A new kind and a new field that may be missing pass, and
  so does a field that `rename` stores under its old name.
- **`ask-in-loop` asks about a loop that waits for each answer alone.** It passes over a loop that an answer ends, one whose
  next ask is given the last answer, and a function that asks behind a condition, since it may hold the answer. A socket
  on the same machine counts no more, and neither does a call that gives a future nobody waits for in the loop.
- **`branches-on-one-value` asks nothing in tests.**
- **A start of the daemon compares no two commits again that the last one compared:** it reads the answers in the copy of the repository. The checks of a head that all ended are read again after an hour in place of five minutes, where GitHub's events of checks come.
- **What keeps an approved request from merging is named alike everywhere:** `co next`, `co pr state` and the note on
  approved requests know one stacked on another, one whose base is not the default branch, one behind its base and one
  whose review asks for changes. The lead was told of a merge that `co pr merge` refuses.
- **An approve that a merge of `main` carries over counts in every list:** `co needs` still names a request that waits on
  the owner's merge after its branch merged `main`, and the task board no longer lists its reviewers as missing. Until
  GitHub has told of the new commit, an approve counts at its own commit alone.
- **What a commit may take has a limit everywhere it is read:** 16 MB of paths, 16 MB of names of its libraries, 2 GB of
  files on the disk and 64 MB of changed lines. A commit past one of the first three gets no index, and the daemon's log
  says which limit it was.
- **A run leaves this Mac more often.** A name that picks a test for macOS alone and others too no longer keeps `cargo test` here: the other machine runs the others, and the log names what it left out. A `cargo` run no longer stays for a changed `package-lock.json` or `pnpm-lock.yaml`. It stays where a `Cargo.lock` names a package from outside that `main` lacks, and says which.
- **The daemon asks git once where two commits part.** The compare of a pull request, its list of files, its fork and the
  index of its callers each asked anew: up to six programs for one push.
- **A piece that waits for another keeps nobody from the next one,** also while it has an open request of its own: its member
  may take the piece it waits for. `co` names what each waiting piece waits for.
- **Whoever links the request of an outside person and reviews it gets the questions of their role from `co verdict`:** it
  took them for the author and asked nothing.

## 0.10.0

**What you have to do**

- **`co task new` takes `--goal "<what the task is for>"`, and writes `- **Goal**: $goal` into its intake:** put `$goal` in
  `build/templates/task/intake.md` before the update: an intake template without it opens no task. An empty `--goal` is
  refused and printed again with a place for it. A goal said over several lines, a list included, is one goal.
  A title alone is too short to hold against open work, so the goal is: before a number is given, it is held against the
  Goal lines of the open tasks and the open rows, and a near one is named. Then say what differs with `--differs "<…>"`,
  stored with the task, or give the chat's message to the open task with `--into <task> --slack <S-…>`, which opens none;
  a task that another message of the chat gave takes no second one. A goal or what differs that holds a credential is
  refused, as a title is.
- **A page asks `page.notes`, `page.gripes`, `page.wishes`, `page.roles`, `page.switches` and `msg.traffic` no more:** the
  first five are topics of `page.stream`, and its topics `mail` and `messages` tell what `msg.traffic` did. Lay a page that
  keeps no sample of the six before you take this version: `co settings check` calls one that does wrong.
- **A page asks `page.tasks`, `page.table`, `page.members`, `page.mail`, `page.waits` and `page.steps` no more:** the first
  five are topics of `page.stream`, and nothing takes the place of `page.steps`. Lay a page that keeps no sample of the six
  before you take this version: `co settings check` calls one that does wrong.
- **Before `gh pr ready`, say how each row of your request is seen to work once it is live:** `co pr link <task> <link>
  --row <row> --look "<command, or where to look>" --shows "<what it has to show>"`. A request stays a draft until each open
  row that changes a program has these words, and its reviewers read them with the change. Whoever took the row says them.
- **A run on GitHub's macOS machines says how many tests ran and which failed,** as any other run does.
- **`starts` of `[leaves.hosted."<owner>/<repository>"]` in `lanes.toml` is required, and `files` is refused.** Take `files` out before the update, and name in `starts` a word that each of those files holds.
- **Take `on` and `members` out of `build/shell.toml` before the update:** `co` refuses a file that still holds them, and
  then checks no command for closed paths. `co docker` alone labels a member's container now, by `[container]`:
  `co hook write` no longer reads a command for a `docker run` without a label, nor changes a command.
- **A page asks `page.runs` and `page.merges` no more:** `page.stream` gives both, as its topics `runs` and `merges`. Lay a
  page that keeps no sample of the two before you take this version: `co settings check` calls one that does wrong.
- **A company that builds on its machine writes `[room]` into `build/checks.toml` right after the update, with its own
  numbers:** the version before refuses that table as unknown, so it goes in after the update and out again before a way
  back. Without it the free disk that co asks for falls to small defaults: `co update` keeps the binary that serves down
  to 2 GB free, where it stopped under 43, and the daemon first tells the leads under 10 GB, where it told them under 54.
  The old guard is `update_gb = 43` and `marks_gb = [54, 48, 40, 20]`. Both are GB of 10^9 bytes; `co settings check`
  refuses marks that do not fall. An update and a way back go on by the defaults, and say so, where the file does not
  read.

**What you may add**

- **`co-callers compile --fenced <folder> <commit> <index>` compiles in a sandbox of macOS:** the packages come by https alone,
  and the build has no network. It reads the compiler, the code and the packages, writes into its own folder, and ends past
  30 minutes, 8 GB of memory, 256 processes or 12 GB of disk. `.cargo` is left out but for the variables of its `[env]`, and
  of `rust-toolchain.toml` all but the version it names. `--others` is for code that other people write: names are cut, and
  none of the compiler's words is told.
- **`co take` shows the design that a row came from,** by the link of its file at the commit of its merge.
- **A question to reviewers can go by the scope `designed`** in `questions.toml`: it is asked of a request whose row came from
  a merged design, with the link of that design. `scopes.toml` does not hold this name.
- **The settings may leave out `[app]`, `[launchd]` and `[board]`:** a company without them has valid settings. Without
  `[app]` no comment or commit is the App's, the board searches the owner's requests alone, and every unsigned note of
  the owner's is the owner's own. Without `[board]` its lists are empty and the blocking label is `blocking`. Without
  `[launchd]` the jobs' names begin with `co`, and nothing runs under them until a job is installed. An older `co` refuses
  settings without these tables.
- **A company may stand without a repository on GitHub:** leave `repository` out of `[company]` in company.toml. Its main
  branch and its task store are then those of the main checkout, and nothing is fetched or pushed, whatever remotes git
  knows there. With `repository`, a checkout whose `origin` is missing or names another is refused as before.
  `co update` does not work there yet: it asks for `origin/main`.
- **`co staff persona <name> --body-file -` gives a member another persona.** Only a manager may. It prints the persona the
  member had and the one it has now, and the member's card shows the new one from its next start on. An empty text and one
  that holds a credential are refused.
- **`co plan split T-0001/Menu` puts the rows of a merged design into the plan.** It reads `rows.md` beside the design: a
  table as the plan has it, `## The split` and `## The steps`. The rows take the place of the one that was designed, and what
  waited for it waits for them. The team lead hears of the command at the merge. With `--request <link>` a later request
  that changed the file adds its new rows alone.
- **The files that those rows name call their reviewers to the design,** as if it changed them.
- **`projects.toml` can name the texts from before a project's record:** the project is then a table with `repositories`,
  `record_begins = "2026-11-21"` and `earlier`, a list of files below the checkout or after `~/`. `co recall` names them to
  a member of such a project when none of the owner's words answers, and `co ask` when a question goes on the owner's list;
  a file that is gone is named as gone. An older `co` does not read a project written so.
- **A repository's row of `lanes.toml` may name runs that go beside others:** `beside = [{ with = "cargo clippy", run = "cargo
  test --workspace --test lints layers::" }]` adds that test with each lint, on the same files. Without it nothing changes.
- **A request calls a role by what its change holds, not by its files alone.** `[[review.scope]]` in `routing.toml` names a
  `scope` of `scopes.toml`, a `repo` (`*` for each) and an `importance`. The daemon reads a request once it is linked and at
  each push, drafts too, and gives it each importance whose scope its change is in: the reviewers of that importance are
  called. `co pr state` says which lines called for it, and the author hears of it. A push renews the places, and the tag
  goes where none is left.
  `co pr tag <link> <importance> --off --reason "<why>"` takes such a tag back: a team lead does, or a member of a role it
  called, but not the author. It covers the places the tag named; a later push that is in the scope in another file, or
  by other lines, brings it again. A tag that a team lead set goes by a team lead alone, as before. Where nobody but the
  author could give the review, no tag is set and a team lead hears of it.
  `co settings check` refuses a rule whose scope or importance is not there. The version before refuses the key `scope`
  under `[review]`: write it after the update, and take it out before a way back.
- **`co research new <name>` makes the folder of a research on which text makes an agent do better,** and
  `co research show <name>` prints the table of its rounds, then what the next one asks at once and costs, or all that the
  plan still lacks: the question, what counts as a hit, today's questions to compare with, a design that is right as it is,
  a text. `build/research.toml` says where researches stand and what one may cost.
- **A reviewer hears of the other side of each bond, too.** The ask that calls them names each row of another repository
  that shares something with the change, with its request and commit. `co pr diff` and `co verdict` put the question of
  `[bonds]` in `questions.toml` to every reviewer, once for each side. The findings file answers it: `"bonds": [{"bond": 1,
  "compared": "<what>"}]`. A verdict without an answer is refused, as for the other questions of a role. Once the other
  side moved, the reviewer is asked again. A change without a bond is asked nothing.
- **`co research agree <name> --dollars <n>`, the manager's alone, says yes to the next round up to that sum,** and stands
  in the staff log. The round and the judges of earlier answers before it never cost more: without a yes they may cost what
  the limits of a round and of the whole research leave, and a round that may need more waits for it. `co research show`
  prints both what the round costs by the mean of the steps before and the most it may need.
- **`co research run <name>` starts every agent of the next round at once, then a judge for each answer, and prints the
  table** within ten minutes. An agent gets its role's card as main holds it, a copy of one case's code without its history,
  and one arm's questions; the arm `today` is asked what `co` asks that role about the code. It reads its copy and nothing
  else. The answers lie by number in the research's `round-<n>`, and `drawn.json` beside them tells whose each was.
  `--arms` and `--cases` ask for a part. Answers that an earlier round left without a score get their judges first.
- **`co pr design T-0001/Menu --role security-auditor` opens the design of a row:** a draft request with the row's goal alone
  in it, at its row. `co` calls one free member of each role named on it, an architect and a developer always among them,
  and asks each for a design of its own. The manager alone takes a role off, with `co pr tag <link> design:<role> --off
  --reason "<why>"`.
- **Designs lie in one private repository,** the one whose path rule in `routing.toml` names `designs/**`. A request that
  changes them alone links to any task, and takes no place among the open requests of its repository.
- **A scope of `scopes.toml` may hold for the source of a published Rust library alone:** `library = true` reads the
  nearest `Cargo.toml` with a `[package]` above each changed file, at the head. The file counts where that package has a
  library, does not say `publish = false` or `publish = []` (`publish.workspace = true` reads the workspace's), and holds
  the file in its `src` but for `src/main.rs` and `src/bin/`. The sample's `public-item` scope now reads so: a `pub` item
  in a program asks nothing. An older `co` does not read settings with `library`.
- **A run of every test goes to GitHub's Linux machines,** where `lanes.toml` has `[leaves.whole."<owner>/<repository>"]` with the
  start of its branches and the name of the job that lists the tests. `co run add -- cargo test --workspace` pushes the files to a
  public branch of the run's own, the jobs share the tests, and the run has one end. It takes no place at the other machine. Files
  that GitHub does not show yet go there with `--public` alone; what may not go is run by the other machine, and the queue says why.
- **GitHub's answer is read from several jobs:** `<name>, 1 of 3` to `3 of 3` answer for the job `<name>` that `ci` names.
- **A run for GitHub's Mac takes no place at the other machine either:** it only waited there for GitHub.
- **Three lints read TypeScript and JavaScript,** without Node and without the project's packages, and ask about what a
  change adds: `branches-on-one-value`, three or more; `value-written-twice`, in another file or under another name; and
  `unused-code`, a file, a function or an `export` that nobody uses. Each starts as `told` in `lints.toml`. For `unused-code`
  write there which files each repository starts in, its tests and tools among them, or it is not looked for:

  ```toml
  [lint.unused-code.entries]
  "owner/repo" = ["src/main.ts", "tests/**", "*.config.ts"]
  ```
- **Each member that a design calls hands in a draft of their own,** 25 lines at most: `co pr propose <link> --body-file -`,
  or `--none "<why>"`. `co` answers how many are in, and shows a draft to nobody. Nobody changes theirs.
- **All drafts go out in one message** once the last is in, 30 minutes after the call at the latest, with the role named that
  handed in none. With fewer than two drafts, or none by an architect, the team lead is asked once how it goes on. A stop of
  the work or a hold of the request takes none of the 30 minutes: they begin at its end.
- **A draft that holds a credential is refused,** as a message is.
- **The call of a designer says what the design is of:** its goal, what the owner decided for it, and what to ask of a design.
- **Only the daemon writes the task store:** a command hands its write over and writes nothing by itself any more. While the
  daemon starts anew, the command waits for it up to a minute; where none answers, or one of another version does, it ends
  with "the write was not taken" and the store is as before. The first write of a new store still comes before its daemon.
  To mend the store by hand, a team lead, the manager or a person at a terminal sets `CO_STORE_REPAIR=<why>` for that one
  command. A manager whom only an open task names counts as one there.
- **`page.stream` tells seven more topics:** `switches`, `notes`, `gripes`, `wishes`, `roles`, `messages` and `day`. Each
  comes as a head of its own name, which keeps the order and the counts, and its items one an entry: `note`, `gripe`,
  `wish`, `role`, `message` and `happened`. `messages` holds the messages between members of the last 30 minutes, and
  `day` the tasks' events of the last 60 seconds, each with `n`, its place among the events of the same task and moment;
  an entry leaves as it leaves its window. A page that asks for none of them hears what it heard before.
- **The task store may have a git repository of its own:** `co task repository own`, from a team lead or the manager, moves
  its commits out of the main checkout's into `.tasks/.git`, with all of its history. A branch that somebody deletes in a
  worktree then rewrites no file that holds the store's branch, and `git gc` in the checkout touches none of its commits.
  `co task repository shared` takes it back with what was written since. A move that was cut is finished by the next one, and none begins while the
  pushes of the store fail. Do
  it in a quiet minute and start the daemon anew after it. **From then on `.tasks` is the only place of what is not
  published yet:** who deletes the folder loses it.
  With a `[lock]`, name `.tasks/.git` and `.git/co-tasks`, where the move prepares it, in `kept` before the move, once your
  members' writes go through the daemon: without both the move is refused.
- **Finished changes go into one request only while their rows have 8 points together.** A change whose rows have more goes
  in by itself. So does one without points that changes more than 1,500 lines, and one of a workflow. The request that `co`
  names as the nearest to join stays within the same number. `most_points` of `[[main]]` in `runs.toml` sets another.

**Changed**

- **Where a whole role is at work, an open review goes to one of its members at random.** The next one is drawn where
  nobody took it within three minutes. Before, whoever judged the request or had the shortest conversation was asked
  first each time. While a member is free the order stays as it was.
- **A change can be named by a number of the task store,** `C-0001`, beside the link of its pull request. This version reads
  such a name wherever the store holds a change, and writes none. Once a store holds a number, a version before this one
  can no longer read the log of that task: there is no way back past this version then.
- **A place of the lock can name something at any depth,** such as `~/work/**/.env`. macOS checks it at each open, so a new
  file is closed at once, and it stays closed in a folder that is moved. With a `*` in the name, as in `~/work/**/*.pem`, it
  holds below that start alone, and a locked command can neither move nor remove any folder there: give it a narrow start.
  A locked command may make such a file where none is, and neither reads, overwrites, renames nor removes one.
- **The role texts may be your company repository's own, without a pin:** leave `repo` and `commit` out of `[personality]` in
  `roles.toml`. The texts are then read from its own commits and nothing is fetched. One request may change a text and the
  prompts made from it. With both keys all is as before. `paths` may not take in `.claude/agents` then.
- **solc starts only where `lints.toml` names the sum of its file:** `[solc]` holds, for each version, the sha256 of every
  file that may be it, one for each kind of machine: `"0.8.33" = ["<64 hex digits>"]`. Without a match the lints for
  contracts read nothing, and `co pr link` says which sum the file has. The key is for this version of `co` and later ones.
- **Under the lock nothing above a place is copied whole, and nothing is mounted over a folder:** a copy of a folder
  keeps its places closed, as a rename does. Copies of other folders and files go as before.
- **`co shape` lets an architect with an empty memory look at a design,** on its shape in words before the code
  (`co shape ask <task> <row> --body-file -`) and on the code of a request (`--code <link>`, from a clone at its head). It
  knows its card, what the row gives in plain words, and what is decided for the row or its repository, and it gets one
  question. Its answer is a proposal and holds up nothing: `co shape taken` or `co shape not … "<why>"` says what becomes
  of it, and the next question about the row tells what was not taken.
- **`co pr diff` tells an architect to ask it first,** once on each request that an architect reviews. The answers about
  the shapes of its rows in words stand there too, and those about their code on another request. Of an answer that holds a credential no word is kept.
- **`shape.toml`** holds the question and the form of the answer for each of the two moments, the effort, the
  time and the most an answer may cost. Without it nothing is asked.
- **Where as many requests as may be are open, `gh pr create` and `gh pr ready` say how to help one of them to its merge.**
  Each open one stands there with its author, what it needs right now and the command: a review that you can give, a mend,
  the base branch merged in. One that does not merge within minutes takes your change in, after a word with its author. A finished change waits in line for a place only where its text says why neither fits, `Waits: <why>`.
- **A `gh api graphql` call that only reads is not held back** when its variables name what may not be public: it shows its words to nobody. One that says `mutation` anywhere is searched as before.
- **`co pr link` asks about each new check of a contract that no test misses:** a `revert` below an `if`, a `require`, or a
  modifier that only checks, such as `onlyOwner`. The lint is `untested-guard` in `lints.toml` and starts as `told`.
- **One run on the other machine finds them.** It builds the contracts once, with a switch at each new guard, and runs
  `forge test` with each switched off in turn. The first `co pr link` adds the run, and the next one after its end asks. It
  needs the repository in `repositories` of `[leaves]`, and what the lints for contracts need. After 25 minutes it tries no
  further guard, and `co pr link` says how many are left.
- **It does not know:** a guard that only a test on a fork holds is told as missed, since a fork brings its own block. A
  function that gives back a storage or calldata pointer gets no switch.
- **`co pr helped <link> "<what>" --took 10m` tells what you did for somebody else's request beside a review,** such as a
  mend with its author's yes or a merge of the main branch. It stands in the request's thread, at `co pr state` and at the
  row, and the time of your own row rests for as long, half an hour at most. The same words for the same request are recorded once. A review and a
  joined row are known already.
- **`co costs` says for each of the last seven days how much the members helped each other:** how many requests somebody else
  than their author helped with or put a change into, and how long the finished branches waited that got a place or went into
  another request. The waits are counted from this version on.
- **`co pr join` and a refused `gh pr create` keep finished work out of a request that merges within minutes:** one with all its reviews, or with more than half of its tests done. Of the others the one with the fewest reviews and the least of its tests done is named. `--anew` joins all the same.
- **A row whose change goes into the request of another task has that on record in its own task.** `co pr join` writes it, for a
  request that is open and for one that merged. The row ends with that merge, its stage names the request, and its task stays
  open until then. The request keeps its one task, one thread and one set of reviews.
- **`co pr join` refuses a row that the owner's stop holds,** and one held row of any task keeps the whole request from
  merging.
- **`co pr link` asks nothing about Rust code that is only laid out anew.** A patch that GitHub leaves out of a long list comes from the daemon's copy of the repository.
- **A row of 13 points or more is designed and split before anybody builds it,** where `routing.toml` names a repository for
  designs. `co` offers it to nobody and refuses its take, and says how far its design is, as `co order` does.
- **`co plan row` asks who writes that design:** `--role <role>`, once for each beside an architect and a developer, and opens
  it in the same call.
- **The question on a split asks whether its parts share a type, a stored form or a file.**
- **A last look goes to one member by name.** Whoever comes to rest and did not build the row gets the oldest look that can be
  seen, before a new row is named to them, and it is theirs from the message on: release operators and assistants first, then
  developers. While they have it, no other row is offered to them. A look that nobody settled in an hour goes to the next at
  rest, and the first one hears so.
- **`co look waits` says when it can be seen, and frees whoever has the look:** `co look waits <task> <row> "<for what>" --at
  <time>`, or `--event "<what has to happen>"` where nobody knows the hour. The look is given again at that time, a week
  ahead at most, or after a day for an event; until then `co order <task>` and the page show what it waits for.
- **The author hears of a review that asks for changes after the team lead's approve,** once every seat has answered. The approve kept that message back too; it now holds back the changes given before it alone.
- **The member that links a request from outside the company reviews it like any other:** its older verdict is named, it
  is called again after a push, and the call names the person who opened the request.
- **A look that a press on the page starts offers again what may go from the disk.** The daemon starts `lsof` by its place, so it
  finds who uses what. Where nobody can tell, `disk.look` says why in `users_unknown`, and everything stays.
- **The last look at a change of the page opens once the page that serves holds its merge,** as a change of `co` waits for
  its version, and closes again while an update has put the page before back. The link beside the program says which commit
  serves, and `build/web.toml` names its repository. A change of any other repository can be looked at once it is merged.
- **The daemon compares two commits once, also after a reformat of a whole repository.** It keeps up to 256 MiB of patches in place of 32: such pairs did not fit, so each look read every one of them anew.
- **The lists of the lock name the managers of open tasks beside the staff.** A member of the staff keeps its place by the
  staff's role.
- **`co look` ends a merged row by what somebody else saw of it:** `take` for a member who never took the row, then `works`, which closes the row once none of its requests is open, `fails`, which frees it before all others with the finding for whoever takes it, or `waits`, for what has not happened yet. While a look is open, `co finish` leaves the row to it.
- **A change that shares something with another repository's row merges only once its author and a reviewer compared the
  other side as it stands now.** Where that was pushed to after their answers, `co pr merge` and the merge by
  itself stop. They name the newest commit and the link to what is new since the one compared. `co pr link` takes the
  author's new answer, and the verdict given again the reviewer's; the one that compared it last hears of it at once. A
  request without such a row waits for nothing.
- **A review of a merged pull request that turns a link into a file is recorded.** GitHub lists such a file twice and
  counts it once. A list of files that does not hold is refused with its reason, not as GitHub's silence.
- **A merged row leaves its builder:** the daemon opens its last look, offers all free looks in one message to each member at rest once what serves holds the merge, and reminds whoever took one each hour. Its builder is asked once, about all its rows together, whether more is to come, only where a step that builds something is open and nobody set a later look at the row; `co look later` keeps the row, and ten minutes without an answer are a no. A row that waits for it can begin.
- **The lint `no-caller` asks about each function and constant that a change adds without a caller outside tests, or whose
  last caller it takes out,** also in a file that the change does not touch. It goes by the index of who calls whom that
  the daemon keeps, and starts as `told`. A name that a new line may mean counts as called until the index of the
  request's head tells.
- **A set of questions with `each_review = true` and `scopes` is asked only of a change that it fits:** with `review = "half"`
  it no longer fills the half up elsewhere, and where it fits it is asked beside the half.
- **The setup in the README says what it needs:** the company's repository on GitHub and its https address as `origin` before the first push, `co settings lay --hooks`, and `.claude/settings.json` among the files with names to replace.
- **A daemon over the sample starts without a warning:** what it has to say waits until somebody is hired, and a company without `shell.toml` is told of none.
- **`scopes.toml` shows a scope for TypeScript and for Python** beside the one for Rust.
- **Whoever opens a row of a plan is shown the open rows that ask for much the same,** up to three, of every task and of
  the same write, with the files that both own. The answer in `--split-file` then says under `near` which of them is
  extended, or what differs. It is asked where `asks_split` of `routing.toml` is on. A sentence that three open rows share
  counts for nothing, and the rows of a task whose texts stay with its members are shown to nobody.
- **The queue's refusal of a program names `programs` of `build/lanes.toml`,** where a program of the company's own is
  added.
- **A run whose program is not on the daemon's `PATH` ends "not run" with the program's name and that `PATH`,** in place of
  the system's "No such file or directory".
- **A command that waits for the daemon to start says so on standard error after three seconds,** with the folder of its
  socket and how long it waits, in place of a minute without a word.
- **The README says how launchd starts the daemon at each login,** with a job file, which version its text is for, and
  that co takes the account's home, not `$HOME`.
- **A place among the ready requests stays its author's for as long as the draft moves:** 15 minutes from the last push, join or
  run at its last commit on. Five minutes before the end the author hears once that it runs out.
- **A branch whose place ran out stands first in line again** once its author asks with `gh pr ready`. Until then the place goes
  to the next.
- **The order of a task that stays with its members keeps its words too.** For everybody else `co order`, with a task or with
  `--all`, prints the number and the stage of each of its rows, and no title, name, owner or link. Its members read all.
- **`co costs` counts the threads that read a program's output or wait for its end** for the part that started the program.
  Their time stood under no name.
- **Tests of other people's public project go to the build server by themselves.** Once `machine` in `[leaves]` of
  `lanes.toml` is set, `co run add` asks it for each repository that the file names nowhere, and `--server` no longer refuses
  one. What the machine does not take runs here, and so does a run with `--mac` and a reason in your words. A project whose
  default branch is not `main` goes too.
- **A member's `gh` reads public repositories of accounts the App is not installed on.** Where the owner's login is closed,
  `gh api repos/<owner>/<repo>/contents/…`, `gh pr diff`, `gh run list` and `gh search` there ended with gh's own
  `gh auth login`. They run with the App's reading token of an account it is installed on.
- **A push to an address is searched for what is new there.** `co names push` read the whole history where a push names its remote by the address and not by its name, and refused for words that the remote has held for long: so no run reached GitHub's macOS machines. It now knows the remote by its address too.
- **The daemon asks git once since when a question waits,** and keeps the answer, in place of one search through the
  file's whole history at every look.
- **Whether more is to come in a merged row is asked as a notice:** no answer is a no, so it no longer holds up the end of its builder's turn.
- **A write of the task store that waited for another one goes on at once when its turn comes.** It asks git for the files
  that the write before it changed, and brings the store to its last commit only where one of them was edited, where a
  write was cut or where the branch moved without co. Every write that had waited did so before, under the store's lock.
- **A member's read with more pages than one read gives no longer stands as a warning in the daemon's log.** The member is
  told to ask for a part of it, as before. Where GitHub gave its pages too slowly, that is said, and it stays a warning.
- **A command under the reading lock starts with the variables of `[lock] vars` too,** as one under the whole lock does,
  so `aws`, `kubectl` and `docker` read the files the lock leaves them in place of their own, which may stand closed.
- **`[lock.readers]` in `shell.toml` gives the members that `who` leaves out a lock of their own that closes reading
  alone:** their commands read no file in a place but those `open` names, and start none of its `outside`. No file in a
  place, nor a folder above one, is renamed, removed, linked or copied whole, so none is read where it was moved to; a program that
  replaces a file in a place by a rename needs that folder in `open`. An `open` folder keeps the narrower places in it
  closed, to renames and links too, and an `open` path in a place with a `*` is refused. Folders stay listed and all else is written, so
  `co lock off` works from inside: it holds against a mistake, not against a member who switches it off. The table's
  `vars` stay the whole lock's: a reader keeps its own. Its `free_programs`, as the lock's own, take no `**`. Without
  the table those members run outside any lock, as before.
- **A command that refuses while a write of the task store is at work decides anew once that write has ended.** It could read
  a task's log before the write and its plan after it, so `co take` said that rows read otherwise than `co plan` last wrote
  them.
- **A change that waits for a place reads one number of those before it,** and whose place is kept until when. It read two that
  did not agree.
- **A request that its author makes a draft again gives its place to the next in line.** It stands last there, and its author asks
  with `gh pr ready` for another.
- **A run keeps the place of its draft for an hour after it was added at most,** so one that stands as going on though it is over
  holds nobody up. Whatever moves the draft, a place ends two hours after its author heard of it.
- **`co costs` compares a command by the runs that did their work.** A refused run ends at once, so a version with many of them made the next one look slower. The table counts them in a column of their own, `refused`.
- **The daemon's log warns no longer of a read on the owner's login that a member may not make.** It keeps such a read as a
  word beside those that went. A read that failed, as `gh` did not start or GitHub did not answer, stays a warning.
- **The publisher says which address `origin` should have where it has none,** in place of git's exit code.
- **The stream sends the messages of a renamed member again,** under the new name, at once.
- **A request from outside the company is reviewed without questions to its author.** No approve and no merge of it waits
  for an answer, and `co pr state` names none. The questions on its calls to other services stand before the reviewer
  that judges the answers of a member, in `co pr diff` and in `co verdict` without a decision, as points to look at.
- **A new commit of a pull request from outside the company calls its reviewers,** whenever the request was linked. The call names whose verdict is of an older commit. Such a request is told as its author's to merge, also in a repository whose merges are the owner's.
- **A call to review a request that `co` opened itself** no longer says that it is from outside the company.
- **`co settings check` names each path of `routing.toml` whose file is gone from its repository's main.** Such a file was
  renamed, split or removed, and nobody is asked to review it any more. It is told as "Nothing wrong" and refuses nothing.
  A path with a `*` is not looked at. A repository that the daemon has not copied is named as not looked at.
- **A member's own rows rest while they review a request of somebody else:** `co verdict` records since when they had the review, and that time counts as work on none of their rows. A row that waits meanwhile, as for its own reviews, still counts that wait.
- **The verdicts on a push count on the pull request opened from its branch,** at that commit, where the base branch changed none of its files since. `co pr link` says so, and each such verdict names the push it was given on. The author still gives the self-review, and a later commit is read anew.
- **A row is done at the last merge of its requests,** and its points count from then on: its builder is free, and a row that
  waits for it goes on. Where a step that builds something is still open, its builder is asked first whether more comes.
  Rows that stand merged from before are done at the first pass. The last look goes on beside the done row: one that fails
  opens the row again, before all others, and `co look later` opens it for its builder.
- **`co look` with nothing after it lists each open look,** the oldest first: who has it, what it waits for, the day before
  which nobody looks, and how to see it.
- **A row of a plan says with which row of another repository it does one thing, and what both hold to.** The new column
  `shares` holds it: `T-0002/Marks: the marks of the page`, a row of the same plan without its task, and a semicolon between
  two. One of the two rows names the other; `co order <task>` shows it at both, and so does a write of either. Refused are a
  row that no plan has, one without what is shared, and two rows that work in one repository alone. The plan's lead adds the
  column to the table with `co plan <task> plan.md`; from then on `co plan row <row> --set "shares=…"` writes a cell.
- **The time of a row shows what it went to:** work, reviews and queues. It ends at the last merge, and the wait after that
  stands beside it.
- **The time of a row says what its work went to:** writing, its member's own test runs, the wait of the finished change for a place among the open requests, and the mends after a review. `co order` and the question at the end of the time name the largest: `1 h 10 min of work, 40 min of it in its own test runs`. Whoever tests while a finished change waits for a place is counted as writing, and a test within a mend as the mend. `stages.read` and the page's table answer the four beside the old number, as `parts.of_work` and `works`.
- **The wait of a run for its turn counts as a wait in queues also in `co order`,** as the question at the end of the time has it, and no longer as work.
- **A run on GitHub's macOS machines ends when its tests end there, also where a new version of `co` came live meanwhile.** The
  daemon alone asks GitHub and writes the end for the run that waits. Before, the waiting program asked by itself, got no token
  from a daemon of another version, and stood as running until somebody took it out.
- **`co shape ask … --body-file <shape> --to <architect>`** asks the question about a shape in words and then sends the shape
  with the answer below it, as one message that asks for a yes. Where no answer came in time it says so.
- **`co take` names that command** for a row of as many `points` as `shape.toml` says, and for each row whose route an
  architect agrees. After a plain ask to an architect, whoever has a row without a request reads of it in one line. No
  message is held back.
- **A stand-in's build or test that GitHub's jobs answered ends with their answer:** 0 where they passed, 1 where a test
  failed, with no word of a run in the queue, since none was queued.
- **`ports` in `[lock]` names the ports of this Mac that no locked command calls,** under either lock, beside 22, which
  stays closed without a line. A port twice, or 0, is refused. A closed place's sockets are closed with it; an `open`
  path's stay open to its readers.
- **`co take` names each request under review that changes functions of a file your row names,** with its author and up to
  three functions a file, so that nobody builds what is there already. Your own requests are not among them. It refuses
  nothing. A folder in the row names no file, and a draft is not looked at.
- **`co task new` without `--goal` opens the task again:** its title stands for the goal, and stderr says how to write
  one on its Goal line with `co plan <task> intake.md`. A program from before the goal opens its tasks so.
- **A test named by itself in a module that macOS alone compiles runs on the Mac at once.** The build server took it before, found no test, and the run began anew on the Mac.
- **A test that starts a macOS sandbox is found by the words of its file.** `starts` of `[leaves.hosted."<owner>/<repository>"]` in `lanes.toml` lists them, such as `sandbox-exec`: a new test file that holds one goes to GitHub's macOS machines without a change of the settings. `files` names those that hold none of the words. Only tests for macOS alone count, as before.
- **A test that starts a macOS sandbox runs from any session.** macOS starts none inside another. `[leaves.hosted."<owner>/<repository>"]` in `lanes.toml` names the files of such tests (`files`), how the branch of a run begins (`branch`), and the jobs whose log lists the tests (`jobs`). `co run add` with words that pick such a test pushes the files to a branch of the run's own, and the message at the end is that of any run. The branch is named by its commit and goes as the run ends. Files that GitHub does not show yet go only with `--public`, the word of whoever adds the run. A hidden branch, and a `.github/` that is not that of main, never go: the refusal says what to do.
- **The pushed commit holds `macos-tests.txt`,** a line for each suite and each name that the words pick, for the workflow of `macos/**` branches to read.
- **A trial of a version that left a step out does not pass:** `co update try` from a session under the lock can start no
  sandbox, so the new version reads none of the records that the one before left. It now ends with `not tried: the records`
  and says where to run it. Where no version serves yet, and on a system without sandboxes, nothing changes.
- **The next version is tried while the one before is still watched.** Where the daemon brings the versions, its trial runs and its request opens during that look, so the reviews need not wait. It merges by itself only once the look has passed; after one that failed, its merge line says so.
- **A version's cost is judged after eight minutes,** in place of a full hour, and against each of the three versions before
  it. A word is raised from 36 s of processor time, 200 MB read, 200 programs started or 100 ms of a command's middle time
  more in those minutes. `co costs` prints the last full eight minutes.
- **The questions about a change of very many files come in seconds:** who calls what it changes takes 8 s in place of 82
  for one of 1,749 files. Each function's lines are read once, and each search goes by plain lists.
- **A session that `co` starts gets the settings file it is given:** `.claude/settings.json` of the main checkout, beside
  the user's own settings. It reads no settings, `CLAUDE.md`, skills or agents of the folder it starts in, whose copy may
  be older. While that file is not there, no session starts.
- **`co verdict` prints what others ask to change above `recorded:`.** It stood below, and whoever read that far alone missed it.
- **The author of a change whose row shares something with another repository's row says what it compared,** before its
  request is ready. `co pr link` names the other row's request at its newest commit, or the row alone while it has none, and
  takes the answer with `compared`. Once the other side moved, the older answer is told as such. `[bonds]` in
  `questions.toml` holds the question; without it nobody is asked.
- **The offer of a row that a last look opened again says so:** "It is built; the last look found: …" with the first line
  of what was found. `co take` without a row and a member's next piece say the same behind the row.
- **`co update` says when the old version goes on serving:** a daemon that launchd did not start keeps the program it was
  started on. The update's last line now names that program, its pid and how to start the new one. It ends no process.
- **`co update` under a lock ends no job that it could not start again.** A job that launchd holds to the old binary has to
  be loaded anew, which no program inside a sandbox may do. It now stays as it is, and the update says to run it from a
  session or a terminal outside the lock.
- **`co settings check` asks for a rule that closes the path:** a path from the root has two slashes in it, as Claude Code
  reads one with a single slash from the settings' folder.
- **Call paths begin at `main` in a package that has a build script:** both have one name in an index, and the build
  script's was taken. The program's public functions are no longer told as ways in.
- **A function that builds options with clap's `Arg::new` is a way in,** by its program and the first of its options.
- **`co callers` counts a change from the branch that origin calls its main one,** `master` too; from `main` where the clone
  was told of none.
- `co cargo fmt` starts the toolchain that `format` of the repository names in `lanes.toml`, such as a dated nightly,
  where the call names none.
- **`co github` says how many calls GitHub counted beyond the daemon's own:** those of members' commands, and queries that
  cost more than one. It hears each answer's word on the limits, a refusal's too, where it asked GitHub every ten minutes
  before. GitHub counts some routes of one login apart from the others: the fullest count is shown, and warned of.
- **A list read in pages counts a call for each page** in `co github`, as GitHub counts it.
- **`co callers uses` names the Rust files it read the names of, and the files in another language that it did not read,**
  for which it can't tell what uses their names. A change without Rust is no longer told that nothing uses its names.
- **`co pr diff` of a request from outside that adds no Rust leaves out the lint's line on free functions.**
- **`roles.toml` says at how many tokens a conversation is compacted.** `compact_at` of `[common]` holds for every session,
  and a role's own, a higher one, for the conversations of its members. `co hook settings` prints both parts for
  `.claude/settings.json`: the variable `CLAUDE_CODE_AUTO_COMPACT_WINDOW` in `env`, and a `PreCompact` hook,
  `co hook compact`, where a role has a size of its own. `co settings check` asks for them.
- **Without `compact_at` Claude Code decides, also for a member that `co` wakes.** Before, `co` compacted a wake at 350,000
  tokens. Name `compact_at = 350000` in `[common]` to keep that.
- **Three lints ask the author of a change:** `copied-block`, at a block of ten lines or more that the change adds and that
  stands somewhere else in the repository too, in Rust, TypeScript, JavaScript and Solidity; `growing-function`, at a
  function of TypeScript or JavaScript over 200 lines that the change makes ten or more lines longer; `untested-solidity`,
  at an error or a contract that the change adds and that no test names. Each starts as `told`.
- **A lint can compare a change with the whole repository.** Its files are read where such a lint is not `off`.
- **A lint asks the author at each place it finds.** `lints.toml` says for each lint what it does (`mode`): `off`; `told`,
  where `co pr link` asks and nothing waits; `ask`, where an approve waits for the author's answers and for a reviewer's
  judgement of them; `refuse`, where the request stays a draft until the place is mended. `question` words its question.
- **A mended place is gone at the next head.** Where the code stays as it is, `co pr link --answers` takes
  `{"set": "lints", "place": 1, "question": "<lint>", "cannot": "<why>"}`, and the reviewer reads it.
- **`co costs` counts for each lint,** over thirty days, the finds that were mended, those with a reason, and the open ones.
  A lint with more reasons than mends is named to the team lead once.
- Without `lints.toml`, or with `asked = false` in it, nobody is asked, and `free-function` refuses as before.
- **`co recall` counts each quote that names the owner as their words,** also without a date on its line, as in
  `**Answer (Ada):** "keep both shelves"`: such a record no longer ranks behind the ones without their words. So does a
  quote under a heading that names the owner and a day, and what follows `decided by Ada` in a meeting. The day of the
  heading or of the decision prints behind the record's head.
- **The files of a change are read from the daemon's copy of the repository,** by two starts of git for every 256 files in
  place of one query of GitHub for every 50. A repository that the App is not installed for is read from GitHub as before.
- **Finished changes that wait for a place go together into one request.** As soon as two in the line of a repository share no
  file and neither waits for the other, their authors hear who opens the request, as a draft that takes no place, and the
  command that puts the others in: `co pr join <link>`. Three go together at most. The request gets the place, where the first
  of them stood.
- **`co pr apart <branch> --because "<why>"`, a team lead's alone, has a change go in by itself,** such as one on which a
  finding would hold the others for long.
- **`co settings check` begins with the checkout that it read.** Without a folder that is the main one, whatever folder you
  stand in.
- **The refusal of a plan edited by hand names at most five rows,** and how many more there are.
- **A row that is a review, `none, a review` in its files, is not offered to who takes no reviews.**
- **An ask to a role goes past who wrote the pull request that it links,** while somebody else of the role can answer.
- **Four more lints ask about a change of Rust,** each `told` until `lints.toml` says otherwise:
  - `stored-form`: a type that serde writes and reads got a field that has to be there, any field where the version before
    refuses one it does not know, or a kind.
  - `ask-in-loop`: a loop starts a program, or asks a network or a database, once for each item.
  - `nested-deep` and `nested-too-deep`: a block stands more than five or six levels deep.
- **`git blame` passes over the reformat** once a clone has `git config blame.ignoreRevsFile .git-blame-ignore-revs`.
- **The daemon makes the index of who calls whom by itself,** for each repository of a project in `projects.toml` that has an
  open request: it compiles the newest commit of the main branch from its own copy, at the lowest priority, behind the
  queue's runs, and in a sandbox that macOS alone has: a daemon on Linux makes none. The commit holds a
  `Cargo.lock` beside its `Cargo.toml`, and its packages are such as everybody may fetch, from a registry or by git. A branch is answered by that index and its changed files.
  A commit whose code does not compile is tried once by each version of `co`; any other failure is tried again after an hour. The workflow `callers.yml` is no longer read,
  and may go. Where there is no index, one line says why: `no call paths: …`; of a repository without Rust code
  only `co callers of` says so.
- **A row ends with one look.** `co plan steps` and `--steps-file` refuse a last step that takes a time, such as `live: the
  calls of an hour`, and say where the measure goes: on a copy in a step before the merge, or into a reminder by
  `co remind add … --row`. Steps that stand already stay.
- **A row of several requests is asked about.** Where its steps hold more than one `merged:`, `co plan` asks whether each is
  a row of its own. Where a new row's text says that it comes after an open row and its `after` cell does not, `co plan` with
  `asks_split` asks for the cell.
- **The state of the open requests is told also right after a push.** GitHub may leave one check suite of a new commit empty
  in its answer, and `co` then refused the answer for all requests. That one request is not told yet and is asked again.
- **Who has a last look gets no second one, and no row, before it is settled.** Between two turns such a member counted as
  free.
- **An open review and a free row go to one member at a time.** The next one hears of it where nobody took it within three
  minutes: first who judged the request before, then whoever has the shortest conversation. A task's lead hears of a row
  that nobody took once no member at rest is left to ask. `calls_at_once` in `build/routing.toml` says how many hear at a
  time, one without the line.
- **The end of a run says how many tests ran for pytest, unittest, jest, vitest, forge and `go test` too.** `tests.toml` names how each runner prints them, and a company adds its own. A run of tests that passed and tells no number says so, since it may have run none.
- **`co verdict` and `co pr link` read the answers of their own pull request alone,** not the task's older file of all
  answers beside them, which they read several times in one call.
- **Your company's checkout and its worktrees read git settings of their own,** from `build/git-hooks/company/config`, which
  you write; no clone reads them. `co hook clones` names that file, so with an App write `build/git-hooks/public.config`
  anew: `bin/co hook clones > build/git-hooks/public.config`. Until then each session says that the file differs.
- **The daemon writes what the hooks of a session's start leave for its commands:** the line that puts the company's `git`
  and `gh` first on PATH, and zsh's `setopt nonomatch`. An ask names one of the two and carries no text of its own.
- **With no daemon the session hears it:** `co shims` and `co staff card --hook` say which line is missing and why.
- **A command hands its write of the task store to the daemon,** which applies it under the store's lock. It refuses a
  line that names another member than the caller, by the kernel's word, and a kind that none of the caller's roles may
  hand in. It follows no link below the store's folder. Where a file that the write was decided from moved, the command
  decides anew, for 20 seconds at most.
- **A page may send `{"send":"measure_disk"}` to `/press`:** the disk is measured anew, and the answer is
  `{"measuring":"disk"}`. `disk.look` takes no field: `disk.look?again=true` is refused.
- **A session that a task names and the staff never hired hears how its runs ended,** at its session: the first one of
  a new company, which manages its task without being hired, among them.
- **A task whose team lead or manager the staff never hired is no longer told as one that nobody leads.** Only a lead or
  manager who left the staff counts as gone.
- **git runs in the cache of the personality with the switches it has in the store:** no hook of that folder starts, and
  git tidies nothing up there by itself.
- **`co-lints` names fewer functions that can't move onto a type:** a function that a macro gets by name, as in
  `entrypoint!(process)`, and one that takes `Pubkey`, `serde_json::Value`, `toml::Value` or `toml::Table` first. A type of
  your own called `Value` or `Table` stays an object.
  A function that takes an object by value and gives one of the last three is named now, as one that gives a `String` is.
- **The lints that compare a change with the whole repository read every file:** a path with other than ASCII letters is
  read, and `unused-code` takes an import by `@/` or `~/` as a use of each file whose path ends in the rest of it. A
  comparison that runs past its time is said, and counts as one that looked, so an approve waits for it no more.
- **`co lock check` looks at the places closed to writing, too:** how many of their files have a name outside them, and how
  many programs that launchd's jobs start or look for lie where a locked command writes. It follows each link, `#!` line and
  search folder to the end. `harmless` of the table takes such a path off the count.
- **It prints counts and never a path.** `co lock check --paths` names them.
- **An open page reads the merge settings once for each commit of main,** and starts no git for the next looks. A page left open costs the daemon about a third less.
- **The model of each claude that co starts is set in `models` under `[claude]` of `company.toml`:** `wake` for a woken
  member's session, `read`, `search` and `judge` for its helpers. Each defaults to the model co started before.
  `co agent --model` takes `read` or `search`; `sonnet` and `haiku` still mean them.
  `co settings check` tells of a model whose price co does not know. The version before refuses the key `models`: write it
  after the update, and take it out before a way back.
- **A reviewer is asked the question that waited longest over all pull requests of a row.** Since each pull request keeps
  its answers in a file of its own, the order went by pull request: one reviewed again after a later one was asked what
  had just been asked there.
- **`co order` and `co task show` say who looks at a merged row:** who has its last look and since when, or that it is free, and what it waits for. A row that did not work shows who saw it, when and what, until somebody takes it.
- **An open page costs the daemon less.** All its routes share the decisions, which are read again only once their log changed, and each task keeps the repositories of its pull requests. Both were worked out anew for every look at the table.
- **The build server runs a `cargo test` as `cargo nextest run`** in a project that has a `.config/nextest.toml`, so the tests
  of all test programs run side by side: a whole run of this repository took 239 s in place of 332 s. The tests in the
  code's texts run after them. A command with a word that nextest reads otherwise, such as `--nocapture`, goes as it is.
- **The build server runs the tests of a public project that nobody wrote a recipe for.** The first run of it has an image
  made with the project's packages for Rust and npm, and itself runs elsewhere; later runs go there. Nothing of the project
  runs while there is a network. Run `server/setup.sh` again: it makes the user `stranger` and the unit `build-stranger`.
  `server/README.md` names the limits.
- **The build server runs twelve jobs at once in place of ten.** Processors and memory stood half unused while calls waited.
- **The build server's own test runs only for a request that changes `server/`.** It waits for a minute in all, and each other
  request's check ends that much sooner. On `main` it runs each time.
- **`page.stream` answers each topic by itself, always.** The form for all topics as one goes. Its sample `page.stream.json`
  now holds the form by topic, and `page.stream.by_topic.json` the same. A page may still ask with `by_topic=true`: the word
  changes nothing. A page that keeps a copy of the sample in the old form does not fit this `co`.
- **`page.stream` tells each open ask between members once, when it changes,** in its topic `mail`.
- **A change is tried by the trial of the version that serves, before it merges.** The check `ci` builds that version
  from its tag and has it try the new program as it tries the next version before it installs it: with its own steps and
  its own answers for GitHub. Where it refuses, `ci` fails with the words of its step, so a change that would keep every
  later version from coming live is seen before its merge.
- **Three jobs share the tests of a request,** `Tests on Linux, 1 of 3` to `3 of 3`: each builds them and runs a third. The first
  also runs the doc tests, the samples and the trial. `ci` waits for all three and the lints.
- **A list of the commits between two commits holds 250 at most,** as GitHub's own does. Whoever asks for a longer one is told
  that there are more, in place of a cut list, and how far a branch is ahead is counted without a list.
- **`co pr link` asks about a contract's setter that loosens a check:** one that changes a value which another function
  checked before it stored something, and doesn't look at that itself. The lint is `loosened-check` in `lints.toml`.
- **It asks about nine classic holes of a contract:** a call or a token transfer whose failure nobody sees, a
  `delegatecall` to an address of the caller's choice, `selfdestruct`, `tx.origin` in a condition, `msg.value` in a loop,
  tokens taken from an address the caller names, chance taken from the block, and several texts hashed side by side.
  The lint is `contract-hole`.
- **Both read what solc prints of the syntax of both sides,** in a few seconds, and build nothing. They need the solc that
  `foundry.toml` names, as forge keeps it, and the libraries in the working folder, a clone that holds the change.
  Without them `co pr link` says what did not read. Both start as `told`.
- **No compiler starts where a commit of somebody outside the company is in the change, or in what it goes into,** and
  the repository's default branch lacks it: `co pr link` says so. The clone's `origin` has to be that repository. A commit is ours by its address: the clone's own, or the one GitHub gave the owner or the App.
- **What a last look saw stays to be read.** `co order <task>` names who looked, when and what they saw also once somebody
  took the row to mend it, and `co task show` names the last five looks that closed a row.
- **A row that a last look found broken is called free or in work again,** where it read `live, last look` until its next
  request.
- **The daemon reads what git itself holds from its own copy of the repository:** the files a request changes, compares of
  two commits, a commit's parents and a request's commits. GitHub is asked where the two ends of a request stand and how
  many files it counts between them; where the copy tells another number, and where there is no copy, GitHub's own list
  is read as before.
- **What a repository holds is told by git in every company:** a comparison, a shared commit, the parents, which commit holds
  which, the text of a file. GitHub is asked only where a branch stands. Without an App the daemon now copies each repository
  it is asked about too, and fetches it as `gh` is signed in. A commit that the repository lacks is refused.
- **The daemon asks git once what two commits differ by,** which holds the other, and which commits lie between them. That
  never changes, so it is kept in memory for whoever asks next, up to 256 MiB of patches. Before, each list of a request's
  files started four programs again each hour, though neither end had moved.
- **Writes of the task store that arrive together land in one commit.** While the daemon applies one, the others gather, and
  the next commit takes them all. Each is judged with those before it applied and has its own answer: a refused or a stale
  one stops no other, and where the one commit fails, each is written by itself.
- **The daemon looks for edits by hand once a minute, and where another program wrote or a write failed,** and no longer
  before each write. An edit of a task's text then waits for that look; an edited log is put back by the next write that adds to it.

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
