// The orbits: each is a priority, and what another orbit for a task would change.

/** @import { Orbit, Task } from './answers.js' */

/** Every orbit with its name, the most urgent first. A task on none is not placed yet. */
export const ORBITS = /** @type {const} */ ([
  ['now', 'Now'],
  ['next', 'Next'],
  ['later', 'Later'],
])

/**
 * The tasks as they would stand after these moves: a moved task comes last on its orbit.
 * @param {Task[]} tasks in their order
 * @param {ReadonlyMap<string, Orbit | null>} moves by task, the latest last
 */
export function after(tasks, moves) {
  const stay = tasks.filter((task) => !moves.has(task.id))
  const moved = [...moves].flatMap(([id, orbit]) => {
    const task = tasks.find((one) => one.id === id)
    return task ? [{ ...task, orbit }] : []
  })
  const all = [...stay, ...moved]
  return [...ORBITS.map(([orbit]) => orbit), null].flatMap((orbit) => all.filter((task) => task.orbit === orbit))
}

/**
 * Each member's first task: the first in this order with an open row of theirs.
 * @param {Task[]} tasks
 * @returns {Map<string, Task>}
 */
export function firstTasks(tasks) {
  const first = new Map()
  for (const task of tasks) {
    for (const owner of task.rows.flatMap((row) => row.owners)) if (!first.has(owner)) first.set(owner, task)
  }
  return first
}
