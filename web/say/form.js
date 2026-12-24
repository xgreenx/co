// The one dialog of all forms: its fields, where it has some, then the sentence that was written down.

import { el, once } from '../dom.js'
import { inSight } from './words.js'

/** @import { Picked, Word } from '../answers.js' */
/** @import { sending, Went } from './sending.js' */

/** The most characters of one text. */
const LONGEST = 4_000
const SENDING = 'Sent. Waiting for the answer\u2026'

/**
 * @typedef {object} Form
 * @property {string} title
 * @property {string} [note] what to know of it
 * @property {HTMLElement[]} [fields] none where the form alone says it all
 * @property {() => Word | null} make the word of the fields as they stand; null while something is missing
 * @property {() => Picked[]} [files] what goes with the word
 * @property {HTMLElement} [tools] what fills the fields, beside the buttons
 * @property {boolean} [waits] it is about something that waits on the owner
 * @property {() => void} [said] runs once it is written down
 * @property {{ words: string, make: () => Word | null, said: () => void }} [other] another way to send the same fields, which always says what was written down
 * @property {boolean} [brief] closes once it is written down: the place it was opened from says so
 */

/** @param {ReturnType<typeof sending>} send */
export function form(send) {
  const dialog = el('dialog', 'ask again say')
  dialog.setAttribute('aria-labelledby', 'say-title')
  dialog.addEventListener('close', () => dialog.replaceChildren())
  document.body.append(dialog)
  const sight = window.visualViewport
  // In Safari a phone's keyboard covers the window's end and changes neither its size nor `dvh`.
  const fit = () => {
    if (!sight || sight.scale > 1.01) return
    dialog.style.setProperty('--from', `${sight.offsetTop}px`)
    dialog.style.setProperty('--high', `${sight.height}px`)
  }
  for (const change of ['resize', 'scroll']) sight?.addEventListener(change, fit)
  fit()

  /** The second of two quick presses, or a key held down, would fall on what stands here by then. @param {string} words @param {() => void} press */
  function button(words, press, advise = false) {
    const made = el('button', advise ? 'button advise' : 'button', words)
    made.type = 'button'
    made.addEventListener('keydown', once)
    made.addEventListener('click', ({ detail }) => detail < 2 && press())
    return made
  }

  return open

  /** Opens a form with fields; one without them goes out at once. @param {Form} asked */
  function open({ title, note, fields = [], make, files = () => [], tools, waits = false, said, brief = false, other }) {
    dialog.classList.toggle('calm', !waits)
    const head = el('h2', '', title)
    head.id = 'say-title'
    const about = note ? [el('p', 'quiet', note)] : []
    const told = el('p', 'changed')
    told.setAttribute('role', 'status')
    const inputs = el('fieldset', '', ...fields)
    inputs.ariaLabel = title
    const first = { make, said, brief }
    const further = button('Send', () => void go(first), true)
    const aside = other && button(other.words, () => void go({ ...other, brief: false }))
    const senders = aside ? [aside, further] : [further]
    const close = () => dialog.close()

    /** Shows one step. The owner may have closed the form, or opened another, before an answer. @param {...HTMLElement} step */
    function show(...step) {
      if (dialog.open && head.isConnected) dialog.replaceChildren(head, ...about, ...step)
    }

    /** What is typed, with a mark at each character that shows nothing itself. */
    const typed = el('p', 'goes')
    function check() {
      const word = make()
      const text = word && 'text' in word ? word.text : ''
      const long = [...text].length
      const seen = inSight(text)
      typed.hidden = seen.length < 2
      typed.replaceChildren(...(typed.hidden ? [] : seen))
      for (const sender of senders) sender.disabled = !word || long > LONGEST
      told.textContent = long > LONGEST ? `${long} characters are too many: ${LONGEST} at most.` : ''
    }

    /** The fields, with why the last one did not go. */
    function edit(why = '') {
      inputs.disabled = false
      check()
      if (why) told.textContent = why
      show(inputs, typed, told, el('div', tools ? 'buttons line' : 'buttons', ...(tools ? [tools] : []), button('Not now', close), ...senders))
      inputs.querySelector('textarea')?.focus()
    }

    /** One line, with what can be done about it. @param {string} words @param {...HTMLButtonElement} buttons */
    function tell(words, ...buttons) {
      told.textContent = words
      show(told, ...(buttons.length ? [el('div', 'buttons', ...buttons)] : []))
      buttons[0]?.focus()
    }

    /** Says why nothing went out. @param {string} why */
    const stays = (why) => (fields.length ? edit(why) : tell(why, button('Close', close), button('Try again', () => void go(first), true)))

    /** @param {Pick<Form, 'make' | 'said' | 'brief'>} way */
    async function go(way) {
      const word = way.make()
      if (!word) return
      inputs.disabled = true
      for (const sender of senders) sender.disabled = true
      if (fields.length) told.textContent = SENDING
      else tell(SENDING)
      went(await send(word, files()), way)
    }

    /** @param {Went} answer @param {Pick<Form, 'make' | 'said' | 'brief'>} way */
    function went(answer, way) {
      if ('again' in answer) {
        const again = button('Send it again', () => {
          tell(SENDING)
          void answer.again().then((next) => went(next, way))
        }, true)
        return tell('No answer came. Sent again, it still counts once.', button('Close', close), again)
      }
      if ('refused' in answer) return stays(answer.refused)
      // Another form may stand there by now.
      if (way.brief && head.isConnected) dialog.close()
      way.said?.()
      if (way.brief) return
      const end = button('Close', close)
      const { id: word, sentence, undoable } = answer.said
      const undo = () => open({ title: 'Take it back', make: () => ({ says: 'undo', word }) })
      const undone = undoable ? [button('Take it back', undo)] : []
      show(el('p', 'goes', ...inSight(sentence)), el('p', 'quiet', `Written down as ${word}.`), el('div', 'buttons', ...undone, end))
      end.focus()
    }

    inputs.addEventListener('input', check)
    dialog.replaceChildren(head)
    if (!dialog.open) dialog.showModal()
    if (fields.length) edit()
    else void go(first)
  }
}
