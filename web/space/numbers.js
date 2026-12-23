// Numbers that look thrown but are the same each time.

/** @param {number} seed @returns {() => number} from 0 to 1 */
export function numbers(seed) {
  let state = seed
  return () => {
    state = (state * 16807) % 2147483647
    return state / 2147483647
  }
}
