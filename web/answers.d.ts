// What the daemon's routes answer, field for field.

/** `page.tasks` */
export type Tasks = Task[]

export interface Task {
  id: string
  title: string
  /** What it is for: its first sentence. */
  goal?: string
  /** Its place in the owner's order. */
  rank?: number
  step: Step
  /** How many rows of its plan are done; none without a plan. */
  filled?: { done: number; all: number }
  rows: Row[]
  prs: TaskPr[]
  decisions: Decision[]
}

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
  items: Wait[]
  /** How many more wait whose words stay out. */
  hidden: number
}

export interface Wait {
  id: string
  what: string
  recommend: string
  since: string
  link?: PrLink
  task?: string
  why?: string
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
}

/** One way to draw the tasks. */
export interface Shape {
  update(parts: Parts): void
  close(): void
}
