// What the six kinds of planets are made of: how large each is, what its ground is painted from, and how that looks in
// the light of the sun.

import { CHANCE } from './chance.js'

/** @import { Kind } from '../../planets.js' */

/** Soft noise, 0 to 1, and what is built of it. */
export const NOISE = `
${CHANCE}
float dice(ivec3 c) { return share(stir(uint(c.x) + stir(uint(c.y) + stir(uint(c.z))))); }
float noise(vec3 p) {
  vec3 f = floor(p), w = p - f;
  ivec3 i = ivec3(f);
  w = w * w * w * (w * (w * 6. - 15.) + 10.);
  vec4 low = vec4(dice(i), dice(i + ivec3(1, 0, 0)), dice(i + ivec3(0, 1, 0)), dice(i + ivec3(1, 1, 0)));
  vec4 high = vec4(dice(i + ivec3(0, 0, 1)), dice(i + ivec3(1, 0, 1)), dice(i + ivec3(0, 1, 1)), dice(i + ivec3(1)));
  vec4 all = mix(low, high, w.z);
  return mix(mix(all.x, all.y, w.x), mix(all.z, all.w, w.x), w.y);
}
// Each finer layer is turned, so that no grid shows.
const mat3 TURNED = mat3(-.305, .297, -.905, .937, -.074, -.340, -.168, -.952, -.256);
float layers(vec3 p, int n) {
  float sum = 0., much = .5, all = 0.;
  for (int i = 0; i < n; i++) { sum += much * noise(p); all += much; much *= .5; p = TURNED * p * 2.03 + 13.5; }
  return sum / all;
}
float ridges(vec3 p, int n) {
  float sum = 0., much = .5, all = 0.;
  for (int i = 0; i < n; i++) { float v = 1. - abs(2. * noise(p) - 1.); sum += much * v * v; all += much; much *= .5; p = TURNED * p * 2.07 + 4.6; }
  return sum / all;
}
/** Three that differ, round 0: they bend a place before it is looked up. */
vec3 bent(vec3 p, int n) { return vec3(layers(p, n), layers(p + 10.7, n), layers(p + 27.6, n)) - .5; }
/** How far the seam between two cells is, and the cell's own number. */
vec2 cells(vec3 p) {
  ivec3 b = ivec3(floor(p));
  vec3 f = fract(p);
  float first = 9., second = 9., own = 0.;
  for (int x = -1; x <= 1; x++) for (int y = -1; y <= 1; y++) for (int z = -1; z <= 1; z++) {
    ivec3 o = ivec3(x, y, z), k = b + o;
    vec3 d = vec3(o) + vec3(dice(k), dice(k + 67), dice(k + 139)) - f;
    float r = dot(d, d);
    if (r < first) { second = first; first = r; own = dice(k + 223); } else if (r < second) second = r;
  }
  return vec2(sqrt(second) - sqrt(first), own);
}
vec3 spun(vec3 p, float a) { float c = cos(a), s = sin(a); return vec3(c * p.x - s * p.z, p.y, s * p.x + c * p.z); }`

/** What the clouds of all planets are torn from: three that bend a place, and the cloud itself. Painted once, like a ground. */
export const MIST = 'return vec4(layers(p * 3.6, 2), layers(p * 3.6 + 9., 2), layers(p * 3.6 + 17., 2), layers(p * 4.4 + 31., 6));'

/**
 * @typedef {object} Ground
 * @property {number} radius
 * @property {number} reach how many radii it takes up with its air and what circles it
 * @property {[number, number]} lean of its axis
 * @property {number} spin rounds a second about it
 * @property {string} paint four numbers from 0 to 1 for the place `p` of the ball, painted once
 * @property {string} high how high the ground is at `p`, for its relief
 * @property {string} lit from `n`, the place, to `ground`, `glow`, `bump`, `shine`; `day` is 1 where the sun stands high
 * @property {string} air its colour
 * @property {[number, number, number]} haze at the rim, round the edge, and how fast it thins out there
 */

