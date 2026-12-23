// Since when the owner has not read what happened. Only this browser keeps it.

const KEY = 'visit'
/** Away for less than this, the visit goes on. */
const BREAK_MS = 10 * 60_000

/**
 * @typedef {{ since?: string, left?: string, read?: boolean }} Visit since: the end of the last visit in which the owner
 *   read what happened, or of the first one; left: when the page was last left; read: whether this visit is one with that
 */

/** @returns {Visit} */
function kept() {
  try {
    const { since, left, read } = JSON.parse(localStorage.getItem(KEY) ?? '{}')
    return { since: real(since), left: real(left), read: read === true }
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
  // A visit that read nothing of it leaves it all to the next.
  const from = read || !since ? left : since
  keep({ since: from, left, read: false })
  return from
}

/** What happened is on the screen. */
export function reads() {
  keep({ ...kept(), read: true })
}

/** The page is out of sight. */
export function leave(now = Date.now()) {
  keep({ ...kept(), left: new Date(now).toISOString() })
}
