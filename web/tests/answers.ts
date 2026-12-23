// The sample company's answers, checked against the types the page reads.

import type { Marks, Members, Moves, Notes, Roles, Switches, Tasks, Versions, Waits } from '../answers.js'
import { traffic } from './answers/msg.traffic.js'
import { members } from './answers/page.members.js'
import { notes } from './answers/page.notes.js'
import { roles } from './answers/page.roles.js'
import { switches } from './answers/page.switches.js'
import { tasks } from './answers/page.tasks.js'
import { versions } from './answers/versions.read.js'
import { waits } from './answers/page.waits.js'

export interface Answers {
  'page.tasks': Tasks
  'page.waits': Waits
  'page.members': Members
  'page.notes': Notes
  'versions.read': Versions
  'msg.traffic': Moves
  'page.roles': Roles
  'page.switches': Switches
}

export const sample = (): Answers =>
  structuredClone({
    'page.tasks': tasks,
    'page.waits': waits,
    'page.members': members,
    'page.notes': notes,
    'versions.read': versions,
    'page.roles': roles,
    'page.switches': switches,
    'msg.traffic': traffic,
  })

export const marks: Marks = {
  started: '2026-05-04T08:00:00Z',
  mail: 1,
  store: 1,
  staff: 1,
  waits: 1,
  prs: 1,
  unnamed: 1,
  quiet: 1,
}
