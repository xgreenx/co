// What the daemon's routes answer, field for field.

/** `page.tasks`. What the page may not show is none. */
export interface Tasks {
  /** The open tasks by orbit, the longest placed first, those on none last. */
  tasks: Task[]
  /** How many tasks are missing or lack a part, since a file can't be read. */
  unread: number
}

export interface Task {
  id: string
  title: string | null
  /** What it is for: its first sentence. */
  goal: string | null
  step: Step
  /** Since when the owner has it paused; none while it goes on. */
  paused: string | null
  /** Whether its pull requests merge without the owner. */
  merges_without_owner: boolean
  /** Its priority; none until somebody has placed it. */
  orbit: Orbit | null
  /** Since when it is on that orbit. */
  placed: string | null
  rows: Row[]
  /** How many rows of its plan are done; none for a plan without rows. */
  filled: { done: number; all: number } | null
  prs: TaskPr[]
  /** The task's own that hold, the newest first. */
  decisions: Decision[]
  blockers: Blocker[]
  /** When its log last grew. */
  last: string
}

/** A priority. */
export type Orbit = 'now' | 'next' | 'later'

/** Where a task stands in the company's flow. */
export type Step =
  | 'intake'
  | 'triage'
  | 'discovery'
  | 'clarification'
  | 'planning'
  | 'execution'
  | 'knowledge'
  | 'learning'
  | 'done'

/** An open row of a plan. */
export interface Row {
  /** The first word of its label. */
  id: string | null
  /** Its name. */
  label: string | null
  /** The first sentence on it, where that is short. */
  says: string | null
  owners: string[]
  /** Since when the member that took it holds it; none where the plan names its owner itself. */
  taken: string | null
  /** When its line in the plan was last written, a take of it included; none where the store cannot tell. */
  written: string | null
  /** The role it is free for. */
  free_for: string | null
  /** What it waits for. */
  on_hold: string | null
}

/** `page.rows`: the rows of a task's plan, in its order. */
export interface Rows {
  rows: PlanRow[]
}

export interface PlanRow {
  /** The first word of its label, with `~2` behind it for the second row of that word. */
  id: string | null
  label: string | null
  /** All that its label says. */
  text: string | null
  owners: string[]
  /** Since when the member that took it holds it; none where the plan names its owner itself. */
  taken: string | null
  state: 'waiting' | 'held' | 'done' | 'dropped'
  /** The ids of the rows of this plan that come first. */
  after: string[]
  /** The rows of other tasks that come first. */
  elsewhere: { task: string; row: string; state: PlanRow['state'] }[]
  /** What it comes after in the plan's own words. */
  words: string[]
}

/** An open pull request of a task. */
export interface TaskPr {
  owner: string
  repo: string
  number: number
  /** The member who linked it. */
  registered_by: string | null
  /** Who moves next. */
  move: 'author' | 'reviewers' | 'merge'
  /** Since when. */
  since: string
}

export interface Decision {
  id: string
  /** The day it was said. */
  day: string
  text: string | null
}

/** `page.decisions`: what the owner decided, the last recorded first. */
export interface Decisions {
  decisions: OwnerSaid[]
  /** Where the rest goes on; none where this is all. */
  next: string | null
  /** How many are missing, since a log cannot be read. */
  unread: number
}

/** One decision of the owner. */
export interface OwnerSaid {
  id: string
  day: string
  task: string | null
  words: string | null
  settles: string | null
  replaced_by: string | null
}

/** An open blocker of a task. */
export interface Blocker {
  id: string | null
  by: string | null
  what: string | null
  /** Whom it waits for. */
  to: string | null
  since: string
}

/** `page.waits`: what waits on the owner. */
export interface Waits {
  items: Item[]
  blockers: OwnersBlocker[]
  /** What was pressed together last, until one of its items is pressed alone. */
  lists: PressedList[]
  /** How many more wait whose words stay out. */
  hidden: number
  /** What the owner put off, the next to come back first: none of it waits. */
  later: (Item & { until: string })[]
  /** How many more are put off whose words stay out. */
  later_hidden: number
  /** How many tasks have a log that cannot be read: more may wait there. */
  unread: number
}

