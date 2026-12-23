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

/** `msg.traffic`: who waits for whom and who wrote to whom, without a word of a message. */
export interface Traffic {
  asks: OpenAsk[]
  messages: Moved[]
  /** Whether more were sent after the last of them. */
  more: boolean
}

/** A message from a member to others. */
export interface Moved {
  id: string
  at: string
  from: string
  to: string[]
  kind: 'ask' | 'answer' | 'offer'
  /** The message it answers, hands on or follows. */
  re: string | null
  task: string | null
}

/** An ask that nobody has answered. */
export interface OpenAsk {
  id: string
  since: string
  /** Who waits for the answer. */
  from: string
  /** Who owes it. */
  to: string
  read: string | null
  /** Whether the review of a pull request answers it. */
  review: boolean
  state: 'waiting' | 'parked' | 'old'
  task: string | null
}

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
  /** The messages, and since when they are counted. */
  traffic?: (Traffic & { since: string }) | null
  versions?: Versions | null
}

/** One way to draw the tasks. */
export interface Shape {
  update(parts: Parts): void
  close(): void
}
