// How the bodies move and look, on the graphics card.

/**
 * A point of a body, moved.
 * - `tissue`: what it is made of, its place along its part, how much later it moves, its side
 * - `limb`: a net, how a wing folds, sway or pulse, half of how broad a tube is there
 * - `live`: the beat, how far it is folded, how far stretched, its light
 * - `self`: its own mark, whether it asks, a start, how wild its kind is
 */
export const BODY = `
attribute vec3 root;
attribute vec4 tissue, live, self, limb;
attribute vec2 skin;
uniform float tall;
varying vec3 N, E;
varying vec4 what;
varying vec2 S;
varying vec4 mood;
varying float near, mark;
void main() {
  float beat = live.x;
  float fold = live.y;
  float haste = abs(live.z);
  float ask = self.y;
  float twitch = self.z;
  float wild = self.w;
  float along = tissue.y;
  float lag = tissue.z;
  float side = tissue.w;
  vec3 p = position, n = normal;
  int kind = int(tissue.x + .5);
  if (kind == 1) {
    // A wing turns round its root; its tip follows later, so it bends.
    vec3 r = p - root;
    r.z *= side;
    n.z *= side;
    float up =
      mix(.72, .035, fold) * sin(beat - along * 1.15 - lag - wild * .42 * max(-side, 0.)) +
      twitch * .30 * along * side + mix(.16, .34, fold);
    float back = fold * mix(1.22, .92, limb.y) + haste * .42;
    float held = smoothstep(0., .18, along);
    // Its base stays on the body.
    up *= held;
    back *= held;
    float c = cos(up), s = sin(up);
    r = vec3(r.x, r.y * c + r.z * s, r.z * c - r.y * s);
    n = vec3(n.x, n.y * c + n.z * s, n.z * c - n.y * s);
    c = cos(back);
    s = sin(back);
    r = vec3(r.x * c - r.z * s, r.y, r.z * c + r.x * s);
    n = vec3(n.x * c - n.z * s, n.y, n.z * c + n.x * s);
    r.z *= side;
    n.z *= side;
    p = root + r * mix(1., .84, fold * held);
  }
  if (kind == 2) {
    // A feeler sways, more towards its tip, and trails behind in haste.
    float w = along * along;
    vec3 r = p - root;
    r *= mix(vec3(1.), vec3(.62, 1.1, .7), fold * along);
    r.y += w * .20 * sin(beat * .22 - along * 3.4 + lag);
    r.z += w * .17 * sin(beat * .17 - along * 2.8 + lag * 2.3);
    r.xy += twitch * w * vec2(.12, -.16) * sin(lag * 5. + 1.);
    r.x -= w * .34 * haste;
    r.yz *= 1. - .62 * haste * along * (1. - .85 * min(wild, 1.));
    p = root + r;
  }
  if (kind > 3) {
    // A free surface: a beat narrows it by limb.z, and it sways by limb.y.
    float wave = sin(beat - lag * 1.6);
    float slow = beat * .2;
    p.xz *= 1. + limb.z * .22 * wave;
    p.y -= limb.z * .10 * wave;
    p += limb.y * vec3(-.5 * haste, .55 * cos(slow * .8 - lag * 1.7), sin(slow - lag * 1.9)) * (1. - .5 * haste);
  }
  p.y += (.030 * sin(beat * .5 - p.x * 1.6) + .055 * ask * max(p.x, 0.)) * (1. - .7 * fold);
  p *= vec3(1. + .20 * haste, 1. - .13 * haste, 1. - .10 * haste);
  if (wild > 0.) {
    // It breathes, lashes its tail, starts at nothing, and coils before it flies.
    p.yz *= 1. + .030 * wild * sin(beat * .35 - p.x * 2.);
    float coil = live.z > 0. ? 4. * haste * (1. - haste) * wild : 0., q = max(-p.x - .15, 0.);
    p.z += wild * .26 * q * q / (1. + .6 * q) * sin(beat * .31 - q * 1.6) * (1. - .75 * fold);
    p.y += coil * .03 * p.x * p.x / (1. + .5 * abs(p.x)) + twitch * .05 * p.x;
    p.x *= 1. - .06 * coil;
  }
  float size =
    length(instanceMatrix[0].xyz) * projectionMatrix[1][1] *
    tall / max(-(modelViewMatrix * instanceMatrix * vec4(0., 0., 0., 1.)).z, .001);
  near = smoothstep(3., 9., size);
  // A tube thinner than 1.3 dots, three-sided at the least, breaks into dots that jump: it is widened, and as much
  // fainter.
  float thick = limb.w, least = .87 / max(size, .001);
  if (thick > 0. && thick < least) {
    p += n * (least - thick);
    near *= thick / least;
  }
  vec4 at = instanceMatrix * vec4(p, 1.), e = modelViewMatrix * at;
  N = normalize(mat3(modelViewMatrix) * mat3(instanceMatrix) * n);
  E = e.xyz;
  what = vec4(tissue.x + (kind == 1 ? .25 * limb.x : 0.), along, position.x, position.y);
  S = skin;
  mood = vec4(live.w, ask, fold, live.x);
  mark = self.x;
  gl_Position = near <= 0. ? vec4(2., 2., 2., 1.) : projectionMatrix * e;
}
`

