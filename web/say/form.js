// The one dialog of all forms: its fields, then the sentence that goes out, then what became of it.

import { el } from '../dom.js'
import { inSight } from './words.js'

/** @import { AskedWord, SaidWord, WordSent, Word } from '../answers.js' */

/** The most characters of one text. */
const LONGEST = 4_000

/** The words that can be taken back: the others have reached somebody by then. @type {Word['says'][]} */
const BACK = ['orbit', 'later']

/** A number that no other form has: the same form sent twice is written down once. */
const draw = () => Array.from(crypto.getRandomValues(new Uint8Array(16)), (byte) => byte.toString(16).padStart(2, '0')).join('')

/**
 * @typedef {object} Form
 * @property {string} title
 * @property {string} [note] what to know before it goes
 * @property {HTMLElement[]} [fields] none where the form alone says it all
 * @property {() => Word | null} make the word of the fields as they stand; null while something is missing
 * @property {boolean} [waits] it is about something that waits on the owner
 * @property {() => void} [said] runs once it is written down
 */

/**
 * @param {(word: Word) => Promise<AskedWord>} ask the sentence of a word
 * @param {(sent: WordSent) => Promise<SaidWord>} send
 */
export function form(ask, send) {
  const dialog = el('dialog', 'ask again all say')
  dialog.setAttribute('aria-labelledby', 'say-title')
  dialog.addEventListener('close', () => dialog.replaceChildren())
  document.body.append(dialog)

  /** The second of two quick presses would fall on what stands here by then. @param {string} words @param {() => void} press */
  function button(words, press, advise = false) {
    const made = el('button', advise ? 'button advise' : 'button', words)
    made.type = 'button'
    made.addEventListener('click', ({ detail }) => detail < 2 && press())
    return made
  }

  return open

  /** @param {Form} asked */
  function open({ title, note, fields = [], make, waits = false, said }) {
    dialog.classList.toggle('calm', !waits)
    const head = el('h2', '', title)
    head.id = 'say-title'
    const about = note ? [el('p', 'quiet', note)] : []
    const told = el('p', 'changed')
    told.setAttribute('role', 'status')
    const inputs = el('fieldset', '', ...fields)
    inputs.ariaLabel = title
    const further = button('Send', () => void read(), true)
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
      further.disabled = !word || long > LONGEST
      told.textContent = long > LONGEST ? `${long} characters are too many: ${LONGEST} at most.` : ''
    }

    /** The fields, with why the last one did not go. */
    function edit(why = '') {
      inputs.disabled = false
      check()
      if (why) told.textContent = why
      show(...(fields.length ? [inputs, typed] : []), told, el('div', 'buttons', button('Not now', close), further))
      inputs.querySelector('textarea')?.focus()
    }

    /** Asks for the sentence, and shows it before it goes. */
    async function read() {
      const word = make()
      if (!word) return
      inputs.disabled = further.disabled = true
      told.textContent = 'Reading the sentence\u2026'
      const answer = await ask(word).catch(() => null)
      if (!answer) return edit('No answer came. Nothing went out.')
      if ('refused' in answer) return edit(answer.refused)
      confirm({ form: draw(), word, mark: answer.ask.mark }, answer.ask.sentence)
    }

    /** @param {WordSent} sent @param {string} sentence */
    function confirm(sent, sentence) {
      const yes = button('Yes, send it', () => void go(), true)
      const back = fields.length ? button('Change it', () => edit()) : button('No', close)
      const state = el('p', 'changed')
      state.setAttribute('role', 'status')
      show(el('small', '', 'This goes out:'), el('p', 'goes', ...inSight(sentence)), state, el('div', 'buttons', back, yes))
      back.focus()

      async function go() {
        yes.disabled = back.disabled = true
        state.textContent = 'Sent. Waiting for the answer\u2026'
        const answer = await send(sent).catch(() => null)
        if (!answer) {
          // It may be written down already, so it goes again as it was, or not at all.
          yes.disabled = false
          yes.textContent = 'Send it again'
          back.replaceWith(button('Close', close))
          state.textContent = 'No answer came. Sent again, it still counts once.'
          return
        }
        if ('refused' in answer) return edit(answer.refused)
        said?.()
        const end = button('Close', close)
        const { id: word, sentence } = answer.said
        const undo = () => open({ title: 'Take it back?', make: () => ({ says: 'undo', word }) })
        const undone = BACK.includes(sent.word.says) ? [button('Take it back', undo)] : []
        show(el('p', 'goes', ...inSight(sentence)), el('p', 'quiet', `Written down as ${word}.`), el('div', 'buttons', ...undone, end))
        end.focus()
      }
    }

    inputs.addEventListener('input', check)
    dialog.replaceChildren(head)
    if (!dialog.open) dialog.showModal()
    edit()
    if (!fields.length) void read()
  }
}
