// The look that the page brings along.

import { darts } from './darts.js'
import { drops } from './drops.js'
import { far } from './far.js'
import { sky } from './sky.js'

/** @import { Look } from '../look.js' */

/** @type {Look} */
export const plain = { planet: drops, far, sky, flock: darts }
