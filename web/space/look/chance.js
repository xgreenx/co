// Numbers by chance for the shaders, the same on every graphics chip: they are made of whole numbers alone.

/** `stir` mixes a whole number, `share` makes it 0 to 1. The multipliers are drawn at random; each is odd, so no bit is lost. */
export const CHANCE = `
uint stir(uint n) {
  n = (n ^ (n >> 15)) * 2305740189u;
  n = (n ^ (n >> 14)) * 3737976515u;
  return n ^ (n >> 16);
}
float share(uint n) { return float(n >> 8) / 16777215.; }
/** A grain finer than one step of the screen's colours, against bands in dark tones and in wide light. */
float grain(vec2 at) { return (share(stir(uint(at.x) * 3216391831u + uint(at.y) * 3420839631u)) - .5) / 255.; }`
