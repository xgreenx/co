import assert from 'node:assert/strict'
import { execFileSync } from 'node:child_process'
import { mkdirSync, mkdtempSync, readFileSync, realpathSync, rmSync, writeFileSync } from 'node:fs'
import { tmpdir } from 'node:os'
import path from 'node:path'
import test from 'node:test'

const here = import.meta.dirname
const typescript = path.join(process.env.CO_TYPESCRIPT ?? here, 'node_modules/typescript')

/** The fence in which the script runs hides the folder that it starts in. */
const HIDDEN = "data:text/javascript,process.cwd = () => { throw new Error('the folder is hidden') }"

/** What the script writes of a project of `files`, by their paths, `tests` among them. */
const told = (files, modules = [[], []], tests = []) => {
  const folder = realpathSync(mkdtempSync(path.join(tmpdir(), 'lints-')))
  try {
    const project = path.join(folder, 'project')
    for (const [file, text] of Object.entries(files)) {
      const at = path.join(project, file)
      mkdirSync(path.dirname(at), { recursive: true })
      writeFileSync(at, text)
    }
    const facts = path.join(folder, 'facts.json')
    execFileSync(process.execPath, ['--import', HIDDEN, path.join(here, '../src/typescript.mjs'), typescript, project, facts], { input: JSON.stringify({ paths: Object.keys(files), tests, modules }) })
    return JSON.parse(readFileSync(facts, 'utf8'))
  } finally {
    rmSync(folder, { recursive: true })
  }
}
/** The finds of `lint`, a line each. */
const finds = (lint, files, modules, tests) =>
  told(files, modules, tests)
    .finds.filter((one) => one.lint === lint)
    .map((one) => `${one.file}:${one.line} ${one.says}`)
const branches = (text) => finds('branches-on-one-value', { 'a.ts': text })
const flags = (text) => finds('flags-for-one-state', { 'a.tsx': text })
const loops = (text) => finds('loop-in-loop', { 'a.ts': text })
const requests = (text) => finds('ask-in-loop', { 'a.ts': text })
const unused = (files) => finds('unused-code', files)
/** What the names of `file` mean, a line each: where the name stands, the lines of what it declares, and what it means. */
const names = (file, files) => {
  const { symbols, files: all } = told(files)
  const own = (symbol) => symbol.replace(/^scip-typescript npm /, '')
  return all.find((one) => one.file === file).names.map(([line, column, symbol, first, last]) => `${line}:${column}${first ? ` ${first}-${last}` : ''} ${own(symbols[symbol])}`)
}

// Break: write another form than the one that the index reads.
test('the facts have the form that the index reads', () => {
  const page = "export const line = (kind: 'a' | 'b' | 'c' | 'd') => {\n  if (kind === 'a') return 1\n  if (kind === 'b') return 2\n  if (kind === 'c') return 3\n}\nconst spare = 1\n"
  assert.deepEqual(told({ 'page.ts': page, 'notes.md': '' }), JSON.parse(readFileSync(path.join(here, 'told.json'), 'utf8')))
})

// Breaks: count two as a chain; or read one of the three forms not at all.
test('three branches on one value are named in each form', () => {
  const kinds = "declare const go: (n: number) => void\ndeclare const k: 'a' | 'b' | 'c' | 'd'\n"
  assert.deepEqual(branches(`${kinds}if (k === 'a') go(1)\nelse if (k === 'b') go(2)\nelse if (k === 'c') go(3)\n`), ['a.ts:3 3 branches on `k`, and none for `d`'])
  assert.deepEqual(branches(`${kinds}if (k === 'a') go(1)\n// the next\nif (k === 'b' || k === 'c') go(2)\nif (k === 'd') go(3)\n`), ['a.ts:3 3 branches on `k`'])
  assert.deepEqual(branches(`${kinds}go(k === 'a' ? 1 : k === 'b' ? 2 : k === 'c' ? 3 : 4)\n`), ['a.ts:3 3 branches on `k`, and none for `d`'])
  assert.deepEqual(branches(`${kinds}if (k === 'a') go(1)\nelse if (k === 'b') go(2)\nelse go(3)\n`), [])
})

// Breaks: ask in a test, where a stand-in answers one name after the other.
test('branches in a test are nobody\'s to mend', () => {
  const text = "declare const k: string\nif (k === 'a') void 1\nelse if (k === 'b') void 2\nelse if (k === 'c') void 3\n"
  const files = { 'src/a.ts': text, 'src/a.test.ts': text }
  assert.deepEqual(finds('branches-on-one-value', files, undefined, ['src/a.test.ts']), ['src/a.ts:2 3 branches on `k`'])
})

// Breaks: take branches on several values for one chain, a comparison with another name for one with a value, or branches
// that something stands between.
test('branches that no table could say are left alone', () => {
  const names = 'declare const go: (n: number) => void\ndeclare let a: number, b: number, c: number, x: number\n'
  for (const text of [
    'if (a === 1) go(1)\nelse if (b === 2) go(2)\nelse if (c === 3) go(3)\n',
    'if (a === x) go(1)\nif (a === b) go(2)\nif (a === c) go(3)\n',
    'if (a === 1) go(1)\nif (a === 2) go(2)\na = x\nif (a === 3) go(3)\n',
    'if (a === 1 && b) go(1)\nif (a === 2) go(2)\nif (a === 3) go(3)\n',
  ])
    assert.deepEqual(branches(names + text), [], text)
})

// Break: give nothing of a file with a mistake in it.
test('a file with a mistake gives the rest', () => {
  assert.deepEqual(branches('const = ;\ndeclare const k: number\nif (k === 1) k\nif (k === 2) k\nif (k === 3) k\n'), ['a.ts:3 3 branches on `k`'])
})

