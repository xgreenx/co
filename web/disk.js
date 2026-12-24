// The disk: what can be deleted because it can be made again, one press that deletes it, and what became of it.

import { docker } from './docker.js'
import { el, moment, once, style } from './dom.js'

/** @import { DiskKind, DiskLook, DiskRun, DockerAsked, DockerWish, Freeing, Parts, Refused } from './answers.js' */

// The style comes with the script.
await style('disk.css')

/** Bytes as a disk's maker counts them. @param {number} bytes */
export function size(bytes) {
  const [unit, words] = bytes >= 1e9 ? [1e9, 'GB'] : [1e6, 'MB']
  const many = bytes / unit
  return `${many >= 10 ? Math.round(many) : Math.round(many * 10) / 10} ${words}`
}

/** What `kinds` hold together, as a most where less may come back. @param {DiskKind[]} kinds */
const held = (kinds) => `${kinds.some((one) => one.up_to) ? 'up to ' : ''}${size(kinds.reduce((all, { bytes }) => all + bytes, 0))}`

/**
 * A list behind one line.
 * @param {string} id
 * @param {string} words
 * @param {(string | Node)[][]} lines
 */
function behind(id, words, lines) {
  const head = el('summary', '', words)
  head.id = `${id}-head`
  const all = el('details', '', head, el('ul', '', ...lines.map((line) => el('li', '', ...line))))
  all.id = id
  return all
}

/** @param {DiskRun} run @param {DiskKind[]} kinds @param {boolean} runs */
function ran({ began, ended, free_before, free_after, went, stays, docker }, kinds, runs) {
  const gone = went.map(({ kind, bytes }) => {
    const known = kinds.find((one) => one.kind === kind)
    return `${known?.name ?? kind}, ${known?.up_to ? 'up to ' : ''}${size(bytes)}`
  })
  const free = free_after === null ? '' : ` Free space went from ${size(free_before)} to ${size(free_after)}.`
  const back = !docker ? '' : 'bytes' in docker ? ` Docker gave ${size(docker.bytes)} back to the Mac.` : ` Docker gave nothing back to the Mac: ${docker.nothing}.`
  return [
    el('h3', '', ended ? `Done, ${moment(ended)}` : runs ? `It deletes since ${moment(began)}` : `Cut off, begun ${moment(began)}`),
    el('p', '', `${gone.length ? `Gone: ${gone.join('; ')}.` : ended || !runs ? 'Nothing went.' : 'Nothing has gone yet.'}${back}${free}`),
    ...(stays.length
      ? [behind('disk-stayed', `${stays.length} stayed`, stays.map((one) => [el('strong', '', one.name), ` ${one.why}`]))]
      : []),
  ]
}

/**
 * @param {HTMLElement} place
 * @param {() => void} look measures the disk anew
 * @param {(marks: string[]) => Promise<Freeing | Refused>} press
 * @param {(wish: DockerWish['wish']) => Promise<DockerAsked | Refused>} wish
 */
