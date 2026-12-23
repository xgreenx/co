// The sample company's answers, checked against the types the page reads.

<<<<<<< page-look
import type { Marks, Members, Roles, Tasks, Versions, Waits } from '../answers.js'
=======
import type { Day, Marks, Members, Tasks, Versions, Waits } from '../answers.js'
import { day } from './answers/page.day.js'
>>>>>>> page-missed
import { members } from './answers/page.members.js'
import { roles } from './answers/page.roles.js'
import { tasks } from './answers/page.tasks.js'
import { versions } from './answers/versions.read.js'
import { waits } from './answers/page.waits.js'

export interface Answers {
  'page.tasks': Tasks
  'page.waits': Waits
  'page.members': Members
  'page.day': Day
  'versions.read': Versions
  'page.roles': Roles
}

export const sample = (): Answers =>
<<<<<<< page-look
  structuredClone({ 'page.tasks': tasks, 'page.waits': waits, 'page.members': members, 'versions.read': versions, 'page.roles': roles })
=======
  structuredClone({ 'page.day': day, 'page.tasks': tasks, 'page.waits': waits, 'page.members': members, 'versions.read': versions })
>>>>>>> page-missed

export const marks: Marks = {
  started: '2026-05-04T08:00:00Z',
  mail: 1,
  store: 1,
  staff: 1,
  waits: 1,
  prs: 1,
  unnamed: 1,
}
