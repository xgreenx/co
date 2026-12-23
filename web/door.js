// The page of a browser that is not let in: it asks for a code, shows it, and opens the page once the code was typed.

import { clock, el } from './dom.js'

/** @import { AtDoor } from './answers.js' */

/** Nothing tells a browser outside that it was let in, so it asks this often while its code lasts. */
const AGAIN_MS = 3_000
/** The daemon answers at once. */
const ANSWER_MS = 20_000
/** Where the code and the pass it came with stay while this tab is open: a reload shows the same code. */
const KNOCK = 'knock'
/** Where the pass stays that goes with each press. */
const PRESS = 'press'

const place = /** @type {HTMLElement} */ (document.getElementById('door'))

/**
 * Sends one step to the door; none where nobody answers.
 * @param {'knock' | 'enter'} step
 * @param {string} [pass]
 * @returns {Promise<AtDoor | null>}
 */
async function send(step, pass) {
  const body = pass === undefined ? '' : JSON.stringify(pass)
  const signal = AbortSignal.timeout(ANSWER_MS)
  const answer = await fetch(`/door/${step}`, { method: 'POST', body, signal }).catch(() => null)
  return answer?.ok ? answer.json().catch(() => null) : null
}

/** @param {string} title @param {string} words @param {string} ask what the button says */
function offer(title, words, ask) {
  const button = el('button', 'button advise', ask)
  button.type = 'button'
  button.addEventListener('click', () => {
    button.disabled = true
    void knock()
  })
  place.replaceChildren(el('h1', '', title), el('p', 'quiet', words), button)
}

async function knock() {
  const at = await send('knock')
  if (at?.is === 'code') {
    sessionStorage.setItem(KNOCK, JSON.stringify(at))
    return wait(at)
  }
  if (at?.is === 'driven') {
    return place.replaceChildren(
      el('h1', '', 'This browser gets no code'),
      el('p', 'quiet', 'The members of the company work in Chrome. Open this page in Safari, Firefox, Brave, Edge or Opera.'),
    )
  }
  offer('No answer now', 'Nothing was asked for yet.', 'Ask again')
}

/** Shows the code until somebody typed it, or until it has run out. @param {Extract<AtDoor, { is: 'code' }>} knocked */
async function wait({ code, pass, until }) {
  place.replaceChildren(
    el('h1', '', 'Type this code to your manager'),
    el('p', 'code', code),
    el('p', 'quiet', `By hand, in your own chat with them, until ${clock(new Date(until))}: a pasted code does not count. This page then opens by itself.`),
  )
  for (;;) {
    const at = await send('enter', pass)
    if (at?.is === 'in') {
      localStorage.setItem(PRESS, at.press)
      sessionStorage.removeItem(KNOCK)
      // Where the page stood at `/`, its place in the address stays.
      return location.pathname === '/' ? location.reload() : location.replace('/')
    }
    if (at?.is === 'gone') {
      sessionStorage.removeItem(KNOCK)
      return offer('The code has run out', 'Nobody let this browser in with it.', 'Ask for another code')
    }
    await new Promise((again) => setTimeout(again, AGAIN_MS))
  }
}

const held = sessionStorage.getItem(KNOCK)
if (held) void wait(JSON.parse(held))
else offer('This browser is not let in', 'It asks for a code, and you type that code to your manager.', 'Ask for a code')