/**
 * The skin of every kind: plates that overlap and shine, wet flesh between them, veined ragged membranes, nets of
 * thread, and a warm light from inside.
 */
export const SKIN = `
varying vec3 N, E;
varying vec4 what;
varying vec2 S;
varying vec4 mood;
varying float near, mark;
// 0 for a dark shell of dusk, 1 for one of bark and bone.
uniform float earth;
// The two tones of the shell, and what shines on its edges.
uniform vec3 dusk, bark, shine;
const vec3 bone = vec3(.46, .36, .23);
const vec3 meat = vec3(.050, .021, .022);
const vec3 ember = vec3(1., .58, .22);
const vec3 sky = vec3(.46, .50, .74);
// A number from 0 to 1 for a point of the grid, always the same one.
float hash(vec3 p) {
  uvec3 q = uvec3(ivec3(p));
  uint n = q.x * 2654137u + q.y * 91815541u + q.z * 1406270849u;
  for (int i = 0; i < 2; i++) n = (n ^ n >> 13) * 3482195063u;
  return float(n >> 8) / 16777216.;
}
// It runs smoothly from each point of the grid to the next.
float noise(vec3 at) {
  vec3 low = floor(at);
  vec3 way = smoothstep(0., 1., at - low);
  float all = 0.;
  for (int i = 0; i < 8; i++) {
    vec3 corner = vec3(i & 1, i >> 1 & 1, i >> 2);
    vec3 near = mix(1. - way, way, corner);
    all += hash(low + corner) * near.x * near.y * near.z;
  }
  return all;
}
// The normal of a surface raised by h; a step within one pixel counts as a slope, or it would sparkle.
vec3 raised(vec3 n, float h, float by) {
  vec3 x = dFdx(E), y = dFdy(E), a = cross(y, n), b = cross(n, x);
  float d = dot(x, a);
  vec2 s = clamp(vec2(dFdx(h), dFdy(h)), -.12, .12);
  return normalize(abs(d) * n - by * sign(d) * (s.x * a + s.y * b));
}
// Plates in rows, each with its rear edge over the next: x is the height, y the flesh that shows between them.
vec2 plates(vec2 q) {
  float c = fract(q.x) - .5, f = fract(q.y + c * c * 1.5), side = 1. - smoothstep(.41, .50, abs(c));
  return vec2(
    smoothstep(0., .10, f) * (1. - smoothstep(.93, 1., f)) * (.30 + .70 * f * f) * side,
    max(1. - smoothstep(.03, .20, f), (1. - side) * .8)
  );
}
// The net of a fine wing: x is how near its thread is, y the number of the mesh.
vec2 net(vec2 q) {
  vec2 i = floor(q), f = fract(q);
  float one = 9., two = 9., own = 0.;
  for (int a = -1; a < 2; a++) for (int b = -1; b < 2; b++) {
    vec2 g = vec2(float(a), float(b));
    vec3 k = vec3(i + g, 7.);
    vec2 d = g + vec2(hash(k), hash(k.yxz + 3.)) * .85 - f;
    float l = dot(d, d);
    if (l < one) {
      two = one;
      one = l;
      own = hash(k + 11.);
    } else two = min(two, l);
  }
  return vec2(sqrt(two) - sqrt(one), own);
}
void main() {
  int kind = int(what.x + .5);
  vec3 V = normalize(-E), n = normalize(N);
  if (dot(n, V) < 0.) n = -n;
  float glow = mood.x;
  float t = mood.w * .16 + mark * 40.;
  float a = 1.;
  float round = S.x * 6.28318;
  float breath = .72 + .28 * sin(mood.w * .45 - what.z * 1.7);
  float call = mood.y * smoothstep(.62, 1., sin(what.z * 2.6 - mood.w * .8));
  vec3 at = vec3(what.z, what.w, what.y) * 2.8;
  if (kind == 0 || kind == 2) at = vec3(what.z * 2.6, sin(round) * 1.3, cos(round) * 1.3);
  vec3 c;
  vec3 sun = normalize(vec3(-.45, .75, .5));
#ifdef PUPIL
  // It takes no light but one gleam.
  if (kind == 4) c = vec3(.003, .002, .005) + vec3(.55, .50, .46) * pow(max(dot(n, normalize(sun + V)), 0.), 90.);
  else
#endif
  if (kind == 3) {
    float face = max(dot(n, V), 0.), core = pow(face, 3.5);
    c =
      (mix(vec3(.62, .30, .10), ember, .4) * (.10 + .60 * face) + vec3(1., .86, .62) * core) *
      (.12 + .95 * glow * breath) +
      ember * call * face;
    a = smoothstep(.04, .45, face);
  } else if (kind == 1 && what.x > 1.12 && S.x >= -.5) {
    // A net of fine threads; some of its meshes are torn out.
    vec2 q = vec2(S.x * 5. + .6 * sin(what.y * 7.), what.y * 17.), m = net(q);
    float blur = max(fwidth(q.x), fwidth(q.y));
    float thread = 1. - smoothstep(.04, .13 + blur * .6, m.x);
    float main = 1. - smoothstep(.015, .05 + fwidth(S.x), abs(S.x - .22 - .10 * what.y));
    float root = exp(-what.y * 2.4);
    float flow = pow(.5 + .5 * sin(what.y * 6. - t * 2.2), 4.);
#ifdef CLEAR_WINGS
    // Whole along the edge; a few meshes are gone in the middle.
    float most =
      .26 * smoothstep(.12, .30, S.x) * (1. - smoothstep(.58, .74, S.x)) * smoothstep(.12, .30, what.y) *
      (1. - smoothstep(.72, .86, what.y));
#else
    float most = .10 + .30 * S.x * smoothstep(.15, .8, what.y);
#endif
    float hole = step(m.y, most) * smoothstep(.10, .16, m.x);
    float wet = pow(max(dot(raised(n, thread * .6, .02), normalize(sun + V)), 0.), 60.);
    float line = max(thread, main);
    c =
      mix(dusk, bark, .55 + .4 * earth) * (.7 + 1.2 * max(dot(n, sun), 0.)) + mix(meat, bone * .16, line) * line +
      ember * line * glow * (.03 + .16 * root + .20 * flow) + ember * root * .03 * glow +
      sky * wet * .20 * (.3 + line) + ember * call * .15 * (.3 + line);
#ifdef CLEAR_WINGS
    a = mix(.36, .97, max(line, smoothstep(.93, .97, S.x))) * (1. - hole) * smoothstep(0., .04, 1.04 - S.x);
#else
    a =
      mix(.66, .97, line) * (1. - hole) *
      smoothstep(0., .04, 1.01 - S.x - .10 * noise(vec3(what.y * 26., mark * 9., 2.)));
#endif
  } else if (kind == 1 && S.x >= -.5 || kind == 5) {
    // A membrane: light falls through it between the veins.
    vec2 q = kind == 1 ? S : vec2(S.y, what.y * 4.);
    float w = noise(vec3(q * vec2(5., 2.6), mark * 9.));
    float rib = kind == 1 ? pow(abs(cos(q.y * 3.14159)), 40.) : pow(abs(cos(S.y * 25.13)), 16.) * .5;
    float vein = pow(1. - abs(2. * noise(vec3(q.x * 6. + w * 1.6, q.y * 3.2, 3.)) - 1.), 9.);
    float root = exp(-what.y * 2.4);
    float flow = pow(.5 + .5 * sin(what.y * 6. - t * 2.2 + w * 2.), 4.);
    float edge = kind == 1 ? S.x : 0.;
    float torn = smoothstep(
      .0,
      .05,
      1.02 - edge - .30 * smoothstep(.45, .9, noise(vec3(q.y * 5., edge * 2., mark * 5.))) * smoothstep(.5, 1., edge)
    );
    float rim = pow(1. - clamp(dot(n, V), 0., 1.), 2.5);
    float wet = pow(max(dot(raised(n, vein + rib, .02), normalize(sun + V)), 0.), 40.);
    c =
      mix(dusk, bark, w) * (.8 + 1.5 * max(dot(n, sun), 0.)) + meat * (vein + rib) * 1.1 +
      ember * (vein * .20 + rib * .10) * glow * (.08 + root + 1.3 * flow) + ember * root * .05 * glow +
      sky * (rim * .06 + wet * (kind == 5 ? .08 : .30)) + ember * call * .2 +
      ember * (kind == 5 ? S.x * S.x * (.12 + vein + rib) : 0.) * .22 * glow;
    a = clamp((kind == 5 ? .93 : .74) + .25 * (vein + rib) + .15 * root, 0., .97) * torn;
  } else {
    bool sheet = kind == 4, limb = kind == 1 || kind == 2;
    vec2 q = sheet ? vec2(
      S.y * 5. + .5,
      what.y * 9.) : vec2(S.x * (limb ? 2. : 4.) + .5,
      S.y > 0. && !limb ? S.y : what.y * (limb ? 9. : 7.)
    );
    float w = noise(at * 1.5 + mark * 7.);
    float wide = max(fwidth(q.x), fwidth(q.y));
    float detail = 1. - smoothstep(.12, .45, wide);
    float close = 1. - smoothstep(.012, .045, wide);
    float fine = mix(.5, noise(at * vec3(7., 11., 11.)), close);
    q += vec2(.16, .20) * (w - .5);
    vec2 p = plates(q);
    float small = abs(sin(q.x * 15.7 + w * 4.) * sin(q.y * 9.42 + w * 3.));
    float gap = mix(.20, p.y, detail);
    float high = mix(.5, p.x, detail);
    float ridge = close * (1. - gap);
    float scales = ridge * (sqrt(small) * .14 + fine * .16);
    // Small scales grow on the large ones.
    high += scales;
    // Relief and sharp highlights fade with distance, or they break into squares.
    float soft = 1. - smoothstep(.012, .060, wide);
    n = raised(
      n,
      high - scales * smoothstep(.004, .014, wide),
      (sheet ? .075 : limb ? .014 : .060) * mix(.30, 1., soft)
    );
    // Two vectors a unit long can come out a hair above 1, and the rim's pow takes nothing below 0.
    float face = clamp(dot(n, V), 0., 1.);
    float rim = pow(1. - face, 3.5);
    float key = max(dot(n, sun), 0.);
    float gleam = max(dot(n, normalize(sun + V)), 0.);
    float low = max(dot(n, normalize(vec3(.6, -.5, .4))), 0.);
    vec3 shell =
      mix(dusk, bark, mix(smoothstep(.35, .70, w), .80 + .20 * w, earth)) * (1. + .5 * earth) *
      (.45 + .7 * fine + .25 * small * close) +
      bone * smoothstep(.70, .98, p.x) * detail * (1. - gap) * (.10 + .16 * earth);
    if (limb) shell = mix(shell, bone * .22, smoothstep(.45, 1., what.y));
    c = mix(shell * (.25 + 2.6 * key * key + .30 * low), meat * (.25 + 1.2 * key), gap);
    c +=
      sky * pow(gleam, 9.) * .045 * (1. - gap) +
      vec3(1., .94, .88) * (pow(gleam, 50.) * mix(.16, .34, soft) + pow(gleam, 140.) * .55 * soft) *
      (.25 + .75 * max(smoothstep(.45, .85, high), gap)) +
      mix(mix(sky, shine, .6), bone * .8, earth) * rim * (.07 + .11 * glow);
    // The light from inside comes through in places.
    float deep = pow(gap, 3.) * smoothstep(.42, .80, noise(at * 1.1 + vec3(t * .5, mark * 3., 1.)));
    c += ember * deep * (.02 + .62 * glow * breath) + ember * gap * .022 * glow + ember * call * (.10 + gap * .6);
    if (sheet) c += ember * S.x * S.x * (.04 + .5 * glow * breath);
    if (kind == 2) c += ember * pow(what.y, 8.) * .4 * glow;
  }
  a *= near;
  gl_FragColor = vec4(pow(max(c, 0.), vec3(.4545)) * a, a);
}
`

