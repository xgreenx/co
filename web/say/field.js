// A field to type in, with files beside the text: pasted, dropped or picked.

import { el, once, style } from '../dom.js'
import { size } from '../files.js'
import { keep } from '../source.js'
import { svg } from '../svg.js'
import { inSight } from './words.js'

/** @import { Picked } from '../answers.js' */

// The style comes with the script.
await style('say/field.css')

/** The most files that go with one text, and the most bytes of one. */
const MOST = 10
const LARGEST = 50 * 1024 * 1024
/** The most points of a picture that is drawn anew: an iPhone draws no larger one. */
const DRAWN = 16_000_000
const SHOWS = /^image\/(png|jpeg|webp|gif)$/
/** The picture format of an iPhone, which Safari alone can read. */
const HEIC = /\.hei[cf]$/i
const CLIP = 'm8 12.5 6.3-6.3a2.6 2.6 0 0 1 3.7 3.7l-8 8a4.4 4.4 0 0 1-6.2-6.2l7.7-7.7'

/** The fields that stand on the page, by their place. @type {WeakMap<Element, (files: File[]) => void>} */
const fields = new WeakMap()

/** Files dropped anywhere on a form or a talk go to its field; dropped elsewhere they would replace the page. @param {DragEvent} event */
function drop(event) {
  const { dataTransfer, target } = event
  if (!dataTransfer?.types.includes('Files')) return
  event.preventDefault()
  const place = target instanceof Element && target.closest('dialog, .talk')?.querySelector('.field')
  const add = place ? fields.get(place) : undefined
  if (event.type === 'drop') add?.([...dataTransfer.files])
  else dataTransfer.dropEffect = add ? 'copy' : 'none'
}

/** The picture as every browser shows it; any other file as it is. @param {File} file */
async function readable(file) {
  if (!/^image\/hei[cf]$/.test(file.type) && !HEIC.test(file.name)) return file
  const picture = await createImageBitmap(file).catch(() => null)
  if (!picture) return file
  const { width, height } = picture
  const scale = Math.min(1, Math.sqrt(DRAWN / (width * height)))
  const canvas = el('canvas', '')
  canvas.width = Math.floor(width * scale)
  canvas.height = Math.floor(height * scale)
  canvas.getContext('2d')?.drawImage(picture, 0, 0, canvas.width, canvas.height)
  picture.close()
  /** @type {Blob | null} */
  const drawn = await new Promise((done) => canvas.toBlob(done, 'image/jpeg', 0.9))
  return drawn ? new File([drawn], `${file.name.replace(HEIC, '')}.jpg`, { type: 'image/jpeg' }) : file
}

/** The last file on its way: the server takes two at once, from every page together. @type {Promise<void>} */
let last = Promise.resolve()

/** A file as it stands here: `sum` once it has arrived, `why` when it has not. @typedef {{ file: File, sum?: string, why?: string, stop: AbortController, place: HTMLElement }} Held */

/**
 * Its place tells of each change with an `input` event, as its text does.
 * @param {string} words what it is for
 */