// Breaks: ask about flags of two objects, or about one flag asked twice; miss those of an object, of a function, or of React's state without its types.
test('flags that one chain asks for stand for one state', () => {
  assert.deepEqual(flags("export const shown = (account: { first: boolean; open: boolean }) => (account.first ? 'first' : account.open ? 'open' : 'hidden')\n"), [
    'a.tsx:1 `account.first`, `account.open` are asked one after the other',
  ])
  const why = "export const why = (codes: number[], status?: number) => {\n  let late = false\n  let poor = false\n  for (const code of codes) {\n    late = code === 1\n    poor = code === 2\n  }\n  return late ? 'late' : status ? `http-${status}` : poor ? 'poor' : 'other'\n}\n"
  assert.deepEqual(flags(why), ['a.tsx:8 `late`, `poor` are asked one after the other'])
  const state = "import { useState } from 'react'\nexport function Card() {\n  const [loading, setLoading] = useState(false)\n  const [failed, setFailed] = useState(false)\n  const fail = () => {\n    setLoading(false)\n    setFailed(true)\n  }\n  return <p onClick={fail}>{loading && 'wait'}{failed && 'again'}</p>\n}\n"
  assert.deepEqual(flags(state), ['a.tsx:6 `loading`, `failed` are set against each other and shown side by side'])
  const two = 'export const both = (a: { on: boolean; off: boolean }, b: { up: boolean }) =>'
  for (const chain of ['a.on ? 1 : b.up ? 2 : 3', 'a.on || b.up ? 1 : a.off ? 2 : 3', 'a.on ? 1 : !a.on && b.up ? 2 : 3', 'a.on ? 1 : !a.on ? 2 : 3'])
    assert.deepEqual(flags(`${two} (${chain})\n`), [], chain)
})

// Breaks: take signs that a loop gathers for one state; or leave out flags that something else sets too, that no loop gathers, or that stand beside such signs.
test('signs that a loop gathers are no state', () => {
  const why = (sets) => `export const why = (error: { name: string; cause?: any }, codes: number[], status?: number) => {\n  let late = false\n  let poor = false\n  ${sets}\n  return late ? 'late' : status ? 'http' : poor ? 'poor' : 'other'\n}\n`
  const signs = "late ||= cause.name === 'Late'; poor ||= cause.name === 'Poor'"
  const chain = `for (let cause = error; cause; cause = cause.cause) { ${signs} }`
  for (const gathers of [
    chain,
    `let cause = error; while (cause) { ${signs}; cause = cause.cause }`,
    'for (const code of codes) { late ||= code === 1; if (code > 1) poor ||= code === 2 }',
    'codes.forEach((code) => { late ||= code === 1; poor ||= code === 2 })',
  ])
    assert.deepEqual(flags(why(gathers)), [], gathers)
  for (const sets of [
    `${chain}\n  if (status) { late = false; poor = true }`,
    "late ||= error.name === 'Late'; poor ||= error.name === 'Poor'",
    'const hear = (code: number) => { late ||= code === 1; poor ||= code === 2 }; hear(codes[0])',
  ])
    assert.equal(flags(why(sets)).length, 1, sets)
  const beside = `export const why = (codes: number[], page: { shut: boolean; idle: boolean }) => {\n  let late = false\n  for (const code of codes) late ||= code === 1\n  return late ? 'late' : page.shut ? 'shut' : page.idle ? 'idle' : 'other'\n}\n`
  assert.deepEqual(flags(beside), ['a.tsx:4 `page.shut`, `page.idle` are asked one after the other'])
})

// Breaks: take a cause and its result for one state; or leave out flags of which one is the other's opposite, denies the other, or is worked out of nothing else.
test('a flag worked out of another one and of something besides is no state with it, unless it denies it', () => {
  const snap = (sets) => `export function snap(page: { zoomed: boolean; left: boolean }) {\n  let focus = false\n  let can = false\n  const update = () => {\n    ${sets}\n  }\n  const typed = () => {\n    focus = true\n    can = false\n  }\n  return { update, typed, can: () => can }\n}\n`
  for (const sets of ['can = focus || page.zoomed', 'can = focus && !page.zoomed', 'can = !focus || page.zoomed', 'can = !(focus && page.zoomed)', 'const fits = page.left && focus; can = !!fits'])
    assert.deepEqual(flags(snap(sets)), [], sets)
  const denies = ['const fits = page.left && !focus; can = !!fits && !page.zoomed', 'can = !focus && !page.zoomed', 'can = !(focus || page.zoomed)', 'can = Boolean(page.left && !focus)']
  for (const sets of ['can = !focus', 'const free = !focus; can = Boolean(free)', 'can = !page.zoomed', ...denies])
    assert.deepEqual(flags(snap(sets)), ['a.tsx:8 `focus`, `can` are set against each other'], sets)
  const card = (sets) => `import { useState } from 'react'\nexport function Card({ ok }: { ok: boolean }) {\n  const [loading, setLoading] = useState(false)\n  const [failed, setFailed] = useState(false)\n  const load = () => {\n    setLoading(true)\n    setFailed(false)\n  }\n  const end = () => {\n    ${sets}\n  }\n  return <p onClick={load} onBlur={end}>card</p>\n}\n`
  assert.deepEqual(flags(card('setFailed(!ok)')), ['a.tsx:6 `loading`, `failed` are set against each other'])
  assert.deepEqual(flags(card('setFailed(!loading && !ok)')), ['a.tsx:6 `loading`, `failed` are set against each other'])
  assert.deepEqual(flags(card('setFailed(loading && !ok)')), [])
  const three = 'export function load(ok: boolean) {\n  let loading = false\n  let failed = false\n  let idle = true\n  const begin = () => {\n    loading = true\n    failed = false\n    idle = false\n  }\n  const end = () => {\n    failed = !ok\n    idle = !loading && !failed\n  }\n  return { begin, end, idle: () => idle }\n}\n'
  assert.deepEqual(flags(three), ['a.tsx:6 `loading`, `failed`, `idle` are set against each other'])
})

// Break: end at a flag that has no name.
test('a state of which only the setter is taken is no flag', () => {
  assert.deepEqual(flags("import { useState } from 'react'\nexport function Card() {\n  const [, setCopied] = useState(false)\n  const copy = () => {\n    setCopied(true)\n  }\n  return <p onClick={copy}>copy</p>\n}\n"), [])
})

// Breaks: ask about flags that one condition joins, each a thing of its own, or about names worked out of others.
test('flags that one condition joins are left alone', () => {
  assert.deepEqual(flags('export const rests = (page: { calm: boolean; shown: boolean; near: boolean }) => {\n  if (page.calm || !page.shown || !page.near) return true\n  return false\n}\n'), [])
  assert.deepEqual(flags('export const plain = (query: { gets: boolean; held: boolean }) => !query.gets && !query.held\n'), [])
  assert.deepEqual(flags("export const size = (n: number) => {\n  const small = n < 1\n  const large = n > 9\n  return small ? 's' : large ? 'l' : 'm'\n}\n"), [])
})

