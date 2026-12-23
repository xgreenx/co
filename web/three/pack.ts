// Packs three.js from the locked package into one file, with its licence in front. The same package gives the same bytes.

import { readFile } from 'node:fs/promises'
import { build } from 'esbuild'

const home = new URL('../node_modules/three/', import.meta.url)
const { version } = JSON.parse(await readFile(new URL('package.json', home), 'utf8'))
const licence = await readFile(new URL('LICENSE', home), 'utf8')

await build({
  entryPoints: [new URL('entry.ts', import.meta.url).pathname],
  outfile: new URL('three.js', import.meta.url).pathname,
  bundle: true,
  minify: true,
  format: 'esm',
  target: 'es2024',
  legalComments: 'none',
  banner: { js: `/*\nthree.js ${version}, https://threejs.org\n\n${licence.trim()}\n*/` },
})