/** An item of the owner's list. */
export interface Item {
  n: number
  /** Who asks. */
  by: string | null
  what: string
  recommend: string
  since: string
  /** The page of what ends it: a pull request or a workflow run. */
  link?: string
  details?: Details
  /** The digest of the item as it is now: an answer in words to one that was written anew carries another. */
  mark: string
  /** Where its button stands; none for an item that no press ends. */
  stand: Stand | null
  /** Set while GitHub has yet to tell of the button: it stands as the item has it, without what GitHub adds. */
  unread?: boolean
  /** What the owner answered to it, null for words the page may not show; none while it is open, as it is again once it is written anew. */
  answered?: { at: string; words: string | null }
  /** Set where it asks a question of a task, which the first answer ends: nothing is left to change then. */
  question?: boolean
}

/** Where a button stands. */
export type Stand =
  | ({ is: 'ready' } & Ready)
  /** Pressed in a list, where it waits for its turn. */
  | { is: 'listed'; list: number }
  | { is: 'stopped'; why: string[] }
  /** Members hold what it merges, and `why` is what else stops it. A press can be taken once the last hold is lifted. */
  | {
      is: 'held'
      /** `part` is the pull request held, where the button's own joins it. */
      by: { part?: string; by: string; since: string; reason: string[] }[]
      why: string[]
      /** How its last press failed. */
      failed?: { at: string; why: string; link: string | null }
    }
  /** What it merges conflicts with its base, `by` mends that, and `why` is what else is known to stop it. */
  | { is: 'conflict'; by: string; why: string[]; failed?: { at: string; why: string; link: string | null } }
  | { is: 'pressed'; at: string; link: string | null }
  | { is: 'done'; at: string; link: string }
  | { is: 'failed'; at: string; why: string; link: string | null; next: Ready | null }
  /** Pressed, and nothing says what became of it. */
  | { is: 'unanswered'; at: string; link: string }

/** What can be pressed now. */
export interface Ready {
  shown: Shown
  /** The digest of `shown`: a press on anything that has changed since carries another one. */
  mark: string
}

/** All that is read before a press. */
export interface Shown {
  /** The button's words. */
  words: string
  /** Every part of what the press does. A long one goes on in the next of the same name. */
  facts: { name: string; text: string }[]
  /** What is good to know before a press, as a red check. */
  notes: string[]
  /** Whether a press takes the owner's passkey where it comes over the internet. */
  passkey: boolean
  /** When its last press failed. */
  failed?: string | null
}

/** What the page sends; each names the item it is about. */
export type Sent =
  | ({ send: 'press' } & Press)
  | ListSent
  | ({ send: 'free_disk' } & FreeDisk)
  | ({ send: 'docker' } & DockerWish)
  | ({ send: 'self_merge' } & Switching)

export type ListSent =
  /** Several at once, in this order, each at the mark of what was read. */
  | { send: 'press_list'; items: { item: number; mark: string }[] }
  /** Run the item a list stopped at, as it was read now, then the rest. */
  | { send: 'go_on'; list: number; press: Press }
  /** The sentence of a word; nothing is written down. */
  | { send: 'ask'; word: Word; files?: Picked[] }
  | ({ send: 'word' } & WordSent)
  /** Leave the item a list stopped at, and run the rest. */
  | { send: 'skip'; list: number; item: number }
  /** Start no more of a list. */
  | { send: 'end'; list: number }

/** What the owner says with a form. */
export type Word =
  | { says: 'answer'; item: number; mark: string; text: string }
  /** Asks who asked the item, which stays on the list. */
  | { says: 'ask_back'; item: number; mark: string; text: string }
  | { says: 'task'; text: string }
  | { says: 'line'; to: string; text: string }
  /** Something about a task: its team lead gets it, and the manager a copy. */
  | { says: 'about'; task: string; text: string }
  | { says: 'staff'; role: string; more: boolean }
  | { says: 'assign'; member: string; task: string }
  | { says: 'orbit'; task: string; to: Orbit }
  | { says: 'stop' }
  /** Ends a stop of all work. */
  | { says: 'go_on' }
  | { says: 'later'; item: number; until: string }
  /** Whether only critical requests of the task need the owner. */
  | { says: 'free'; task: string; on: boolean }
  | { says: 'pause'; task: string; on: boolean }
  /** Whether this machine builds one thing at a time. */
  | { says: 'quiet'; on: boolean }
  /** Sets back what stood there before the named word. */
  | { says: 'undo'; word: string }