// Breaks: miss a method's loop, or a search in one; or ask about the loop over what each item holds, or one that runs beside.
test('a loop over the same data in its own loop is found', () => {
  const list = 'declare const runs: { at: number; of: number[] }[]\ndeclare const others: number[]\n'
  assert.deepEqual(loops(`${list}export const last = runs.filter((run) => !runs.some((later) => later.at > run.at))\n`), ['a.ts:3 `runs` is gone through once for each of its own items'])
  assert.deepEqual(loops(`${list}for (const one of others) if (others.indexOf(one) > 0) one\n`), ['a.ts:3 `others` is gone through once for each of its own items'])
  assert.deepEqual(loops(`${list}for (const run of runs) for (const one of run.of) others.map((other) => other + one)\nruns.map((run) => run.at)\n`), [])
})

// Breaks: follow no function to the request; tell each request of one loop by itself; or ask about those that run side by side.
test('a request in a loop is found through the functions that send it', () => {
  const load = 'const load = async (id: number) => (await fetch(`/r/${id}`)).json()\nconst read = (id: number) => load(id)\n'
  assert.deepEqual(requests(`${load}export const all = async (ids: number[]) => {\n  for (const id of ids) {\n    await read(id)\n    await load(id)\n  }\n}\n`), [
    'a.ts:5 `read`, `load` run once for each item and reach `fetch`',
  ])
  assert.deepEqual(requests("export const all = async (ids: number[]) => {\n  for (const id of ids) await fetch(`/r/${id}`)\n}\n"), ['a.ts:2 `fetch` runs once for each item'])
  assert.deepEqual(requests(`${load}export const all = (ids: number[]) => Promise.all(ids.map((id) => read(id)))\n`), [])
})

/** What is known of packages: a project's own rows, then the others. */
const KNOWN = [
  [{ name: 'heron', calls: [] }],
  [
    { name: 'heron', calls: ['ask'] },
    { name: 'gull', calls: ['default', 'ask', 'join', 'query'], gives: ['join'], sends: ['write'] },
    { name: '@shore/*', calls: [] },
    { name: '@shore/tern-*', calls: ['send'] },
  ],
].map((rows) => rows.map((row) => ({ gives: [], sends: [], ...row })))
const NEEDS = JSON.stringify({ name: 'shore', dependencies: { gull: '1', heron: '1', crab: '1', '@shore/tern-east': '1', '@shore/sand': '1', shore: '1' } })
/** What a file with `lines` gives, whose function goes over `ids` with `body`: each find of `lint` without its place. */
const packaged = (lint, lines, body, more = {}) =>
  finds(lint, { 'package.json': NEEDS, 'a.ts': `${lines}\nexport const all = async (ids: number[]) => {\n  for (const id of ids) ${body}\n}\n`, ...more }, KNOWN).map((one) => one.replace(/^\S+ /, ''))

// Breaks: name a loop of writes, or a read of an item that the same turn writes; or leave out a function that reads and writes where no
// read stands above it, a read of what no turn changes, a second write, or a read of what a write answered. Or: name a read before a
// write that takes what the last turn's gave.
test('a loop that has to ask in turn is no find', () => {
  const lines = `import { ask, write } from 'gull'
declare const other: number
let last = 0
const change = async (id: number) => { if (id) await write(id) }
const settle = async (id: number) => { await write(id); await ask(id) }`
  const asks = (body) => packaged('ask-in-loop', lines, `{ ${body} }`)
  for (const body of ['await write(id)', 'await change(id)', 'await ask(id); await write(id)', 'const to = id + 1; await ask(to); await change(to)', 'await ask(id); await settle(id)', 'await write(await ask(id))', 'await ask(id); last = await write(id, last)'])
    assert.deepEqual(asks(body), [], body)
  const settles = ['`settle` runs once for each item and reaches `ask`']
  for (const body of ['await settle(id)', 'await ask(id); await change(id); await settle(id)']) assert.deepEqual(asks(body), settles, body)
  for (const body of ['await ask(other); await write(id)', 'const sent = await write(id); await ask(sent)']) assert.deepEqual(asks(body), ['`ask` runs once for each item'], body)
  assert.deepEqual(asks('await settle(id); await ask(id)'), ['`settle`, `ask` run once for each item'])
})

// Breaks: know a package by nothing but a declaration; lose it where a name is changed, a value is made, handed on, kept in a
// field or in another file, or where a type alone names it; or miss a call of the package itself, or of a template.
test('a call of a package that asks is found by the import that brings it', () => {
  const asks = (lines, body, more) => packaged('ask-in-loop', lines, body, more)
  const found = (name) => [`\`${name}\` runs once for each item`]
  assert.deepEqual(asks("import gull from 'gull'", 'await gull(id)'), found('gull'))
  assert.deepEqual(asks("import * as birds from 'gull/east'", 'await birds.ask(id)'), found('ask'))
  assert.deepEqual(asks("import { ask as call } from 'gull'", 'await call(id)'), found('ask'))
  assert.deepEqual(asks("import { ask } from 'gull'", 'await ask`${id}`'), found('ask'))
  assert.deepEqual(asks("const { ask } = require('gull')", 'await ask(id)'), found('ask'))
  assert.deepEqual(asks("const gull = await import('gull')", 'await gull.ask(id)'), found('ask'))
  assert.deepEqual(asks("import { Gull } from 'gull'\nconst one = new Gull({})", 'await one.nest.query(id)'), found('query'))
  assert.deepEqual(asks("import { one } from './one'", 'await one.query(id)', { 'one.ts': "import { Gull } from 'gull'\nexport const one = new Gull()\n" }), found('query'))
  assert.deepEqual(asks("import type { Gull } from 'gull'\nconst through = async (one: Gull, id: number) => await one.query(id)\ndeclare const own: Gull", 'await through(own, id)'), ['`through` runs once for each item and reaches `query`'])
  const made = "import { Gull } from 'gull'\nconst open = (at: string) => {\n  if (at) return new Gull(at)\n  return undefined\n}\n"
  assert.deepEqual(asks(`${made}const one = open('a')`, 'await one.query(id)'), found('query'))
  assert.deepEqual(asks("import { Gull } from 'gull'\nconst open = () => new Gull()", 'await open().query(id)'), found('query'))
  assert.deepEqual(asks(`${made}type Open = Awaited<ReturnType<typeof open>>\ndeclare const one: Open`, 'await one.query(id)'), found('query'))
  assert.deepEqual(asks("import type { Gull } from 'gull'\nconst open = async (): Promise<Gull> => JSON.parse('')\nconst one = await open()", 'await one.query(id)'), found('query'))
  const store = "import { Gull } from 'gull'\nclass Store {\n  constructor(private one: Gull) {}\n  async load(id: number) { await this.one.query(id) }\n}\ndeclare const store: Store"
  assert.deepEqual(asks(store, 'await store.load(id)'), ['`load` runs once for each item and reaches `query`'])
})

