// What the company calls its roles.

/** @type {Record<string, string>} */
let names = {}

/** Takes in what each role is called that has a name of its own, by its key. @param {Record<string, string>} said */
export const learn = (said) => {
  names = said
}

/** What people read for a role's key or a member's name: every answer and every word sent back keeps the key. @param {string} key */
export const nameOf = (key) => (Object.hasOwn(names, key) ? names[key] : key)

/** The heading of a role: its own name where it has one, else its title. @param {{ id: string, title: string }} role */
export const titleOf = ({ id, title }) => (Object.hasOwn(names, id) ? names[id] : title)