/** A file that went with a word. */
export interface Attached extends Stored {
  name: string
}

/** A file for a word, stored before: at most 10 go with one text, and a text may be empty beside them. */
export interface Picked {
  sum: string
  /** What the owner's computer calls it. */
  name: string
}

/**
 * The answer to `POST /files`, whose body is the file, 50 MB at most, sent with the pass of a press. `GET /files/<sum>`
 * gives it back. 503: two arrive already. 507: there is no room.
 */
export interface Stored {
  sum: string
  /** By its bytes: a browser saves `pdf` and `other` and shows the rest. */
  kind: 'png' | 'jpeg' | 'webp' | 'gif' | 'pdf' | 'text' | 'other'
  size: number
}

/** A word as it goes out, with the mark of the sentence the server gave for it. */
export interface WordSent {
  /** The number this page drew for the form. */
  form: string
  word: Word
  files?: Picked[]
  /** The digest of that sentence. */
  mark: string
}

/** A refusal is one line for the owner. */
export type AskedWord = { ask: { sentence: string; mark: string } } | Refused
/** `undoable`: whether it can be taken back; the others have reached somebody by then. */
export type SaidWord = { said: { id: string; sentence: string; undoable: boolean } } | Refused

/** A press that began nothing, and why. */
export interface Refused {
  refused: string
}

/** Several that were pressed at once: one runs after the other, and the first that is not done stops them. */
export interface PressedList {
  list: number
  at: string
  stand: { is: 'runs' } | { is: 'stopped'; at: string; item: number } | { is: 'ended'; at: string }
  items: { item: number; words: string; stand: Stand }[]
}

export interface Press {
  item: number
  /** The mark of what was read. */
  mark: string
}

/** An open blocker to the owner. */
export interface OwnersBlocker {
  blocker: { task: string; id: string }
  /** Who asks. */
  by: string | null
  what: string
  /** None where its asker recommends none. */
  recommend: string | null
  since: string
  details?: Details
}

/** A decision that an answer ends, with what it kept for the owner; `earlier` where the page may not name it. */
export type Ended = 'earlier' | { decision: { id: string; settles: string; keeps?: string } }

/** All the owner needs to decide. */
export interface Details {
  task?: string
  /** Where the task stands. */
  step: string
  /** The situation. */
  why: string
  /** What the owner does, one entry a click. */
  act: string[]
  /** Why it is advised. */
  because: string
  /** `ends`: the decision the answer ends. */
  choices: { say: string; then: string; ends?: Ended }[]
  /** What it takes of the owner. */
  takes: string
  /** Until when an answer helps. */
  by?: string
  undo: string
  /** What stands still until then. */
  holds?: Hold[]
  /** What makes it the owner's to decide. */
  his?: Owned
}

/** What makes a question the owner's to decide; `earlier` is a decision that the page may not name. */
export type Owned = 'earlier' | { act: string } | { topic: string } | { decision: { id: string; keeps: string } }

export type Hold = { member: string } | { row: { task: string; row: string } } | { wait: number }

/** `versions.read`: what testnet and mainnet pin. */
export interface Versions {
  /** The newest report read; none before the first. */
  report: { run: string; at: string; images: Image[] } | null
  /** Set where the last look brought none. */
  failed: { why: string | null } | null
}

/** An image on both networks. */
export interface Image {
  name: string
  state: 'same' | 'testnet_ahead' | 'testnet_only' | 'mainnet_ahead' | 'digest' | 'older' | 'unparsed'
  /** The newest version pinned; none where no tag is one. */
  testnet: string | null
  mainnet: string | null
  /** The leave of a gap to stand, until its last day. */
  hold: { reason: string | null; owner: string | null; expires: string; pr: string | null } | null
  /** The tag of each release between the two. */
  releases: string[]
}

/** `page.members`: the standing members, by role then name. */
export interface Members {
  members: Member[]
}