// Breaks: lose a client where one of two is taken, a file hands it on, an object, a type or a class has it as a part, or a call
// that asks gives it.
test('a client is known by each way to hand it on', () => {
  const type = "import type { Gull } from 'gull'\n"
  const made = "import { Gull } from 'gull'\n"
  const queries = (lines, one = 'one', more = {}) => assert.deepEqual(packaged('ask-in-loop', lines, `await ${one}.query(id)`, more), ['`query` runs once for each item'], lines)
  queries(`${made}declare const kept: { one?: Gull }\nconst one = kept.one ?? new Gull()`)
  queries(`${made}declare const kept: any\nconst one = kept.one || new Gull()`)
  queries(`${made}declare const kept: any\nconst first = new Gull()\nconst one = first ?? kept.one`)
  queries(`${made}declare const kept: any\nconst one = (kept.one ??= new Gull())`)
  queries(`${made}declare const kept: any\nconst one = (kept.one ||= new Gull())`)
  queries(`${made}declare const kept: any\nconst one = (kept.one = new Gull())`)
  queries(`${made}declare const far: boolean\nconst one = far ? new Gull(1) : undefined`, 'one!')
  queries(`${made}declare const far: boolean\nconst one = far ? undefined : new Gull(1)`, 'one!')
  queries(`${made}let kept: Gull | undefined\nconst open = () => {\n  kept = kept ?? new Gull()\n  return kept\n}`, 'open()')
  queries(`${type}declare const one: Gull & { far: boolean }`)
  queries("import { Bird } from './one'\nconst one = new Bird()", 'one', { 'one.ts': "export { Gull as Bird } from 'gull'\n" })
  queries("import { Gull } from './one'\nconst one = new Gull()", 'one', { 'one.ts': "import { Gull } from 'gull'\nexport { Gull }\n" })
  queries("import one from './one'", 'one', { 'one.ts': `${made}export default new Gull()\n` })
  queries("import gull = require('gull')\nconst one = new gull.Gull()")
  const wants = `${type}interface Wants { one: Gull }\n`
  queries(`${wants}declare const wants: Wants`, 'wants.one')
  queries(`${wants}declare const wants: Wants\nconst { one } = wants`)
  queries(`${wants}declare const wants: Wants\nconst { one: other } = wants`, 'other')
  queries(`${made}const has = { one: new Gull() }`, 'has.one')
  queries(`${made}const one = new Gull()\nconst has = { one }`, 'has.one')
  queries(`${made}class Bird extends Gull {}\nconst one = new Bird()`)
  queries("import Gull from 'gull'\nconst one = new Gull()")
  queries(`${type}interface Bird extends Gull { far: boolean }\ndeclare const one: Bird`)
  queries(`${type}declare const kept: any\nconst one = kept.one as Gull`)
  queries(`${type}declare const one: (Gull | undefined)[] | (Gull | undefined)`, 'one!')
  queries(`${made}const all = new Gull()\ntype Bird = typeof all\ndeclare const one: Bird`)
  queries(`${made}const all = { one: new Gull() }\ndeclare const one: typeof all.one`)
  queries(`${type}class Birds { get one(): Gull { return JSON.parse('') } }\ndeclare const birds: Birds`, 'birds.one')
  const own = `${made}class Bird extends Gull {\n  async load(id: number) { await this.query(id) }\n}\nconst one = new Bird()`
  assert.deepEqual(packaged('ask-in-loop', own, 'await one.load(id)'), ['`load` runs once for each item and reaches `query`'])
  queries(`${made}const all = new Gull()\nconst one = await all.join()`)
  queries(`${made}const one = await new Gull().join()`, "one.nest('a')")
})

// Breaks: read no package where the type itself imports it; take a name of a file of the project for one of a package; or lose
// what `typeof` gives by its own name.
test('a client typed by an import type is known', () => {
  const query = (one, type, more = {}) => assert.deepEqual(packaged('ask-in-loop', `declare const ${one.split(/[.(]/)[0]}: ${type}`, `await ${one}.query(id)`, more), ['`query` runs once for each item'], type)
  query('one', "import('gull').Gull")
  query('one', "import('gull/east').Birds.Gull")
  query('one', "Promise<import('gull').Gull> | import('gull').Gull")
  query('has.one', "{ one: import('gull').Gull }")
  query('gull', "typeof import('gull')")
  query('one', "import('./one').Bird", { 'one.ts': "export type { Gull as Bird } from 'gull'\n" })
  for (const type of ["typeof import('gull').ask", "typeof import('gull').far.ask"])
    assert.deepEqual(packaged('ask-in-loop', `declare const call: ${type}`, 'await call(id)'), ['`ask` runs once for each item'], type)
  const crab = packaged('ask-not-known', "declare const one: import('crab').Crab", 'await one.dig(id)')
  assert.deepEqual(crab, ['`dig` of `crab`'])
  assert.deepEqual(packaged('ask-in-loop', "declare const one: import('./one').Gull", 'await one.query(id)', { 'one.ts': 'export interface Gull { query(id: number): Promise<number> }\n' }), [])
})

// Break: read a type in a comment of JavaScript for a comment alone.
test('a client typed in a JSDoc line is known', () => {
  const loop = (above) => `${above}\nexport async function all(one, ids) {\n  for (const id of ids) await one.query(id)\n}\n`
  const lines = [
    "/** @param {import('gull').Gull} one @param {number[]} ids */",
    "/** @typedef {import('gull').Gull} Bird */\n/** @param {Bird} one @param {number[]} ids */",
    "/** @import { Gull } from 'gull' */\n/** @param {Gull} one @param {number[]} ids */",
  ]
  for (const line of lines) {
    const found = finds('ask-in-loop', { 'package.json': NEEDS, 'a.js': loop(line) }, KNOWN)
    assert.deepEqual(found.map((one) => one.replace(/^\S+ /, '')), ['`query` runs once for each item'], line)
  }
})