export function disk(place, look, press, wish) {
  /** The answer that is drawn. @type {DiskLook | null | undefined} */
  let now
  /** What the owner ticked or unticked; every other kind stands as the answer has it. @type {Map<string, boolean>} */
  const ticks = new Map()
  let busy = false
  let note = ''

  const ticked = (/** @type {DiskKind} */ kind) => kind.things > 0 && (ticks.get(kind.kind) ?? kind.ticked)
  const chosen = () => now?.kinds.filter(ticked) ?? []
  const runs = () => !!now?.freeing

  /** @param {DiskKind} kind */
  function line(kind) {
    const box = el('input', '')
    box.type = 'checkbox'
    box.id = `disk-${kind.kind}`
    box.checked = ticked(kind)
    box.disabled = !kind.things || busy || runs()
    box.addEventListener('change', () => {
      ticks.set(kind.kind, box.checked)
      draw()
    })
    const label = el('label', '', box, el('strong', '', kind.name), el('span', '', kind.things ? held([kind]) : 'nothing to delete'))
    return el(
      'li',
      '',
      label,
      ...(kind.things ? [behind(`disk-goes-${kind.kind}`, `What goes: ${kind.things}`, kind.goes.map((one) => [one.name, ` ${size(one.bytes)}`]))] : []),
      ...(kind.stays.length
        ? [behind(`disk-stays-${kind.kind}`, `What stays: ${kind.stays.length}`, kind.stays.map((one) => [one.name, `: ${one.why}`]))]
        : []),
    )
  }

  async function free() {
    const kinds = chosen()
    busy = true
    note = ''
    draw()
    try {
      const answer = await press(kinds.map(({ mark }) => mark))
      if ('refused' in answer) note = `Nothing was deleted: ${answer.refused}`
    } catch {
      note = 'No answer came. It may have begun: look again before you press once more.'
    }
    busy = false
    draw()
  }

  /** @param {string} id @param {string} words @param {() => void} act @param {boolean} off */
  function button(id, words, act, off) {
    const made = el('button', id === 'free-disk' ? 'button advise' : 'button', words)
    made.type = 'button'
    made.id = id
    made.disabled = off
    made.addEventListener('keydown', once)
    made.addEventListener('click', ({ detail }) => detail < 2 && act())
    return made
  }

  const machine = docker(wish, button, () => draw())

  function drawn() {
    if (now === undefined) return [el('p', 'none quiet', 'Reading the disk…')]
    const again = button('look-again', 'Look again', look, busy || runs() || !!now?.looking)
    if (now === null) return [el('p', 'none quiet', 'The disk has no answer now.'), el('p', 'buttons', again)]
    const { looked_at, looking, failed, kinds, freeing, run, run_failed, docker_off, by_settings } = now
    const missed = failed && !looking ? [el('p', 'late', `The newest look came to nothing: ${failed}.`)] : []
    if (!looked_at) return looking ? [el('p', 'none quiet', 'Measuring the disk for the first time. That takes minutes.')] : [...(missed.length ? missed : [el('p', 'none quiet', 'Nobody has measured the disk yet.')]), el('p', 'buttons', again)]
    const all = chosen()
    return [
      el('h2', '', `${size(now.free)} free`),
      el('p', 'quiet', `Measured ${moment(looked_at)}${looking ? '; a new look is on its way and takes minutes' : ''}. All that goes can be made or fetched again, and nothing in use goes; the next build of each folder starts from nothing.`),
      ...missed,
      ...(freeing && run?.ended !== null ? [el('h3', '', `It deletes since ${moment(freeing)}`)] : []),
      ...(run && !(freeing && run.ended) ? ran(run, kinds, !!freeing) : []),
      ...(run_failed && !freeing ? [el('p', 'late', `The last run came to nothing: ${run_failed}.`)] : []),
      el('ul', '', ...kinds.map(line)),
      el('p', 'quiet', docker_off ? 'Docker gave no answer. Nobody knows what its containers use, so every folder stays.' : by_settings ? 'Docker is off. A folder that its containers can see once it is on stays, and so do its images.' : 'Docker then gives its unused space back to the Mac. Containers and volumes hold data and always stay.'),
      ...(all.length ? [el('p', '', `One press deletes ${all.map((one) => `${one.name.toLowerCase()} (${one.things})`).join(', ')}.`)] : []),
      el('p', 'buttons', button('free-disk', runs() || busy ? 'It runs' : all.length ? `Free ${held(all)}` : 'Choose something first', () => void free(), busy || runs() || !all.length), again),
      ...(note ? [el('p', 'late', note)] : []),
    ]
  }

  /** Keeps the open lists and the focus over a new drawing. */
  function draw() {
    const open = new Set([...place.querySelectorAll('details[open]')].map(({ id }) => id))
    const focus = place.contains(document.activeElement) ? document.activeElement?.id : undefined
    place.replaceChildren(...drawn(), ...(now?.docker ? machine(now.docker) : []))
    for (const one of place.querySelectorAll('details')) one.open = open.has(one.id)
    if (focus) document.getElementById(focus)?.focus({ preventScroll: true })
  }

  draw()
  return {
    /** @param {Parts} parts */
    update({ disk }) {
      if (disk === now) return
      now = disk
      if (!disk) note = ''
      draw()
    },
  }
}
