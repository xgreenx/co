// When the owner was last here. Only this browser keeps it.

const KEY = 'visit'
/** Away for less than this, the visit goes on. */
const BREAK_MS = 10 * 60_000

/** @typedef {{ since?: string, left?: string }} Visit since: the end of the visit before this one; left: when the page was last left */

/** @returns {Visit} */
function kept() {
  try {
    const { since, left } = JSON.parse(localStorage.getItem(KEY) ?? '{}')
    return { since: real(since), left: real(left) }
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

/** The page is seen again: the end of the visit before this one; none on the first. */
export function arrive(now = Date.now()) {
  const { since, left } = kept()
  const from = left && now - Date.parse(left) >= BREAK_MS ? left : since
  keep({ since: from, left })
  return from
}

/** The page is out of sight. */
export function leave(now = Date.now()) {
  keep({ ...kept(), left: new Date(now).toISOString() })
}