/** @type {Record<Kind, Ground>} */
export const GROUNDS = {
  gas: {
    radius: 74, reach: 1.16, lean: [-0.42, 0.22], spin: 0.012, air: 'vec3(1., .74, .42)', haze: [0.32, 0.3, 44],
    // Bands, and one storm that winds them up.
    paint: `
  vec3 eye = normalize(vec3(.62, -.16, .70)), off = p - eye;
  off.y *= 1.9;
  float far = length(off), pull = exp(-far * far * 16.), wound = 5. * pull;
  vec3 side = normalize(cross(eye, vec3(0., 1., 0.))), up = cross(side, eye);
  vec2 at = mat2(cos(wound), -sin(wound), sin(wound), cos(wound)) * vec2(dot(p - eye, side), dot(p - eye, up));
  vec3 q = mix(p, normalize(eye + side * at.x + up * at.y), min(1., pull * 2.));
  float f = 3.2, a = .085;
  for (int i = 0; i < 4; i++) {
    vec3 k = q * f + float(i) * 7.;
    q += a * (vec3(noise(k + 3.2), noise(k + 19.), noise(k + 37.8)) - .5) * vec3(1.6, 1., 1.6);
    f *= 1.9;
    a *= .62;
  }
  float band = noise(vec3(q.y * 8.5, 3., 9.)) * .64 + noise(vec3(q.y * 20., 8., 1.)) * .36;
  return vec4(band, layers(vec3(q.x * 2., q.y * 9., q.z * 2.), 5), 1. - smoothstep(.10, .34, far), (1. - smoothstep(.30, .44, far)) * smoothstep(.14, .30, far));`,
    high: 'return 0.;',
    lit: `
  // The bands go at their own pace: two pictures of them take turns, so none is ever drawn out.
  float turn = .275 * sin(n.y * 17.), a = fract(time * .016), b = fract(a + .5);
  vec4 c = mix(look(spun(n, (a - .5) * turn)), look(spun(n, (b - .5) * turn)), abs(a * 2. - 1.));
  float eye = look(n).z, rim = look(n).w;
  ground = mix(vec3(.30, .115, .042), vec3(.80, .43, .16), smoothstep(.18, .56, c.x));
  ground = mix(ground, vec3(.97, .83, .60), smoothstep(.46, .80, c.x));
  ground = mix(ground, vec3(.34, .40, .40), smoothstep(.74, .98, abs(n.y)) * .6) * (.86 + .28 * c.y);
  ground = mix(ground, vec3(.17, .06, .03), rim * .55);
  ground = mix(ground, vec3(.86, .34, .17) * (.7 + .6 * c.x), eye * .85);`,
  },
  ice: {
    radius: 44, reach: 1.34, lean: [0.5, -0.35], spin: 0.006, air: 'vec3(.42, .86, 1.)', haze: [1.15, 0.62, 15],
    paint: `
  vec3 w = bent(p * 3., 4);
  float big = cells(p * 2.1 + w * .7).x, small = cells(p * 6.3 + w * 1.2).x, high = layers(p * 3.4 + w, 6);
  float line = max(1. - smoothstep(0., .055, big), .55 * (1. - smoothstep(0., .06, small)));
  return vec4(high * .8 + .2 * ridges(p * 9., 4), line, smoothstep(.42, .68, layers(p * 2.2 + 30.4, 5) + .28 * abs(p.y)), layers(p * 5. + 50., 5));`,
    high: 'vec4 c = look(p); return c.x * .7 - c.y * .5;',
    lit: `
  vec4 c = look(n);
  ground = mix(vec3(.30, .52, .72), vec3(.86, .95, 1.), smoothstep(.34, .62, c.x));
  ground = mix(ground, vec3(.98), c.z * .8);
  ground = mix(ground, vec3(.012, .11, .27), c.y * (1. - .55 * c.z));
  bump = .055;
  shine = .55 * (1. - c.z);
  // Northern lights: two torn curtains round each pole, on the night's side alone.
  vec3 pole = normalize(vec3(.22, sign(n.y), -.16)), flat_ = n - pole * dot(n, pole);
  float out_ = length(flat_);
  vec3 way = flat_ / max(out_, .001);
  float slow = look(normalize(way + vec3(0., .5 + time * .003, 0.))).x - .5, quick = look(normalize(way.zxy + vec3(.3, time * .005, .2))).w - .5;
  for (int i = 0; i < 2; i++) {
    float k = float(i), up = .46 + k * .17 + slow * .42 + quick * .22 - out_;
    float sheet = smoothstep(-.018, .012, up) * exp(-max(up, 0.) * (13. - k * 3.));
    float torn_ = smoothstep(.47, .66, look(normalize(way * vec3(1., 1., -1.) + vec3(.2, .9 - k * 1.7 + time * .004, .1))).x);
    float fold = .72 + .5 * look(normalize(way + vec3(0., 2.2, 0.) * (out_ - .5) + vec3(time * .006, 0., 0.))).w;
    glow += mix(vec3(.10, .95, .58), vec3(.42, .36, 1.), smoothstep(.02, .20, up)) * sheet * torn_ * fold * (1. - day) * (.62 - k * .18);
  }`,
  },
  cracked: {
    radius: 32, reach: 1.24, lean: [-0.2, 0.3], spin: 0.005, air: 'vec3(1., .42, .12)', haze: [0.33, 0.3, 22],
    paint: `
  vec3 w = bent(p * 3.4, 5);
  vec2 big = cells(p * 1.7 + w * .8), small = cells(p * 5.2 + w * 1.1);
  float heat = smoothstep(.30, .72, layers(p * 1.7 + 61., 4));
  float seam = max(1. - smoothstep(0., .05 + .05 * heat, big.x), .7 * heat * heat * (1. - smoothstep(0., .06, small.x)));
  float bank = min(1., smoothstep(0., .34, big.x) * .7 + smoothstep(0., .3, small.x) * .3);
  return vec4(bank * .65 + .35 * ridges(p * 6. + w * 2., 6), seam, max(1. - smoothstep(0., .34, big.x), .6 * heat * (1. - smoothstep(0., .3, small.x))), big.y);`,
    high: 'return look(p).x;',
    lit: `
  vec4 c = look(n);
  float beat = .72 + .28 * sin(time * .55 + c.w * 40.);
  ground = mix(vec3(.020, .021, .028), vec3(.150, .142, .150), c.x) * (.75 + .5 * c.w);
  bump = .075;
  glow = mix(vec3(1., .30, .035), vec3(1., .86, .46), smoothstep(.45, 1., c.y)) * c.y * beat * 2.3 + vec3(1., .26, .03) * c.z * c.z * .24 * beat;`,
  },
  ocean: {
    radius: 41, reach: 1.22, lean: [-0.18, 0.3], spin: 0.008, air: 'vec3(.25, .58, 1.)', haze: [1, 0.58, 27],
    paint: `
  vec3 w = bent(p * 2.2, 5);
  float land = layers(p * 1.75 + w * 1.1 + 4.3, 8) * .82 + .18 * ridges(p * 4. + w, 5);
  // The clouds wind round one low.
  vec3 low = p - normalize(vec3(-.5, .45, .74)), s = p;
  float turn = 2.2 * exp(-6. * dot(low, low));
  s.xy = mat2(cos(turn), -sin(turn), sin(turn), cos(turn)) * s.xy;
  float cloud = layers(vec3(s.x, s.y * 2.1, s.z) * 2.5 + bent(s * 2.4 + 70., 5) * 2.6 + 32.8, 8);
  return vec4(land, ridges(p * 7. + w * 2., 5), layers(p * 3. + 12., 4), smoothstep(.555, .76, cloud));`,
    high: 'vec4 c = look(p); return smoothstep(.515, .60, c.x) * (c.x * .5 + c.y * .26) + look(spun(p, time * .010)).w * .16;',
    lit: `
  vec4 c = look(n);
  float land = smoothstep(.515, .53, c.x), shore = smoothstep(.44, .525, c.x), high_ = smoothstep(.53, .70, c.x);
  vec3 sea = mix(vec3(.003, .062, .27), vec3(.006, .33, .42), shore * shore);
  vec3 soil = mix(vec3(.060, .150, .045), vec3(.31, .235, .115), smoothstep(.35, .62, c.z));
  soil = mix(soil, vec3(.42, .38, .33), high_ * c.y);
  soil = mix(soil, vec3(.9), smoothstep(.985, 1.05, abs(n.y) + .16 * c.x));
  float veil = look(spun(n, time * .010)).w, shade = look(spun(normalize(n + to * .022), time * .010)).w;
  ground = mix(sea, soil * (.7 + .6 * c.y), land) * (1. - .55 * shade * (1. - veil));
  ground = mix(ground, vec3(.93, .96, 1.), veil * .94);
  bump = .075;
  shine = (1. - land) * 1.5 * (1. - veil);`,
  },
  violet: {
    radius: 45, reach: 2.36, lean: [0.42, -0.42], spin: 0.009, air: 'vec3(.72, .42, 1.)', haze: [0.85, 0.44, 26],
    paint: `
  vec3 q = p + bent(p * 1.8, 5) * 1.25, v = bent(q * 2.4 + 5., 5);
  return vec4(
    smoothstep(.25, .75, layers(vec3(q.x, q.y * 2.4, q.z) * 2.2 + v * 2.3, 7)), ridges(q * 3.2 + v * 2., 6),
    layers(p * 6. + v * 2., 5), smoothstep(.4, .7, layers(p * 2.6 + 37.9, 4))
  );`,
    high: 'vec4 c = look(p); return c.y * .5 + c.x * .5;',
    lit: `
  vec4 c = look(n);
  ground = mix(vec3(.050, .012, .16), vec3(.36, .085, .58), c.x);
  ground = mix(ground, vec3(.96, .50, .82), smoothstep(.52, .95, c.x * .6 + c.y * .52));
  ground = mix(ground, vec3(.10, .17, .55), c.w * .5 * (1. - c.x)) * (.7 + .55 * c.y);
  bump = .022;
  // Lightning in the night: each flash has a place of its own and flickers out.
  for (int i = 0; i < 3; i++) {
    float turn = time * .23 + float(i) * .371, late = fract(turn) * 4.4;
    ivec3 k = ivec3(int(floor(turn)), i, 5);
    vec3 e = ball - normalize(vec3(dice(k), dice(k + 1), dice(k + 2)) * 2. - 1. - 1.1 * l);
    float off_ = dot(e, e), flash = exp(-late * 5.) + .8 * exp(-abs(late - .35) * 14.) + .5 * exp(-abs(late - .62) * 20.);
    glow += (vec3(.62, .70, 1.) * exp(-10. * off_) * (.25 + c.x) + smoothstep(.80, .97, c.y) * exp(-5. * off_) * 1.6) * flash * (1. - day) * 1.7;
  }`,
  },
  swirl: {
    radius: 48, reach: 3.3, lean: [0.5, 0.5], spin: 0.03, air: 'vec3(.6, 1., .82)', haze: [0, 0, 1],
    paint: `
  vec3 w = bent(p * 3., 5);
  return vec4(layers(p * 2.6 + w * 1.4, 7), ridges(p * 4.2 + w * 2.2, 6), layers(p * 9. + 4.3, 5), noise(p * 26.));`,
    high: 'return 0.;',
    lit: `
  vec4 c = look(n);
  float hot = smoothstep(.45, .95, c.y);
  glow = mix(vec3(.80, 1., .90), vec3(1., .96, .84), smoothstep(.25, .6, c.x + hot * .4)) * (4.2 + 3. * hot);`,
  },
}