export interface Member {
  name: string
  role: string | null
  /** At work; waiting for input; run by wakes alone; without a session; held by its limits. */
  state: 'working' | 'idle' | 'headless' | 'down' | 'off'
  /** Since when it works or idles. */
  since: string | null
}

/** `page.switches`: what the owner turned off for the whole company. */
export interface Switches {
  /** Since when all work stands still; none while it goes on. */
  stopped: string | null
  /** Since when this machine builds one thing at a time; none at all where it can't. */
  quiet: { since: string | null } | null
}

/** `page.runs`: GitHub's checks of the open requests, and the queue of the machine that the company runs on. */
export interface TestRuns {
  /** How far back it goes. */
  since: string
  requests: TestedRequest[]
  /** By number; `null` where the queue does not read. */
  here: QueuedRun[] | null
}

export interface TestedRequest {
  pr: PrLink
  /** `null` where the page may not show it. */
  title: string | null
  owner: string | null
  task: string | null
  /** When GitHub was last asked: what came after that is not known here. */
  read: string
  /** Whether each check that a merge needs passed, so that what still goes holds nothing up. */
  through: boolean
  checks: TestCheck[]
}

export interface TestCheck {
  name: string | null
  stands: 'waits' | 'runs' | 'passed' | 'failed'
  /** Since when it waits or runs, or when one that ended started. */
  since: string | null
  ended: string | null
}

export interface QueuedRun {
  id: number
  owner: string | null
  /** `null` for a run of a task that the page never shows. One that `holds` the queue has no command to run. */
  what: { task: string | null; repo: string | null; holds: boolean; command: string | null; front: string | null } | null
  added: string
  /** When its turn came. */
  started: string | null
  ended: { at: string; how: 'passed' | 'failed' | 'answered' | 'not_run' } | null
}

/** `page.merges`: whether complete requests merge by themselves, and the requests on hold. */
export interface Merges {
  /**
   * The last switch, by whom and when; none before the first, and then it is off. A member without a name is `null`. `co`
   * is the request whose merge didn't end as it was started; `null` for one the page never shows.
   */
  switched: { to: Switching['switch']; by: 'owner' | { co: PrLink | null } | { member: string | null }; at: string } | null
  /** The repositories it works for; `null` where the settings do not read. */
  repos: string[] | null
  /** Each hold of an open request, the oldest first. */
  holds: HeldRequest[]
  /** How many more there are, whose requests stay off the page. */
  hidden: number
  /** What `co` merged by itself in the last `merged_days`, the newest first: the last ones, and each that did not merge. */
  merged: MergedRequest[]
  merged_days: number
  /** How many older ones merged that `merged` leaves out. */
  merged_more: number
  /** How many more there are, whose requests stay off the page. */
  merged_hidden: number
}

/** `page.merge_titles`: the titles of the requests in `page.merges`, each that is known and may be shown. */
export interface MergeTitles {
  titles: { pr: HeldRequest['pr']; title: string }[]
}

/** A request whose merge `co` started by itself. */
export interface MergedRequest {
  pr: { owner: string; repo: string; number: number }
  /** When the merge ended, or started where its end is not known. */
  at: string
  /**
   * How it ended: merged on the account of a login, not merged or nobody can tell, each for a reason. `null` for what
   * isn't known or may not be shown.
   */
  end: { merged: string | null } | { not_merged: string | null } | { untold: string | null } | 'started'
  /** The commit it made. */
  commit: string | null
  /** Whose approves counted, by name. */
  approved: string[]
}

/** A member keeps a request from merging. */
export interface HeldRequest {
  pr: { owner: string; repo: string; number: number }
  /** None for a member without a name. */
  by: string | null
  since: string
  /** None where it may not be shown. */
  reason: string | null
}

/** Which way the owner turns merging by itself. */
export interface Switching {
  switch: 'on' | 'off'
}

/** It stands so now. */
export interface Switched {
  self_merge: Switching['switch']
}

/** `page.notes`: what the members learned. */
export interface Notes {
  /** The notes in use, in the order they were written. */
  notes: LiveNote[]
  /** How many wait for a second member to read them. */
  waiting: number
  /** How many lines of the record can't be read. */
  unread: number
}