// Breaks: take a name out of a value for a call of the package itself, or a method of the project's own for one of the package that
// its class extends.
test('a call goes by the name that the package gave it', () => {
  const both = (lines, body) => ['ask-in-loop', 'ask-not-known'].flatMap((lint) => packaged(lint, lines, body))
  assert.deepEqual(both("import { open } from 'crab'\nconst { dig } = open()", 'await dig(id)'), ['`dig` of `crab`'])
  assert.deepEqual(both("import { Gull } from 'gull'\nconst { query } = new Gull()", 'await query(id)'), ['`query` runs once for each item'])
  assert.deepEqual(both("import { Gull } from 'gull'\nconst query = new Gull().query", 'await query(id)'), ['`query` runs once for each item'])
  assert.deepEqual(both("import gull from 'gull'\nconst { isLost } = gull.nest()", 'await isLost(id)'), [])
  assert.deepEqual(both("import { Gull } from 'gull'\nclass Bird extends Gull {\n  async ask(id: number) { return id }\n}\nconst one = new Bird()", 'await one.ask(id)'), [])
})

// Break: read nothing of a project for one import that names no string, as in a template or where the quotes are forgotten.
test('an import that names no string leaves the rest to be read', () => {
  const lines = ['import crab from {{name}}', 'import crab from crab.json', 'export { crab } from a.b', 'import crab = require(a.b)']
  for (const line of lines) {
    const more = { 'one.ts': `${line}\nexport const dig = async () => await crab.dig()\n` }
    assert.deepEqual(packaged('ask-in-loop', "import gull from 'gull'", 'await gull.ask(id)', more), ['`ask` runs once for each item'], line)
  }
})

// Breaks: follow a function whose written type names its own result until nothing of the project is read.
test('a type that leads back to itself comes from nowhere', () => {
  const lines = (one, two) => `function one(id: number): ReturnType<typeof ${one}> { return null as never }\nfunction two(id: number): ReturnType<typeof ${two}> { return null as never }`
  assert.deepEqual(packaged('ask-in-loop', lines('one', 'two'), 'await one(id).query(id)'), [])
  assert.deepEqual(packaged('ask-in-loop', lines('two', 'one'), 'await one(id).query(id)'), [])
})

// Breaks: take what a server answered for the package that asked it; name another call of a package that is known; or go by
// our rows before the project's, or by the shorter of two names that fit.
test('a call that is known to ask nobody is right as it is', () => {
  const both = (lines, body) => ['ask-in-loop', 'ask-not-known'].flatMap((lint) => packaged(lint, lines, body))
  assert.deepEqual(both("import gull from 'gull'\nconst rows = await gull.ask(0)", 'await rows.ask(id)'), [])
  assert.deepEqual(both("import gull from 'gull'", 'await gull.nest(id)'), [])
  assert.deepEqual(both("import heron from 'heron'", 'await heron.ask(id)'), [])
  assert.deepEqual(both("import sand from '@shore/sand'", 'await sand.send(id)'), [])
  assert.deepEqual(both("import tern from '@shore/tern-east'", 'await tern.send(id)'), ['`send` runs once for each item'])
})

// Breaks: say nothing of a package that nobody told of; name one twice, one that no loop waits for, one beside a call that is
// known to ask, one that the project needs nowhere, as a folder of its own or a part of Node, or the project itself.
test('a package that nobody knows is named once where a loop waits for it', () => {
  const unknown = (lines, body) => packaged('ask-not-known', lines, body)
  const crab = "import crab from 'crab'\nimport gull from 'gull'\nconst through = async (id: number) => await crab.dig(id)"
  assert.deepEqual(unknown(crab, 'await crab.dig(id)'), ['`dig` of `crab`'])
  assert.deepEqual(unknown(crab, 'await through(id)'), ['`dig` of `crab`'])
  assert.deepEqual(unknown(crab, '{ await crab.dig(id); await crab.walk(id) }'), ['`dig` of `crab`'])
  assert.deepEqual(unknown(crab, '{ const dug = crab.dig(id); await null; void dug }'), [])
  assert.deepEqual(unknown(crab, '{ await crab.dig(id); await gull.ask(id) }'), [])
  for (const from of ['src/sand', 'node:fs/promises', 'shore', '@/sand']) assert.deepEqual(unknown(`import sand from '${from}'`, 'await sand.dig(id)'), [], from)
})

/** What the lint of requests says of a loop over `ids` that runs `body`, with `above` in the lines before it. */
const looped = (body, above = '', first = '') =>
  requests(
    `${first}declare const ids: number[]\ndeclare const show: (text: unknown) => void\nconst ask = async (id: number, after?: string) => (await fetch(\`/r/\${id}?\${after}\`)).json()\nexport const all = async () => {\n  let last: string | undefined\n${above}  for (const id of ids) {\n${body}  }\n  return last\n}\n`,
  ).length

// Breaks: take a method at its object for another than at its class.
test('a request in a loop is found through the method that sends it', () => {
  const store = 'class Store {\n  async load(id: number) { return fetch(`/r/${id}`) }\n}\nconst store = new Store()\n'
  assert.equal(looped('    await store.load(id)\n', '', store), 1)
})

// Breaks: ask about a request that the loop leaves to itself, in each way to leave it; or pass over one that it waits for later.
test('a loop that waits for no request is right as it is', () => {
  assert.equal(looped('    void ask(id)\n'), 0)
  assert.equal(looped('    ask(id).then(show)\n    await null\n'), 0)
  assert.equal(looped('    void (async () => show(await ask(id)))()\n'), 0)
  assert.equal(looped('    ids.map((one) => ask(one))\n'), 0)
  assert.equal(looped('    const own = ask(id)\n    show(await own)\n'), 1)
  assert.equal(looped('    await ask(id).then((own) => show(own))\n'), 1)
})

