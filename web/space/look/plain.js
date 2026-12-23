// The look that the page brings along.

import { creatures } from './creatures.js'
import { drops } from './drops.js'
import { far } from './far.js'
import { pods } from './pods.js'
import { sky } from './sky.js'

/** @import { Look } from '../look.js' */

/** @type {Look} */
export const plain = { planet: drops, far, sky, flock: creatures, pods }