/** The light a creature carries: a soft sheen from near, all that is left of it from far. */
export const SPARK = `
attribute vec4 spark;
attribute vec2 own;
uniform float tall;
varying float light, near, mark;
void main() {
  vec4 e = modelViewMatrix * vec4(spark.xyz, 1.);
  float size = spark.w * projectionMatrix[1][1] * tall / -e.z;
  near = smoothstep(3., 9., size);
  light = own.x;
  mark = own.y;
  gl_PointSize = spark.w <= 0. ? 0. : clamp(size * 2.6, 7., 220.);
  gl_Position = projectionMatrix * e;
}
`

export const SPARK_LIGHT = `
varying float light, near, mark;
void main() {
  float d = length(gl_PointCoord - .5) * 2.;
  if (d > 1.) discard;
  float a = mix(exp(-d * d * 9.) * 1.1 + exp(-d * 3.) * .25, exp(-d * d * 3.) * .13, near) * (1. - d * d);
  gl_FragColor = vec4(mix(vec3(.66, .76, .86), vec3(1., .945, .863), .35 + .5 * mark) * a * (.25 + .75 * light), 0.);
}
`

/** What each lamp throws round itself. */
export const HALO = `
attribute vec4 glow;
attribute float shine;
uniform float tall;
varying float light;
void main() {
  vec4 e = modelViewMatrix * vec4(glow.xyz, 1.);
  // Before the longest lamp.
  e.z += glow.w * 1.8;
  gl_PointSize = min(glow.w * 5.4 * projectionMatrix[1][1] * tall / -e.z, 500.);
  light = shine * smoothstep(3., 9., gl_PointSize);
  gl_Position = projectionMatrix * e;
}
`