// Breaks: ask about a loop that an answer ends, or whose next request says what the last one gave; or take the end of a loop
// inside it, what ends it before the request, or a name that is the loop's own for one.
test('a loop whose next request hangs on the last answer is right as it is', () => {
  assert.equal(looped('    const own = await ask(id)\n    if (own.full) return\n'), 0)
  assert.equal(looped('    if ((await ask(id)).full) break\n'), 0)
  assert.equal(looped('    if (id === 0) continue\n    return await ask(id)\n'), 0)
  assert.equal(looped('    const own = await ask(id, last)\n    last = own.next\n'), 0)
  assert.equal(looped('    if (id === 0) return\n    show(await ask(id))\n'), 1)
  assert.equal(looped('    const own = await ask(id)\n    for (const one of own) if (one) break\n'), 1)
  assert.equal(looped('    const own = await ask(id)\n    last = own.next\n'), 1)
  assert.equal(looped("    let part = ''\n    part = String(id)\n    show(await ask(id, part))\n"), 1)
})

// Breaks: take a comment for an answer, at the loop or at the request.
test('a comment above a loop silences nothing', () => {
  assert.equal(looped('    show(await ask(id))\n', '  // The server takes one at a time.\n'), 1)
  assert.equal(looped('    // The server takes one at a time.\n    show(await ask(id))\n'), 1)
})

// Breaks: name what is imported, what a file gives that nothing here loads, or a function that its own file uses.
test('what nobody uses is named', () => {
  const main = "import { used } from './lib.js'\nexport const main = used()\n"
  const lib = 'export function used() { return own() }\nexport const own = () => 1\nexport function left() { return left }\nexport type Shape = { a: 1 }\n'
  assert.deepEqual(unused({ 'main.ts': main, 'lib.ts': lib }), ['lib.ts:3 nobody uses `left`', 'lib.ts:4 nobody uses `Shape`'])
})

// Break: ask to take out what a `catch` or a loop at the top of a file has to name.
test('the variable of a loop or a catch is asked about nowhere', () => {
  const low = "import './low'\ntry { low() } catch (failure) { low() }\nfor (const step of [1, 2]) low()\nfor (const key in {}) low()\nfunction low() {}\nconst left = 1\n"
  assert.deepEqual(unused({ 'main.ts': low, 'low.ts': 'export {}\n' }), ['main.ts:6 nobody uses `left`'])
})

// Break: ask about a function once for each of its forms.
test('a function of several forms is named once', () => {
  const lib = 'export const used = 1\nfunction gone(a: string): void\nfunction gone(a: number): void\nfunction gone(a: unknown) {}\n'
  assert.deepEqual(unused({ 'main.ts': "import { used } from './lib'\nused\n", 'lib.ts': lib }), ['lib.ts:2 nobody uses `gone`'])
})

// Break: ask about what a page of HTML may call by its name.
test('a script that is no module gives its names to each page', () => {
  const page = '<script src="old.js"></script>\n<button onclick="save()">Save</button>\n'
  assert.deepEqual(unused({ 'old.js': 'function save() {}\nconst kept = 1\n', 'old.html': page }), [])
})

// Breaks, each in turn: miss an import under another name, one of all names, one that a call makes late and takes apart, a
// module that is handed on whole, a file that a text names, one that gives on what another holds, one that a package hands
// out, or one that a page of another language loads.
test('each way to use a name counts', () => {
  const files = {
    'main.ts':
      "import { a as b } from './a'\nimport * as all from './all'\nimport * as whole from './whole'\nimport { deep } from './given'\nconst taken = async () => {\n  const { two } = await import('./late')\n  return two\n}\nexport default [b, all.one, { whole }, deep, taken, () => import('./page'), new URL('beside.js', import.meta.url)]\n",
    'a.ts': 'export const a = 1\n',
    'all.ts': 'export const one = 1\n',
    'whole.ts': 'export const three = 1\n',
    'late.ts': 'export const two = 1\n',
    'page.ts': 'export default function Page() {}\n',
    'beside.js': 'export const beside = 1\n',
    'given.ts': "export { deep } from './deep'\n",
    'deep.ts': 'const deep = 1\nexport { deep }\n',
    'package.json': '{ "exports": { ".": { "default": "./dist/index.js" } } }',
    'src/index.ts': 'export const given = 1\n',
    'src/index.test.ts': "import './index'\nimport '../said'\n",
    'said.ts': 'export const said = 1\n',
    'page.astro': "---\nimport { said } from './said'\n---\n",
  }
  assert.deepEqual(unused(files), [])
  assert.deepEqual(unused({ ...files, 'all.ts': 'export const one = 1\nexport const more = 1\n' }), ['all.ts:2 nobody uses `more`'])
})

// Break: take a file that the project's own settings name by an alias for one that nobody loads.
test('an alias of a folder leads to its file', () => {
  const files = {
    'tsconfig.json': '{ "compilerOptions": { "paths": { "@/*": ["./src/*"] } } }',
    'main.ts': "import { used } from '@/used'\nused()\n",
    'src/used.ts': 'export const used = () => 1\nexport const left = 1\n',
  }
  assert.deepEqual(unused(files), ['src/used.ts:2 nobody uses `left`'])
})

// Break: ask about what a program wrote, whose lines nobody reads.
test('a packed file is left alone', () => {
  assert.deepEqual(told({ 'a.js': `const spare = 1;${'spare;'.repeat(200)}\nconst left = 1\nexport {}` }).finds, [])
})

// Breaks: give a name inside a function; name a constant's lines for a function's; or leave out the parts of a class or a type.
test('each declaration is named with its lines', () => {
  const text =
    'export const low = 1\nexport const top = () => {\n  const inner = low\n  return inner\n}\nclass Train {\n  seats = 2\n  depart() {\n    return top()\n  }\n  stop = () => {\n    this.depart()\n  }\n}\ntype Stop = {\n  place: string\n  open: (at: number) => void\n}\n'
  assert.deepEqual(names('src/a.ts', { 'package.json': '{"name": "rail", "version": "1.0.0"}', 'src/a.ts': text }), [
    '1:0 1-19 rail 1.0.0 src/`a.ts`/',
    '1:13 1-1 rail 1.0.0 src/`a.ts`/low.',
    '2:13 2-5 rail 1.0.0 src/`a.ts`/top().',
    '3:16 rail 1.0.0 src/`a.ts`/low.',
    '6:6 6-14 rail 1.0.0 src/`a.ts`/Train#',
    '7:2 7-7 rail 1.0.0 src/`a.ts`/Train#seats.',
    '8:2 8-10 rail 1.0.0 src/`a.ts`/Train#depart().',
    '9:11 rail 1.0.0 src/`a.ts`/top().',
    '11:2 11-13 rail 1.0.0 src/`a.ts`/Train#stop().',
    '12:9 rail 1.0.0 src/`a.ts`/Train#depart().',
    '15:5 15-18 rail 1.0.0 src/`a.ts`/Stop#',
    '16:2 16-16 rail 1.0.0 src/`a.ts`/Stop#place.',
    '17:2 17-17 rail 1.0.0 src/`a.ts`/Stop#open().',
  ])
})

