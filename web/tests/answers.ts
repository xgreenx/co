// The sample company's answers, checked against the types the page reads.

import type {
  Day,
  Marks,
  Members,
  Moves,
  Notes,
  PageLook,
  Roles,
  Rows,
  Talk,
  Tasks,
  Versions,
  Waits,
  Wishes,
} from '../answers.js'
import { traffic } from './answers/msg.traffic.js'
import { day } from './answers/page.day.js'
import { members } from './answers/page.members.js'
import { notes } from './answers/page.notes.js'
import { roles } from './answers/page.roles.js'
import { rows } from './answers/page.rows.js'
import { talk } from './answers/page.talk.js'
import { tasks } from './answers/page.tasks.js'
import { versions } from './answers/versions.read.js'
import { waits } from './answers/page.waits.js'
import { wishes } from './answers/page.wishes.js'

export interface Answers {
  'page.tasks': Tasks
  'page.waits': Waits
  'page.members': Members
  'page.day': Day
  'page.notes': Notes
  'versions.read': Versions
  'msg.traffic': Moves
  'page.roles': Roles
  'page.rows': Rows
  'page.talk': Talk
  'page.wishes': Wishes
  'page.look': PageLook
}

export const sample = (): Answers =>
  structuredClone({
    'page.day': day,
    'page.tasks': tasks,
    'page.waits': waits,
    'page.members': members,
    'page.notes': notes,
    'versions.read': versions,
    'page.roles': roles,
    'page.rows': rows,
    'page.talk': talk,
    'page.look': { creatures: { developer: 'dart', reviewer: 'eye' } },
    'msg.traffic': traffic,
    'page.wishes': wishes,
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
