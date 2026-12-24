// Since when the owner has not read what happened. Only this browser keeps it.

const KEY = 'visit'
/** Away for less than this, the visit goes on. */
const BREAK_MS = 10 * 60_000

/**
 * @typedef {{ since?: string, left?: string, read?: string }} Visit since: from when on this visit tells what happened;
 *   left: when the page was last left; read: up to when the owner has read it in this visit
 */

/** @returns {Visit} */
function kept() {
  try {
    const { since, left, read } = JSON.parse(localStorage.getItem(KEY) ?? '{}')
    return { since: real(since), left: real(left), read: real(read) }
  } catch {
    return {}
  }
}

/** @param {unknown} at */
const real = (at) => (typeof at === 'string' && Date.parse(at) ? at : undefined)

/** @param {Visit} visit */
function keep(visit) {
  try {
    localStorage.setItem(KEY, JSON.stringify(visit))
  } catch {
    // A browser that keeps nothing shows each visit as the first.
  }
}

/** The page is seen again: since when what happened is unread; none on the first visit. */
export function arrive(now = Date.now()) {
  const { since, left, read } = kept()
  if (!left || now - Date.parse(left) < BREAK_MS) return since
  // What was not read in a visit is left to the next one.
  const from = read ?? since ?? left
  keep({ since: from, left })
  return from
}

/** What happened up to a moment is on the screen. @param {string} read */
export function readTo(read) {
  keep({ ...kept(), read })
}

/** The page is out of sight. */
export function leave(now = Date.now()) {
  keep({ ...kept(), left: new Date(now).toISOString() })
}