export interface LiveNote {
  id: string
  text: string
  /** Who wrote it. */
  by: string | null
  since: string
  /** Where it holds; everywhere when empty. */
  repositories: string[]
  /** Whom it is for; every role when empty. */
  roles: string[]
  /** What brings it up by itself; none for one that only a question finds. */
  event: Trigger | null
  question: { topic: string; question: string } | null
  /** What a program would do in its place. */
  program: string | null
  /** How often it was shown by itself. */
  shown: { times: number; members: number; last: string | null }
}

export interface Trigger {
  on: 'answer' | 'written' | 'created' | 'message' | 'call'
  /** Each word in the forms it may take; it holds one of each. */
  words: string[][]
  /** The words it holds none of. */
  lacks: string[]
  /** The words of the answered command, as `words`. */
  command: string[][]
}

/** `page.day`: what happened in the tasks, oldest first. */
export interface Day {
  events: Happened[]
  /** The title of each task they name, an ended one too; one that may not be shown is missing. */
  titles: Record<string, string>
  /** The `since` that goes on where this answer ends; none when it holds the last event. */
  next: string | null
  /** How many tasks have a log that cannot be read. */
  unread: number
}

/** The days of one absence as one, read up to `until`. */
export type Missed = Day & { until: string }

/** One event of a task; `by` is none for a session without a name. */
export type Happened = { at: string; task: string; by: string | null } & (
  | { kind: 'created' | 'resolved' }
  | { kind: 'assigned'; to: string | null }
  | { kind: 'linked'; pr: string }
  | { kind: 'settled'; pr: string; state: 'open' | 'merged' | 'closed' }
  | { kind: 'judged'; pr: string | null; decision: 'approve' | 'changes' }
  | { kind: 'taken'; row: string | null }
  | { kind: 'stepped'; step: string | null }
  | { kind: 'moved'; to: Orbit }
  | { kind: 'blocked'; to: string | null }
)

/** `msg.traffic`: who waits for whom, and who wrote to whom. */
export interface Moves {
  asks: OpenAsk[]
  messages: Moved[]
  more: boolean
}

export interface OpenAsk {
  id: string
  since: string
  from: string
  to: string
  read: string | null
  review: boolean
  state: 'waiting' | 'parked' | 'old'
  task: string | null
}

export interface Moved {
  id: string
  at: string
  from: string
  to: string[]
  kind: 'ask' | 'answer' | 'offer'
  re: string | null
  task: string | null
}

/** How a member stands: at work, waiting for `to`, or at rest; `task` is where. */
export interface Standing {
  name: string
  role: string | null
  state: 'work' | 'wait' | 'rest'
  task: string | null
  to: string | null
}

/**
 * What happened once: a member flies to a task, one speaks to others or to the owner (null), a task or one of its pull
 * requests changes. The same event has the same `id` in every answer.
 */
export type Act = { id: string; at: string } & (
  | { act: 'fly'; who: string; task: string }
  | { act: 'say'; from: string; to: (string | null)[]; what: Moved['kind']; task: string | null }
  | { act: 'planet'; task: string; what: 'born' | 'stepped' | 'blocked' | 'freed' }
  | { act: 'planet'; task: string; what: 'moved'; orbit: Orbit }
  | { act: 'moon'; task: string; pr: string; what: 'linked' | 'approved' | 'returned' | 'open' | 'merged' | 'closed' }
)

/** `page.deploys`: a task's deployments that go on, the one that started last first, then the last one that ended. */
export interface Deploys {
  deploys: Deploy[]
}

/** One deployment. */
export interface Deploy {
  /** The link of its run. */
  run: string
  name: string
  started: string
  stands:
    | { kind: 'goes' }
    /** For a person's approval. */
    | { kind: 'waits'; step: string | null }
    | { kind: 'ended'; how: Conclusion; at: string }
  /** When it is expected to end; past once it takes longer. Null while it waits, or while too few like it passed. */
  ends: string | null
  /** How many steps it is expected to have: `steps` holds a step only once its turn came. */
  of: number | null
  /** Empty once it ended. */
  steps: DeployStep[]
}