// Breaks: end at the import instead of what it names; miss the file that is loaded, by code or by a type; or miss what is taken
// out of `import()`.
test('a name from another file means what stands there', () => {
  const files = {
    'low.mjs': 'export const low = () => 1\n',
    'top.mjs': "import { low as down } from './low.mjs'\ndown()\nconst late = async () => {\n  const { low } = await import('./low.mjs')\n  low()\n}\n",
    'type.ts': "export let all: typeof import('./low.mjs')\n",
  }
  const met = (file) => names(file, files).filter((one) => one.includes('low.mjs'))
  assert.deepEqual(met('top.mjs'), ['1:9 . . `low.mjs`/low().', '1:16 . . `low.mjs`/low().', '2:0 . . `low.mjs`/low().', '4:10 . . `low.mjs`/low().', '5:2 . . `low.mjs`/low().', '1:28 . . `low.mjs`/', '4:31 . . `low.mjs`/'])
  assert.deepEqual(met('type.ts'), ['1:30 . . `low.mjs`/'])
})

// Breaks: miss the parts of a type where an object gives them, a pattern takes them, or a tag of JSX or another type names them.
test('the parts of a type are met where they are given and taken', () => {
  const text = 'type Train = { depart: () => void }\nconst made = (): Train | undefined => ({ depart: () => {} })\nconst run = () => {\n  const { depart: go } = made()!\n  go()\n}\nconst Seat = (props: Train) => null\nconst shown = () => <Seat depart={run} />\ntype Way = Train["depart"]\n'
  const met = names('a.tsx', { 'a.tsx': text }).filter((one) => one.endsWith('depart().'))
  assert.deepEqual(met, ['1:15 1-1 . . `a.tsx`/Train#depart().', '2:41 . . `a.tsx`/Train#depart().', '4:10 . . `a.tsx`/Train#depart().', '4:18 . . `a.tsx`/Train#depart().', '5:2 . . `a.tsx`/Train#depart().', '8:26 . . `a.tsx`/Train#depart().', '9:17 . . `a.tsx`/Train#depart().'])
})

// Breaks: leave out the project's own packages, whose builds are not there; or read one part of a package for all of it.
test('a package of the project leads to its source', () => {
  const files = {
    'low/package.json': '{"name": "@rail/low", "exports": {".": {"types": "./dist/index.d.ts", "default": "./dist/index.js"}, "./deep": "./dist/deep.js"}}',
    'low/src/index.ts': 'export const low = 1\n',
    'low/src/deep.ts': 'export const deep = 2\n',
    'old/package.json': '{"name": "old"}',
    'old/index.js': 'export const old = 3\n',
    'top/package.json': '{"name": "@rail/top"}',
    'top/top.ts': "import { low } from '@rail/low'\nimport { deep } from '@rail/low/deep'\nimport { old } from 'old'\nexport const all = [low, deep, old]\n",
  }
  const met = names('top/top.ts', files).filter((one) => one.startsWith('4:'))
  assert.deepEqual(met.slice(1), ['4:20 @rail/low . low/src/`index.ts`/low.', '4:25 @rail/low . low/src/`deep.ts`/deep.', '4:31 old . old/`index.js`/old.'])
})

const PATHS = '{ "compilerOptions": { "paths": { "@/*": ["./src/*"] } } }'
/** A package in `folder` with the settings `says`, whose script takes `used` and leaves `left`. */
const pack = (folder, says, from = '@/lib') => ({
  [`${folder}/tsconfig.json`]: says,
  [`${folder}/src/main.ts`]: `import { used } from '${from}'\nused()\n`,
  [`${folder}/src/lib.ts`]: 'export const used = () => 1\nexport const left = 1\n',
})
const LEFT = (folder) => `${folder}/src/lib.ts:2 nobody uses \`left\``
/** What `depart` at the end of the first line of `file` means. */
const depart = (file, files) => names(file, files).filter((one) => one.startsWith('1:9')).map((one) => one.split(' ').at(-1))

// Break: read the settings at the top alone.
test('each package goes by its own settings', () => {
  const files = { ...pack('a', PATHS), ...pack('b', PATHS) }
  assert.deepEqual(unused(files), [LEFT('a'), LEFT('b')])
})

// Breaks, each in turn: ask the settings at the top where those of the package lead nowhere; or those of a package that the
// top refers to for a script outside it.
test('the settings at the top say nothing of a package with its own', () => {
  const files = {
    'tsconfig.json': PATHS,
    'src/util.ts': 'export const depart = 1\n',
    'low/tsconfig.json': '{}',
    'low/main.ts': "import { depart } from '@/util'\ndepart\n",
  }
  assert.deepEqual(depart('low/main.ts', files), [])
  assert.deepEqual(depart('low/main.ts', { ...files, 'low/tsconfig.json': '{ "extends": "../tsconfig.json" }' }), ['src/`util.ts`/depart.'])
  // Nor do those of a package say anything of what stands outside it.
  const outside = { 'tsconfig.json': '{ "files": [], "references": [{ "path": "./low" }] }', 'low/tsconfig.json': PATHS, 'low/src/util.ts': files['src/util.ts'], 'main.ts': files['low/main.ts'] }
  assert.deepEqual(depart('main.ts', outside), [])
})

// Break: leave the source of an own package unknown where the settings at the top alone name it.
test('an own package is known by the settings at the top', () => {
  const files = {
    'tsconfig.json': '{ "compilerOptions": { "paths": { "@rail/low": ["./low/main.ts"] } } }',
    'low/package.json': '{ "name": "@rail/low", "exports": "./dist/dev/index.js" }',
    'low/main.ts': 'export const depart = 1\n',
    'shown/tsconfig.json': '{}',
    'shown/a.ts': "import { depart } from '@rail/low'\ndepart\n",
  }
  assert.deepEqual(depart('shown/a.ts', files), ['low/`main.ts`/depart.'])
})

