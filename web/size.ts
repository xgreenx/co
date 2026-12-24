// The bytes of the page's own files that a browser asks for as it opens the page: the document, its styles, and each
// script that the first one imports at once.

import { readFile, stat } from 'node:fs/promises'
import { build } from 'esbuild'

export const MOST = 150_000

const file = (path: string) => new URL(path, import.meta.url).pathname

/** Follows the static imports; what is imported once a view opens is left out. */
export async function opening(): Promise<number> {
  const page = await readFile(file('index.html'), 'utf8')
  const styles = [...page.matchAll(/<link rel="stylesheet" href="\/([^"]+)"/g)].map(([, path]) => path)
  const { metafile } = await build({
    absWorkingDir: file('.'),
    entryPoints: ['main.js'],
    bundle: true,
    format: 'esm',
    write: false,
    metafile: true,
  })
  const files = new Set(['index.html', ...styles, 'main.js'])
  for (const path of files)
    for (const { path: next, kind } of metafile.inputs[path]?.imports ?? [])
      if (kind === 'import-statement') files.add(next)
  const sizes = await Promise.all([...files].map(async (path) => (await stat(file(path))).size))
  return sizes.reduce((all, size) => all + size, 0)
}

if (import.meta.main) {
  const bytes = await opening()
  console.log(`The page opens with ${bytes} bytes; at most ${MOST}.`)
  process.exitCode = bytes < MOST ? 0 : 1
}
