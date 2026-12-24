// The sky and its sun: clouds and stars far behind, and fire in the middle, in the colours the owner chose.

import { Group } from '../../three/three.js'
import { chipless } from './chip.js'
import { clouds } from './clouds.js'
import { stars } from './stars.js'
import { sun } from './sun.js'

/** @import { WebGLRenderer } from 'three' */
/** @import { Sky } from '../look.js' */

/** The sides of the painted pictures, px. */
const CLOUDS = 1024
const FIRE = 1024
/** Where the processor draws. */
const COARSE_FIRE = 256

/** @param {{ radius: number }} of @returns {Sky} */
export function sky({ radius }) {
  const time = { value: 0 }
  let painted = /** @type {Promise<void> | undefined} */ (undefined)
  const gas = clouds({ sun: radius, time })
  const dots = stars({ time })
  const fire = sun({ radius, time })
  /** @param {WebGLRenderer} renderer */
  async function paint(renderer) {
    // Clouds fill the whole picture each time, which a processor can't do in time: it draws the stars and the sun alone.
    const alone = chipless(renderer)
    gas.object.visible = !alone
    await fire.paint(renderer, alone ? COARSE_FIRE : FIRE)
    if (!alone) await gas.paint(renderer, CLOUDS)
  }
  return {
    sun: fire.object,
    behind: new Group().add(gas.object, dots.object),
    time(seconds) {
      time.value = seconds
    },
    /** Once: who asks again meanwhile waits for the same. */
    paint: (renderer) => (painted ??= paint(renderer)),
    close() {
      gas.close()
      dots.close()
      fire.close()
    },
  }
}