export const HALO_LIGHT = `
varying float light;
void main() {
  float d = dot(gl_PointCoord - .5, gl_PointCoord - .5) * 4.;
  if (d > 1.) discard;
  gl_FragColor = vec4(vec3(1., .78, .55) * (exp(-d * 5.) - .0067) * (.05 + .42 * light), 0.);
}
`

/** The sign of a kind: a few lights above a small body, in its place once the body is gone from sight. */
export const SIGN = `
attribute vec4 spark;
attribute vec2 own;
attribute float which;
uniform float tall;
varying float light, seen;
flat varying int sign;
void main() {
  vec4 e = modelViewMatrix * vec4(spark.xyz, 1.);
  float one = tall / 450., size = spark.w * projectionMatrix[1][1] * tall / -e.z / one;
  seen = smoothstep(3., 7., size) * (1. - smoothstep(33., 44., size));
  light = own.x;
  sign = int(which + .5);
  gl_Position = projectionMatrix * e;
  gl_Position.y += smoothstep(4., 12., size) * (size * 1.12 + 12.) * one / tall * gl_Position.w;
  gl_PointSize = seen <= 0. || which < 0. ? 0. : clamp(size * 1.1, 17., 26.) * one;
  if (seen <= 0. || which < 0.) gl_Position = vec4(2., 2., 2., 1.);
}
`

export const SIGN_LIGHT = `
uniform vec3 dots[COUNT];
varying float light, seen;
flat varying int sign;
void main() {
  vec2 p = (gl_PointCoord - .5) * vec2(2.3, -2.3);
  float a = 0.;
  for (int i = 0; i < 5; i++) {
    vec3 q = dots[sign * 5 + i];
    if (q.z == 0.) continue;
    float d = length(p - q.xy), r = abs(q.z);
    a +=
      q.z > 0. ? (1. - smoothstep(r * .45, r, d)) + .20 * exp(-d * d / (r * r) * .8) : (1. - smoothstep(.05, .17, abs(d - r))) * .8;
  }
  gl_FragColor = vec4(vec3(1., .93, .82) * min(a, 1.) * (.30 + .62 * light) * seen, 0.);
}
`
