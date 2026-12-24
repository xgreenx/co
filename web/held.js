// What the open card reads of its task alone.

import { reading } from './source.js'

/**
 * The answer about one task. It stays when a later one does not come.
 * @template T
 * @param {(task: string, signal: AbortSignal) => Promise<T>} ask
 * @param {(answer: T) => void} came
 * @param {() => void} [lost] hears that an answer did not come
 */
export function held(ask, came, lost = () => {}) {
  /** @type {string | undefined} */
  let id
  const reads = reading((signal) => ask(/** @type {string} */ (id), signal), came, lost)

  return {
    /** Whether it is another task than before. @param {string} task */
    show(task) {
      if (task === id) return false
      reads.stop()
      id = task
      reads.again()
      return true
    },
    again: () => void (id && reads.again()),
    clear() {
      reads.stop()
      id = undefined
    },
  }
}