/** One step of a deployment. How long it took: from `started` to `ended`, without a wait for a person. */
export interface DeployStep {
  /** Null where the page may not show it. */
  name: string | null
  stands: { kind: 'queued' } | { kind: 'goes' } | { kind: 'waits' } | { kind: 'ended'; how: Conclusion }
  started: string | null
  ended: string | null
  /** When it is expected to end, while it goes on; past once it takes longer. */
  ends: string | null
}

/** How a run or a step ended, in GitHub's words. */
export type Conclusion =
  | 'success'
  | 'failure'
  | 'neutral'
  | 'cancelled'
  | 'skipped'
  | 'timed_out'
  | 'action_required'
  | (string & {})

/** `page.follow`: a mark for each part, which moves when the part does. */
export interface Marks {
  started: string
  mail: number
  store: number
  staff: number
  waits: number
  prs: number
  unnamed: number
  quiet: number
  /** A look at the disk is ready, or a run that deletes began, got on or ended. */
  disk: number
  deploys: number
  /** A run of this machine came, began or ended, or GitHub told of new checks. */
  runs: number
}

/**
 * Every route the page asks, with its answer. The page's server answers one only where `Question` in
 * `crates/co-web/src/question.rs` names it too.
 */
export interface Routes {
  'page.tasks': Tasks
  'page.waits': Waits
  'page.members': Members
  'page.notes': Notes
  'page.roles': Roles
  'page.rows': Rows
  'page.talk': Talk
  'page.history': Past
  'page.decisions': Decisions
  'page.switches': Switches
  'page.wishes': Wishes
  'page.look': PageLook
  'versions.read': Versions
  'msg.traffic': Moves
  'page.day': Day
  'page.follow': Marks
  'disk.look': DiskLook
  'page.merges': Merges
  'page.runs': TestRuns
  'page.merge_titles': MergeTitles
  'page.deploys': Deploys
}

/** A part of the page: its answer, or none when its route gave none. */
export interface Parts {
  tasks?: Tasks | null
  switches?: Switches | null
  waits?: Waits | null
  members?: Members | null
  /** The messages, and since when they are counted. */
  traffic?: (Moves & { since: string }) | null
  versions?: Versions | null
  /** What happened since the visit before this one. */
  missed?: Missed | null
  notes?: Notes | null
  roles?: Roles | null
  wishes?: Wishes | null
  disk?: DiskLook | null
  merges?: Merges | null
  runs?: TestRuns | null
  titles?: MergeTitles | null
  look?: PageLook | null
}

/** The kinds to delete, each with the mark of the names that were read. */
export interface FreeDisk {
  marks: string[]
}

/** A run that began, or that went on already. */
export interface Freeing {
  freeing: string
}

/** The owner holds the machine that Docker runs in, or needs it no more. */
export interface DockerWish {
  wish: 'hold' | 'done'
}

/** The machine was asked for it; `disk.look` says what became of it. */
export interface DockerAsked {
  docker: DockerWish['wish']
}

/** The machine that Docker runs in: it is on only while somebody holds it. */
export interface DockerMachine {
  power: 'unknown' | 'off' | 'starting' | 'on' | 'stopping'
  on_since: string | null
  holds: DockerHold[]
  /** When it goes off unless somebody holds it before. */
  off_at: string | null
  /** Why the owner's last wish came to nothing. */
  refused: string | null
  cores: number
  memory_gib: number
  /** How long one hold lasts. */
  minutes: number
}

export interface DockerHold {
  /** The member and its task, each null where the page does not show it; none for the owner. */
  by: { name: string | null; task: string | null } | null
  because: string | null
  until: string
}

/** `disk.look`: what a press would delete, and what the last one did. */
export interface DiskLook {
  /** When the disk was last measured; before the first time nothing else is known. */
  looked_at: string | null
  /** A new look is on its way: it counts many files, which takes minutes. */
  looking: boolean
  /** Why the newest look came to nothing; the last good one stands beside it. */
  failed: string | null
  /** The free bytes of the machine's disk. */
  free: number
  kinds: DiskKind[]
  /** Docker gave no answer: nobody knows what its containers use, so every folder stays. */
  docker_off: boolean
  /** Since when a run goes on. Missing, like the two below, from a daemon that deletes nothing yet. */
  freeing?: string | null
  /** The last run; one without an end while none goes on was cut off. */
  run?: DiskRun | null
  /** Why the last run came to nothing. */
  run_failed?: string | null
  /** Whether Docker is off, and its machine's settings said what its containers can see. */
  by_settings?: boolean
  /** Missing from a daemon that knows no such machine. */
  docker?: DockerMachine | null
}