// Break: take the library that the settings at the top name for that of every package.
test('a request is known whatever library the settings name', () => {
  const files = { 'tsconfig.json': '{ "compilerOptions": { "lib": ["ES2022"] } }', 'web/a.ts': 'export const all = async (ids: string[]) => {\n  for (const id of ids) await fetch(id)\n}\n' }
  assert.equal(finds('ask-in-loop', files).length, 1)
})

// Breaks, each in turn: leave out `references`; or ask only the outer file for a script that none of them holds.
test('settings that others stand beside are read with them', () => {
  const app = '{ "include": ["src"], "exclude": ["src/main.ts"], "compilerOptions": { "paths": { "@/*": ["./src/*"] } } }'
  const files = {
    ...pack('a', '{ "files": [], "references": [{ "path": "./tsconfig.node.json" }, { "path": "./tsconfig.app.json" }] }'),
    'a/tsconfig.node.json': '{ "files": ["vite.config.ts"], "compilerOptions": { "paths": { "@/*": ["./tools/*"] } } }',
    'a/tools/lib.ts': 'export const used = () => 2\n',
    'a/vite.config.ts': '',
  }
  // The settings that hold the script win over the first ones that would lead somewhere.
  const held = { ...files, 'a/tsconfig.app.json': app.replace(', "exclude": ["src/main.ts"]', '') }
  assert.deepEqual(unused(held), [LEFT('a')])
  // Nobody holds it: the first that leads somewhere.
  const { 'a/tools/lib.ts': _, ...loose } = { ...files, 'a/tsconfig.app.json': app }
  assert.deepEqual(unused(loose), [LEFT('a')])
  // So it is for a script below the settings at the top.
  const top = {
    'tsconfig.json': '{ "files": [], "references": [{ "path": "./tsconfig.app.json" }] }',
    'tsconfig.app.json': app,
    'src/util.ts': 'export const depart = 1\n',
    'src/main.ts': "import { depart } from '@/util'\ndepart\n",
  }
  assert.deepEqual(depart('src/main.ts', top), ['src/`util.ts`/depart.'])
})

// Break: leave a test beside the code to the settings of the code, which do not hold it.
test('settings that stand elsewhere say what they hold', () => {
  const files = {
    'src/tsconfig.json': '{ "exclude": ["*.test.ts"] }',
    'src/a.test.ts': "import { depart } from '~test/util'\ndepart\n",
    'test/tsconfig.json': '{ "include": [".", "../src"], "compilerOptions": { "paths": { "~test/*": ["./*"] } } }',
    'test/util.ts': 'export const depart = 1\n',
  }
  assert.deepEqual(depart('src/a.test.ts', files), ['test/`util.ts`/depart.'])
})

// Break: leave out what a package of the project gives to the settings of another.
test('settings that go on from a package of the project are read', () => {
  const files = {
    ...pack('a', '{ "extends": "@rail/settings/base" }', '~/a/src/lib'),
    'settings/package.json': '{ "name": "@rail/settings" }',
    'settings/base.json': '{ "compilerOptions": { "paths": { "~/*": ["../*"] } } }',
  }
  assert.deepEqual(unused(files), [LEFT('a')])
  // One more file between them.
  const far = { ...files, 'a/tsconfig.json': '{ "extends": "./near.json" }', 'a/near.json': '{ "extends": "@rail/settings/base" }' }
  assert.deepEqual(unused(far), [LEFT('a')])
})

// Break: leave out `baseUrl`, which the compiler no longer reads.
test('a name below the base of the settings leads to its file', () => {
  const says = '{ "compilerOptions": { "baseUrl": "src", "paths": { "@/*": ["*"] } } }'
  assert.deepEqual(unused({ ...pack('a', says), ...pack('b', says, 'lib') }), [LEFT('a'), LEFT('b')])
})

// Breaks, each in turn: tell of no settings; or tell of a package that is not installed where every name leads somewhere.
test('settings that do not read are told, and what they say counts', () => {
  const paths = '"compilerOptions": { "paths": { "@/*": ["./src/*"] } }'
  const files = {
    ...pack('a', `{ "extends": "./made/tsconfig.json", ${paths} }`),
    ...pack('b', `{ ${paths} `),
    ...pack('c', `{ "extends": "@tsconfig/node24", ${paths} }`),
  }
  assert.deepEqual(told(files).broken, ['a/tsconfig.json', 'b/tsconfig.json'])
  assert.deepEqual(unused(files), [LEFT('a'), LEFT('b'), LEFT('c')])
  assert.deepEqual(told(pack('c', '{ "extends": "@tsconfig/node24" }')).broken, ['c/tsconfig.json'])
})

// Breaks, each in turn: name what an import may take whose end is not known: from a file that its name fits, or by the name,
// by one of all, or late; or spare what a file gives to nobody, or what a package of another has the name of.
test('what is taken from an unknown end may be used', () => {
  const lib = 'export const one = 1\nexport const two = 1\nexport const three = 1\nexport const four = 1\nexport const five = 1\nconst left = 1\n'
  const main =
    "import { one as other, left } from '#lib'\nimport * as all from '#lib'\nimport { four } from 'lodash'\nimport { five } from 'node:fs'\nvoid [other, left, all.two, four, five]\nexport const late = async () => {\n  const { three } = await import('#lib')\n  return three\n}\n"
  const files = { 'main.ts': main, 'lib.ts': lib, 'lib.test.ts': "import './lib'\n", 'package.json': '{ "dependencies": { "lodash": "4" } }' }
  assert.deepEqual(unused(files), ['lib.ts:4 nobody uses `four`', 'lib.ts:5 nobody uses `five`', 'lib.ts:6 nobody uses `left`'])
  const button = { 'web/ui/button.tsx': 'export const Button = 1\nexport const Other = 1\nconst left = 1\n', 'web/button.test.ts': "import './ui/button'\n" }
  assert.deepEqual(unused({ ...button, 'web/main.ts': "import Made from '$lib/ui/button'\nMade\n" }), ['web/ui/button.tsx:3 nobody uses `left`'])
})
