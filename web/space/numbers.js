// Numbers that look thrown but are the same each time.

/** @param {number} seed @returns {() => number} from 0 to 1 */
export function numbers(seed) {
  let state = seed
  return () => {
    state = (state * 16807) % 2147483647
    return state / 2147483647
  }
}

/** A number that follows from an id, so what it stands for keeps its place on every device. @param {string} id */
export const seed = (id) => [...id].reduce((sum, letter) => (sum * 31 + letter.charCodeAt(0)) % 2147483629, 7) + 1
