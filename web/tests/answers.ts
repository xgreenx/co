// The sample company's answers, checked against the types the page reads.

import type { Day, DiskLook, Marks, Members, Moves, Notes, PageLook, Roles, Tasks, Versions, Waits, Wishes } from '../answers.js'
import { disk } from './answers/disk.look.js'
import { traffic } from './answers/msg.traffic.js'
import { day } from './answers/page.day.js'
import { members } from './answers/page.members.js'
import { notes } from './answers/page.notes.js'
import { roles } from './answers/page.roles.js'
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
  'page.wishes': Wishes
  'disk.look': DiskLook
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
    'page.look': { creatures: { developer: 'dart', reviewer: 'eye' } },
    'msg.traffic': traffic,
    'page.wishes': wishes,
    'disk.look': disk,
  })

export const marks: Marks = {
  disk: 1,
  started: '2026-05-04T08:00:00Z',
  mail: 1,
  store: 1,
  staff: 1,
  waits: 1,
  prs: 1,
  unnamed: 1,
  quiet: 1,
}
