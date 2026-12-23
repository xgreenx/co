// What the daemon's routes answer, field for field.

/** `page.tasks`: the open tasks by orbit, the longest placed first, those on none last. */
export type Tasks = Task[]

export interface Task {
  id: string
  title: string
  /** What it is for: its first sentence. */
  goal?: string
  /** Its priority; none until somebody has placed it. */
  orbit: Orbit | null
  /** Since when it is on that orbit. */
  placed: string | null
  step: Step
  /** How many rows of its plan are done; none without a plan. */
  filled?: { done: number; all: number }
  rows: Row[]
  prs: TaskPr[]
  decisions: Decision[]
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
  id: string
  owners: string[]
}

export interface PrLink {
  owner: string
  repo: string
  number: number
}

export interface TaskPr extends PrLink {
  /** Who moves next. */
  move: 'author' | 'reviewers' | 'merge'
}

export interface Decision {
  id: string
  at: string
  text: string
}

/** `page.waits`: what waits on the owner. */
export interface Waits {
  items: Item[]
  blockers: OwnersBlocker[]
  /** How many more wait whose words stay out. */
  hidden: number
}

/** An item of the owner's list. */
export interface Item {
  n: number
  what: string
  recommend: string
  since: string
  /** The page of what ends it: a pull request or a workflow run. */
  link?: string
  details?: Details
}

/** An open blocker to the owner. */
export interface OwnersBlocker {
  blocker: { task: string; id: string }
  what: string
  recommend: string
  since: string
  details?: Details
}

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
  choices: { say: string; then: string }[]
  /** What it takes of the owner. */
  takes: string
  /** Until when an answer helps. */
  by?: string
  undo: string
  /** What stands still until then. */
  holds?: Hold[]
}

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

/** `page.members` */
export type Members = Member[]

export interface Member {
  name: string
  role: string
  working: boolean
  since: string
  /** Its last closing sentence and the task it was said for. */
  said?: { task: string; text: string }
}

/** `page.day`: what happened in the tasks, oldest first. */
export interface Day {
  events: Happened[]
  /** The `since` that goes on where this answer ends; none when it holds the last event. */
  next: string | null
  /** How many tasks have a log that cannot be read. */
  unread: number
}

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
  role: string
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

/** `page.follow`: a mark for each part, which moves when the part does. */
export interface Marks {
  started: string
  mail: number
  store: number
  staff: number
  waits: number
  prs: number
  unnamed: number
}

/** A part of the page: its answer, or none when its route gave none. */
export interface Parts {
  tasks?: Tasks | null
  waits?: Waits | null
  members?: Members | null
  versions?: Versions | null
}

/** One way to draw the tasks. */
export interface Shape {
  update(parts: Parts): void
  close(): void
}