export interface DiskKind {
  kind: string
  name: string
  /** Whether it stands chosen before the owner has said anything. */
  ticked: boolean
  /** The mark of the names in `goes`. */
  mark: string
  bytes: number
  /** Whether less than `bytes` may come back, as files that several share go only with the last of them. */
  up_to?: boolean
  things: number
  goes: { name: string; bytes: number }[]
  stays: { name: string; why: string }[]
}

export interface DiskRun {
  began: string
  ended: string | null
  free_before: number
  free_after: number | null
  went: { kind: string; things: number; bytes: number }[]
  stays: { kind: string; name: string; why: string }[]
  /** What Docker gave back to the machine, or why nothing; none where the run ended before that. */
  docker?: { bytes: number } | { nothing: string } | null
}

/** `page.wishes`: what the owner wished for, in the list's order. */
export interface Wishes {
  wishes: Wish[]
  /** How many plans that a wish names can't be read; such a wish keeps its written state. */
  unread: number
}

export interface Wish {
  number: number | null
  /** An action is something the owner does on the page. */
  kind: 'action' | 'wish'
  /** The heading it stands under. */
  section: string | null
  wish: string
  what: string | null
  /** When the owner said it, in the list's words. */
  said: string | null
  /** How far it is, in the list's words; a dropped one says why. */
  state: string
  /** The list's own state, where the rows say otherwise; the same as `state` where every row is done. */
  written: string | null
  rows: { task: string; row: string; state: 'waiting' | 'held' | 'done' | 'dropped' }[]
  /** The rows the list names and no plan has. */
  lost: { task: string; row: string }[]
  prs: Pick<TaskPr, 'owner' | 'repo' | 'number'>[]
}

/** `page.look`: how the page draws the company. The page looks each word up in a list of its own. */
export interface PageLook {
  /** The kind of creature the members of a role are, by role. */
  creatures: Record<string, string>
  /** The emblem that stands for a role where its members are small, by role: a name in `sigils.js`. */
  sigils: Record<string, string>
  /** What an orbit is called; none where the page's own word stands. */
  orbits: Partial<Record<Orbit, string>>
  /** What a role is called, by role; none where that is the role's own word. */
  names: Record<string, string>
}

/** `page.history`: what was done in a task, the newest first. */
export interface Past {
  entries: Done[]
  /** The place to ask on from; none at the first entry. */
  next: string | null
  /** How many of these the page may not show. */
  hidden: number
}

/** One thing done; `at` is none where only the day was written down. A null text is not shown to this reader. */
export type Done = { place: string; day: string; at: string | null } & (
  /** `pr` is its address. */
  | { kind: 'merged'; pr: string }
  | { kind: 'decided'; id: string; text: string | null; replaced_by: string | null }
  | { kind: 'asked'; n: number; text: string | null; ended: Outcome }
)

/** How what was asked of the owner ended. */
export type Outcome =
  | { how: 'merged' | 'closed' | 'approved' | 'rejected' | 'removed' | 'started' | 'published' }
  /** In GitHub's word. */
  | { how: 'ran'; conclusion: string | null }

/** `page.talk`: what was said about a task, the newest first. */
export interface Talk {
  entries: Said[]
  /** The place to ask on from; none at the first entry. */
  next: string | null
  /** How many of these the page may not show. */
  hidden: number
}

/** One thing said. `place` is its key in the order; `at` is none where only the day was written down. */
export type Said = { place: string; day: string; at: string | null } & (
  /** A sentence or a press of the owner's on the page. */
  | { kind: 'word'; id: string; text: string; files?: Attached[]; task: string | null; readers: WordReader[]; stands?: Stands; settled: Settled[] }
  /** What the owner said elsewhere. */
  | { kind: 'said'; text: string; settled: Settled[] }
  /** An answer to a word. */
  | { kind: 'answer'; to: string; by: string | null; text: string | null }
)

