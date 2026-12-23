// A line between two seats: bent towards the ring's middle, ending short of both balls.

import { svg } from './svg.js'

/** @typedef {{ x: number, y: number, r: number }} Ball */

/** How far inward a line bends at least. */
const LEAST_BOW = 60

/**
 * @param {Ball} from
 * @param {Ball} to
 * @param {{ x: number, y: number }} middle
 * @param {number} aside how far it passes beside the straight one, so that two kinds between two members stay apart
 */
function bend(from, to, middle, aside) {
  const [dx, dy] = [to.x - from.x, to.y - from.y]
  const long = Math.hypot(dx, dy) || 1
  const pull = Math.min(0.6, 0.22 + long / (4 * Math.max(middle.x, 1)))
  const x = (from.x + to.x) / 2
  const y = (from.y + to.y) / 2
  const inward = Math.hypot(middle.x - x, middle.y - y) || 1
  // Two who sit side by side get a bow that stands clear of their balls.
  const by = Math.max(pull, Math.min(0.9, LEAST_BOW / inward))
  return {
    x: x + (middle.x - x) * by - (dy / long) * aside,
    y: y + (middle.y - y) * by + (dx / long) * aside,
  }
}

/** The point beside a ball on its way to another point. @type {(ball: Ball, to: { x: number, y: number }, gap: number) => [number, number]} */
function beside(ball, to, gap) {
  const long = Math.hypot(to.x - ball.x, to.y - ball.y) || 1
  const by = (ball.r + gap) / long
  return [ball.x + (to.x - ball.x) * by, ball.y + (to.y - ball.y) * by]
}

/** @param {number[]} point */
const at = (point) => point.map((one) => one.toFixed(1)).join(' ')

/**
 * @param {Ball} from
 * @param {Ball} to
 * @param {{ x: number, y: number }} middle
 * @param {{ kind: string, width: number, aside?: number, arrow?: boolean }} look
 */
export function line(from, to, middle, { kind, width, aside = 0, arrow = false }) {
  const by = bend(from, to, middle, aside)
  const start = beside(from, by, 3)
  const end = beside(to, by, arrow ? 9 : 3)
  const d = `M${at(start)}Q${at([by.x, by.y])} ${at(end)}`
  const group = svg('g', { class: `line ${kind}` })
  // The glow is two wider strokes: a blur would be drawn anew with each change.
  if (arrow) group.append(svg('path', { d, 'stroke-width': width * 6, opacity: 0.09 }), svg('path', { d, 'stroke-width': width * 3, opacity: 0.18 }))
  group.append(svg('path', { d, 'stroke-width': width, class: 'core' }))
  if (arrow) {
    const tip = beside(to, by, 2)
    const turn = Math.atan2(to.y - by.y, to.x - by.x)
    const wing = (/** @type {number} */ side) => [tip[0] - Math.cos(turn + side) * 10, tip[1] - Math.sin(turn + side) * 10]
    group.append(svg('path', { d: `M${at(tip)}L${at(wing(0.42))}L${at(wing(-0.42))}Z`, class: 'tip' }))
  }
  return group
}

/**
 * Sends one light along a line, and takes it away at its end.
 * @param {SVGGElement} group
 * @param {boolean} back whether it runs from the line's end to its start
 */
export function send(group, back) {
  const core = group.querySelector('.core')
  if (!core || matchMedia('(prefers-reduced-motion: reduce)').matches) return
  const light = svg('path', { d: core.getAttribute('d') ?? '', pathLength: 1, class: 'sent', 'stroke-width': 3 })
  group.append(light)
  const way = [{ strokeDashoffset: 0.12 }, { strokeDashoffset: -1 }]
  light.animate(back ? way.reverse() : way, { duration: 1400, easing: 'ease-in-out' }).finished.finally(() => light.remove()).catch(() => {})
}
