// The colours of the sky and of the light, as every drawing of the look shares them, and how they go over into others.

import { Vector2, Vector3 } from '../../three/three.js'
import { chosen, SKIES, SUNS } from './colours.js'

/** @import { Colours } from './colours.js' */

const WHITE = new Vector3(1, 1, 1)
/** How much of white a planet sees in the sun's light. */
const PALE = 0.6

/** @param {Colours} of */
const made = ({ sky, sun }) => {
  const light = new Vector3(...SUNS[sun].light)
  const tones = SKIES[sky].tones.map((tone) => new Vector3(...tone))
  return { tones, second: new Vector2(...SKIES[sky].second), light, white: light.clone().lerp(WHITE, PALE) }
}

/** @typedef {ReturnType<typeof made>} Tones */

/** Uniforms: whoever draws with them holds these very objects. */
export const tint = (({ tones, second, light, white }) => ({
  tones: { value: tones },
  second: { value: second },
  light: { value: light },
  white: { value: white },
}))(made(chosen()))

const now = () => ({
  tones: tint.tones.value.map((tone) => tone.clone()),
  second: tint.second.value.clone(),
  light: tint.light.value.clone(),
  white: tint.white.value.clone(),
})

/** Goes over into other colours. It answers what to call with the share of the way, 0 to 1. @param {Colours} colours */
export function passes(colours) {
  const from = now()
  const to = made(colours)
  /** @param {number} share */
  return (share) => {
    const part = share * share * (3 - 2 * share)
    tint.tones.value.forEach((tone, i) => tone.lerpVectors(from.tones[i], to.tones[i], part))
    tint.second.value.lerpVectors(from.second, to.second, part)
    tint.light.value.lerpVectors(from.light, to.light, part)
    tint.white.value.lerpVectors(from.white, to.white, part)
  }
}
