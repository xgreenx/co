// The sample company's answers, checked against the types the page reads.

import type { Routes } from '../answers.js'
import { disk } from './answers/disk.look.js'
import { traffic } from './answers/msg.traffic.js'
import { day } from './answers/page.day.js'
import { deploys } from './answers/page.deploys.js'
import { past } from './answers/page.history.js'
import { look } from './answers/page.look.js'
import { decisions } from './answers/page.decisions.js'
import { members } from './answers/page.members.js'
import { titles } from './answers/page.merge_titles.js'
import { merges } from './answers/page.merges.js'
import { notes } from './answers/page.notes.js'
import { roles } from './answers/page.roles.js'
import { rows } from './answers/page.rows.js'
import { runs } from './answers/page.runs.js'
import { talk } from './answers/page.talk.js'
import { switches } from './answers/page.switches.js'
import { tasks } from './answers/page.tasks.js'
import { versions } from './answers/versions.read.js'
import { waits } from './answers/page.waits.js'
import { wishes } from './answers/page.wishes.js'

/** The routes that answer with a sample; the test speaks for the others. */
export type Answers = Omit<Routes, 'page.follow'>

export const sample = (): Answers =>
  structuredClone({
    'page.day': day,
    'page.tasks': tasks,
    'page.waits': waits,
    'page.members': members,
    'page.merges': merges,
    'page.merge_titles': titles,
    'page.runs': runs,
    'page.notes': notes,
    'versions.read': versions,
    'page.roles': roles,
    'page.rows': rows,
    'page.talk': talk,
    'page.switches': switches,
    'page.look': look,
    'msg.traffic': traffic,
    'page.wishes': wishes,
    'disk.look': disk,
    'page.deploys': deploys,
    'page.history': past,
    'page.decisions': decisions,
  })

export { marks } from './answers/page.follow.js'
