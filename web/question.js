// The second question before a press.

import { el, once } from './dom.js'

export function question() {
  const dialog = el('dialog', 'ask again')
  dialog.ariaLabel = 'Second question'
  dialog.addEventListener('close', () => dialog.replaceChildren())
  dialog.addEventListener('keydown', once)
  let holds = () => true
  document.body.append(dialog)

  return {
    /** Closes when what it asks about is no longer what was read. */
    check() {
      if (dialog.open && !holds()) dialog.close()
    },
    /**
     * Beside a button it opens on the side with more room and never over it. The second of two quick presses answers
     * nothing.
     * @param {{ words: string, yes: string, body?: HTMLElement[], beside?: HTMLElement, holds: () => boolean }} asked
     *   holds: whether what it asks about still stands as it was read
     * @param {() => void} go
     */
    ask({ words, yes, body = [], beside, ...asked }, go) {
      holds = asked.holds
      const no = el('button', 'button', 'No')
      const on = el('button', 'button advise', yes)
      no.type = on.type = 'button'
      no.autofocus = true
      no.addEventListener('click', () => dialog.close())
      on.addEventListener('click', ({ detail }) => {
        if (detail > 1) return
        dialog.close()
        go()
      })
      dialog.replaceChildren(el('h2', '', words), ...body, el('div', 'buttons', no, on))
      dialog.classList.toggle('all', !beside)
      if (beside) {
        const { top, bottom } = beside.getBoundingClientRect()
        const below = innerHeight - bottom
        dialog.classList.toggle('below', below > top)
        dialog.style.setProperty('--room', `${Math.max(top, below)}px`)
      }
      dialog.showModal()
      dialog.scrollTop = 0
    },
  }
}
