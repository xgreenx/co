// The disk: what can be deleted because it can be made again, one press that deletes it, and what became of it.

import { el, moment, once } from './dom.js'

/** @import { DiskKind, DiskLook, DiskRun, FreeDisk, Parts, Refused } from './answers.js' */
/** @import { question } from './question.js' */

/** Bytes as a disk's maker counts them. @param {number} bytes */
export function size(bytes) {
  const [unit, words] = bytes >= 1e9 ? [1e9, 'GB'] : [1e6, 'MB']
  const many = bytes / unit
  return `${many >= 10 ? Math.round(many) : Math.round(many * 10) / 10} ${words}`
}

/** @param {{ bytes: number }[]} parts */
const sum = (parts) => parts.reduce((all, { bytes }) => all + bytes, 0)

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

/** @param {DiskRun} run @param {DiskKind[]} kinds */
function ran({ began, ended, free_before, free_after, went, stays }, kinds) {
  const name = (/** @type {string} */ kind) => kinds.find((one) => one.kind === kind)?.name ?? kind
  const free = free_after === null ? '' : ` Free space went from ${size(free_before)} to ${size(free_after)}.`
  return [
    el('h3', '', ended ? `Done, ${moment(ended)}` : `It deletes since ${moment(began)}`),
    el('p', '', `${went.length ? `Gone: ${went.map((one) => `${name(one.kind)}, ${size(one.bytes)}`).join('; ')}.` : ended ? 'Nothing went.' : 'Nothing has gone yet.'}${free}`),
    ...(stays.length
      ? [behind('disk-stayed', `${stays.length} stayed`, stays.map((one) => [el('strong', '', one.name), ` ${one.why}`]))]
      : []),
  ]
}

/**
 * @param {HTMLElement} place
 * @param {() => void} look measures the disk anew
 * @param {(kinds: FreeDisk['kinds']) => Promise<DiskLook | Refused>} press
 * @param {ReturnType<typeof question>} second
 */
export function disk(place, look, press, second) {
  /** The answer that is drawn. @type {DiskLook | null | undefined} */
  let now
  /** What the owner ticked or unticked; every other kind stands as the answer has it. @type {Map<string, boolean>} */
  const ticks = new Map()
  let busy = false
  let note = ''

  const ticked = (/** @type {DiskKind} */ kind) => kind.things > 0 && (ticks.get(kind.kind) ?? kind.ticked)
  const chosen = () => now?.kinds.filter(ticked) ?? []
  const runs = () => !!now?.run && !now.run.ended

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
    const label = el('label', '', box, el('strong', '', kind.name), el('span', '', kind.things ? size(kind.bytes) : 'nothing to delete'))
    return el(
      'li',
      '',
      label,
      ...(kind.things ? [behind(`disk-goes-${kind.kind}`, `What goes: ${kind.things}`, kind.goes.map((one) => [one.name, ` ${size(one.bytes)}`]))] : []),
      ...(kind.stays.length
        ? [behind(`disk-stays-${kind.kind}`, `What stays: ${kind.stays.length}`, kind.stays.map((one) => [one.name, ` ${size(one.bytes)}: ${one.why}`]))]
        : []),
    )
  }

  async function free() {
    const kinds = chosen()
    busy = true
    note = ''
    draw()
    try {
      const answer = await press(kinds.map(({ kind, mark }) => ({ kind, mark })))
      if ('refused' in answer) note = `Nothing was deleted: ${answer.refused}`
    } catch {
      note = 'No answer came. It may have begun: look again before you press once more.'
    }
    busy = false
    draw()
  }

  function ask() {
    const kinds = chosen()
    const things = kinds.reduce((all, one) => all + one.things, 0)
    const holds = () =>
      !busy && !runs() && chosen().length === kinds.length && kinds.every((one) => now?.kinds.some(({ kind, mark }) => kind === one.kind && mark === one.mark))
    second.ask(
      {
        words: `Delete ${things} ${things === 1 ? 'thing' : 'things'}, ${size(sum(kinds))}?`,
        yes: 'Yes: delete',
        body: [
          el('ul', '', ...kinds.map((one) => el('li', '', `${one.name}, ${size(one.bytes)}`))),
          el('p', '', 'All of it can be made or fetched again; the next build of each folder starts from nothing.'),
        ],
        beside: /** @type {HTMLElement} */ (document.getElementById('free-disk')),
        holds,
      },
      () => void free(),
    )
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

  function drawn() {
    if (now === undefined) return [el('p', 'none quiet', 'Reading the disk…')]
    const again = button('look-again', 'Look again', look, busy || runs() || !!now?.looking)
    if (now === null) return [el('p', 'none quiet', 'The disk has no answer now.'), el('p', 'buttons', again)]
    const { looked_at, looking, kinds, run, docker_off } = now
    if (!looked_at) return looking ? [el('p', 'none quiet', 'Measuring the disk for the first time. That takes minutes.')] : [el('p', 'none quiet', 'Nobody has measured the disk yet.'), el('p', 'buttons', again)]
    const mac = kinds.filter((one) => one.frees === 'mac')
    const docker = kinds.filter((one) => one.frees === 'docker')
    const all = chosen()
    const [here, there] = ['mac', 'docker'].map((where) => sum(all.filter((one) => one.frees === where)))
    const words = [...(here ? [size(here)] : []), ...(there ? [`${size(there)} of Docker’s`] : [])].join(' and ')
    return [
      el('h2', '', `${size(now.free)} free`),
      el('p', 'quiet', `Measured ${moment(looked_at)}${looking ? '; a new look is on its way and takes minutes' : ''}. Only what can be made or fetched again stands here, and nothing that is in use goes.`),
      ...(run ? ran(run, kinds) : []),
      el('ul', '', ...mac.map(line)),
      el('h3', '', 'Inside Docker’s own disk'),
      el('p', 'quiet', docker_off ? 'Docker is off, so nobody can say what lies there.' : 'This gives room to Docker, not to the Mac. Containers and volumes hold data and always stay.'),
      ...(docker.length ? [el('ul', '', ...docker.map(line))] : []),
      el('p', 'buttons', button('free-disk', runs() || busy ? 'It runs' : words ? `Free ${words}` : 'Choose something first', ask, busy || runs() || !all.length), again),
      ...(note ? [el('p', 'late', note)] : []),
    ]
  }

  /** Keeps the open lists and the focus over a new drawing. */
  function draw() {
    const open = new Set([...place.querySelectorAll('details[open]')].map(({ id }) => id))
    const focus = place.contains(document.activeElement) ? document.activeElement?.id : undefined
    place.replaceChildren(...drawn())
    for (const one of place.querySelectorAll('details')) one.open = open.has(one.id)
    if (focus) document.getElementById(focus)?.focus({ preventScroll: true })
    second.check()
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
