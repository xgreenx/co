// What the open card reads of its task alone.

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
  /** @type {AbortController | undefined} */
  let reads

  async function again() {
    if (!id) return
    reads?.abort()
    const { signal } = (reads = new AbortController())
    const answer = await ask(id, signal).catch(() => null)
    if (signal.aborted) return
    if (answer) came(answer)
    else lost()
  }

  return {
    /** Whether it is another task than before. @param {string} task */
    show(task) {
      if (task === id) return false
      id = task
      void again()
      return true
    },
    again: () => void again(),
    clear() {
      reads?.abort()
      id = undefined
    },
  }
}