export function field(words) {
  // The same listener is added once, however many fields there are.
  document.addEventListener('dragover', drop)
  document.addEventListener('drop', drop)
  const text = el('textarea', '')
  text.rows = 4
  const told = el('p', 'changed')
  told.role = 'status'
  const list = el('ul', '')
  const picker = el('input', '')
  picker.type = 'file'
  picker.multiple = picker.hidden = true
  const more = button(svg('svg', { viewBox: '0 0 24 24', 'aria-hidden': 'true' }, svg('path', { d: CLIP })), () => {
    if (!text.matches(':disabled')) picker.click()
  })
  more.ariaLabel = more.title = 'Add files'
  const place = el('div', 'field', el('label', '', el('span', 'quiet', words), text), list, told)
  /** @type {Held[]} */
  let held = []

  /** @param {string | Node} shown @param {() => void} press */
  function button(shown, press) {
    const made = el('button', 'button', shown)
    made.type = 'button'
    made.addEventListener('keydown', once)
    made.addEventListener('click', press)
    return made
  }

  function changed() {
    list.hidden = !held.length
    more.disabled = held.length >= MOST
    place.dispatchEvent(new Event('input', { bubbles: true }))
  }

  /** @param {Held} one */
  function out(one) {
    one.stop.abort()
    one.place.remove()
    held = held.filter((other) => other !== one)
    told.textContent = ''
    changed()
    more.focus()
  }

  /** @param {Held} one */
  function draw(one) {
    const { file, sum, why, place } = one
    const again = why ? [button('Try again', () => send(one))] : []
    const gone = button('\u00d7', () => out(one))
    gone.ariaLabel = `Take out ${file.name}`
    gone.classList.add('gone')
    const small = place.querySelector('img')
    place.className = why ? 'stuck' : sum ? '' : 'sent'
    place.replaceChildren(
      ...(small ? [small] : []),
      el('p', '', el('span', 'name', ...inSight(file.name)), el('small', '', why ?? (sum ? size(file.size) : 'On its way\u2026')), ...again),
      gone,
    )
  }

  /** Shows it small, where it is a picture. @param {Held} one */
  function shows({ file, place }) {
    if (!SHOWS.test(file.type)) return
    const small = el('img', '')
    small.alt = ''
    small.src = URL.createObjectURL(file)
    const free = () => URL.revokeObjectURL(small.src)
    small.addEventListener('load', free)
    small.addEventListener('error', () => (free(), small.remove()))
    place.prepend(small)
  }

  /** @param {Held} one */
  function send(one) {
    delete one.why
    draw(one)
    changed()
    last = last.then(async () => {
      const { signal } = one.stop
      if (signal.aborted) return
      const answer = await keep(one.file, signal).catch(() => ({ refused: 'It did not arrive.' }))
      if (signal.aborted) return
      if ('refused' in answer) one.why = answer.refused
      else one.sum = answer.sum
      draw(one)
      changed()
    })
  }

  /** @param {File} file */
  async function take(file) {
    /** @type {Held} */
    const one = { file, stop: new AbortController(), place: el('li', '') }
    held.push(one)
    draw(one)
    list.append(one.place)
    one.place.scrollIntoView({ block: 'nearest', inline: 'end' })
    changed()
    one.file = await readable(file)
    if (one.stop.signal.aborted) return
    shows(one)
    send(one)
  }

  /** @param {File[]} files */
  function add(files) {
    // A form on its way takes nothing more.
    if (text.matches(':disabled')) return
    told.textContent = ''
    for (const file of files) {
      if (held.length >= MOST) return told.append(`${MOST} files at most go with one text.`)
      if (!file.size) told.append(...inSight(file.name), ' is empty. ')
      else if (file.size > LARGEST) told.append(...inSight(file.name), ` has ${size(file.size)}: 50 MB at most. `)
      else void take(file)
    }
  }
  fields.set(place, add)
  picker.addEventListener('change', () => {
    add([...(picker.files ?? [])])
    picker.value = ''
  })
  text.addEventListener('paste', (event) => {
    const files = event.clipboardData?.files ?? []
    const types = event.clipboardData?.types ?? []
    // A piece of a table or a document comes as text and as its picture: the text is meant.
    if (!files.length || (types.includes('text/plain') && types.includes('text/html'))) return
    event.preventDefault()
    add([...files])
  })
  list.hidden = true

  return {
    place,
    /** What puts something into it, for the row of its form's buttons. */
    tools: el('div', 'tools', more, picker),
    text: () => text.value.trim(),
    /** @returns {Picked[]} */
    files: () => held.flatMap(({ sum, file: { name } }) => (sum ? [{ sum, name }] : [])),
    /** Whether something can go out, all of it. */
    ready: () => held.every(({ sum }) => sum) && (held.length > 0 || text.value.trim() !== ''),
    focus: () => text.focus(),
    /** @param {number} rows */
    rows: (rows) => void (text.rows = rows),
    clear() {
      for (const { stop } of held) stop.abort()
      held = []
      list.replaceChildren()
      text.value = told.textContent = ''
      changed()
    },
  }
}