/**
 * How far a word is until its answer: it has gone to nobody yet, nobody it waits for has read it, a member has it, or that member is still in the
 * turn in which it read it. The page follows it by the marks `mail` and `staff`.
 */
export type Stands =
  | { is: 'unsent'; since: string }
  /** `to` is none for a member without a name. */
  | { is: 'sent'; to: string | null; since: string }
  /** `since` is none for one that the member put aside without an answer. */
  | { is: 'taken'; by: string | null; role: string | null; since: string | null }
  | { is: 'writing'; by: string | null; role: string | null; since: string }

/** Who got a word: those `asked` answer it, the others got a copy. */
export interface WordReader {
  member: string | null
  asked: boolean
  read: boolean
  /** What it waits for before it answers: a moment, a pull request's link or "an answer". */
  until: string | null
}

/** A decision that stands on what was said. */
export interface Settled {
  id: string
  text: string | null
  replaced_by: string | null
}

/** `page.roles`: how each role is set up, in the company's order. */
export interface Roles {
  roles: RoleSetup[]
  /** How many could not be read. */
  unread: number
}

export interface RoleSetup {
  id: string
  title: string
  description: string | null
  model: string
  effort: 'medium' | 'high'
  tools: string[]
  /** The skills its prompt names. */
  skills: string[]
  /** What it opens, and when. */
  opens: { when: string; what: string }[]
  /** The whole prompt, one part for each heading, in order. */
  prompt: PromptPart[]
  /** Who holds it now. */
  members: RoleHolder[]
  /** The reviews it gives. */
  reviews: RoleReview[]
  /** The last change of its prompt. */
  changed: { at: string; subject: string | null; pr: Pick<TaskPr, 'owner' | 'repo' | 'number'> | null } | null
}

export interface PromptPart {
  /** The heading's depth, 1 to 6; 0 for text before the first. */
  depth: number
  title: string | null
  /** Markdown without its heading; none, as the title, for a part that is not shown. */
  text: string | null
}

export interface RoleHolder {
  name: string
  /** Whether its session runs this very prompt; none when nobody recorded which it runs. */
  current: boolean | null
}

export interface RoleReview {
  /** What asks for it: `always`, or an importance. */
  asked: string
  /** Any one of these roles gives it. */
  any_of: string[]
  /** The paths that ask for it by themselves. */
  paths: { repo: string; globs: string[] }[]
}

/** What the members do now: the day goes back a minute, the messages half an hour. */
export interface Life {
  day?: Day | null
  moves?: Moves | null
}

/** One way to draw the tasks. */
export interface Shape {
  update(parts: Parts): void
  /** Where it shows the members, each new answer on what they do. */
  live?(life: Life): void
  /**
   * Where a card may stand beside it: what the card covers at each side, px. Held, what is seen stays where it is;
   * else it goes with the middle of the rest.
   */
  cover?(covers: { left: number; right: number }, held: boolean): void
  /** The card of a task came, or without one, went. */
  card?(task?: string): void
  /** Shows what one task did in a playback; without a beat, that none is told. */
  tell?(beat?: { task: string; acts: Act[] }): void
  close(): void
}

/** A kind of proof by which the owner signs in. */
export type ProofKind = 'passkey' | { account: string }

/** What the page at the door needs to ask for proofs: the answer to `/door/start`. */
export interface SignInStart {
  /** What a passkey signs, in base64 for addresses. */
  challenge: string
  providers: { provider: string; name: string }[]
}

/** A new proof, and what its provider calls the account. */
export interface Brought {
  kind: ProofKind
  called: string | null
}

/** Where a browser that is not signed in stands: the answer to every other step at `/door/`. */
export type AtDoor =
  | { is: 'leaves'; to: string }
  /** The kinds it showed, and until when another counts beside them. */
  | { is: 'one_more'; shown: ProofKind[]; until: string }
  /** The code for exactly the new proofs beside it. */
  | { is: 'code'; code: string; brought: Brought[]; until: string }
  | { is: 'waits'; until: string }
  /** What goes with each press; cookies that no script reads go with the rest. */
  | { is: 'in'; press: string }
  | { is: 'gone' }
  /** Whether a restart keeps what it ended. */
  | { is: 'out'; written: boolean }
