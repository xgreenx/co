// The version of each image on testnet and on mainnet, side by side.

import { clock, day, el, linked, moment, style, swap } from './dom.js'

/** @import { Image, Parts } from './answers.js' */

// The style comes with the script.
await style('versions.css')

/**
 * What the two pins say together; nothing when they are the same.
 * @param {Image} image
 */
function gap({ state, releases }) {
  switch (state) {
    case 'same':
      return ''
    case 'testnet_ahead':
      return `testnet is ahead${releases.length ? ` by ${releases.length} ${releases.length === 1 ? 'release' : 'releases'}` : ''}`
    case 'mainnet_ahead':
      return 'mainnet is ahead'
    case 'testnet_only':
      return 'not on mainnet'
    case 'digest':
      return 'one version, two builds'
    case 'older':
      return 'an older one is pinned beside it'
    case 'unparsed':
      return 'a tag that is no version'
  }
}

/** Whether the two pins are known to differ. @param {Image} image */
const apart = ({ state }) => state !== 'same' && state !== 'unparsed'

/** @param {Image[]} images */
function sum(images) {
  if (!images.length) return 'No image is shown'
  const differ = images.filter(apart).length
  const unknown = images.filter(({ state }) => state === 'unparsed').length
  return [
    differ ? `${differ} of the ${images.length} shown differ` : `${images.length - unknown} shown ${images.length - unknown === 1 ? 'is' : 'are'} the same`,
    ...(unknown ? [`${unknown} not known`] : []),
  ].join(', ')
}

/** @param {Image} image */
function row(image) {
  const { name, testnet, mainnet, state, hold } = image
  const said = gap(image)
  const first = el('th', '', name, ...(said ? [el('small', 'quiet', said)] : []))
  first.scope = 'row'
  if (hold) {
    const why = [hold.reason, hold.owner].filter(Boolean).join(', ')
    first.append(
      el('small', 'quiet', `may stay so until ${day(hold.expires)}${why ? `: ${why}` : ''} `, ...linked(hold.pr ?? '')),
    )
  }
  const line = el('tr', apart(image) ? 'apart' : '', first)
  line.append(el('td', '', testnet ?? 'not known'), el('td', '', mainnet ?? (state === 'testnet_only' ? 'none' : 'not known')))
  return line
}

/** @param {HTMLElement} place */
export function versions(place) {
  return {
    /** @param {Parts} parts */
    update({ versions }) {
      if (!versions) {
        const words = versions === null ? 'The versions have no answer now.' : 'Reading the versions…'
        return swap(place, el('div', '', el('p', 'none quiet', words)))
      }
      const { report, failed } = versions
      const since = report ? ` These are from ${moment(report.at)}.` : ''
      const late = failed ? [el('p', 'late', `The versions could not be read.${since}`)] : []
      if (!report) return swap(place, el('div', '', ...late, el('p', 'none quiet', 'No report yet.')))
      const head = ['Image', 'Testnet', 'Mainnet'].map((words) => {
        const cell = el('th', 'quiet', words)
        cell.scope = 'col'
        return cell
      })
      swap(place, el('div', '',
        el('h2', '', sum(report.images)),
        ...late,
        el('table', '', el('thead', '', el('tr', '', ...head)), el('tbody', '', ...report.images.map(row))),
        el('p', 'quiet', `As of ${day(report.at)}, ${clock(new Date(report.at))}. `, ...linked(report.run)),
      ))
    },
  }
}
