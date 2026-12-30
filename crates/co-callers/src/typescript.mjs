// What the compiler of TypeScript knows of a project: each name with what it means, and what the lints find by it.
//
// `node typescript.mjs <typescript> <project> <facts>` reads one JSON object on its standard input: `paths`, those of the
// project's files, and `modules`, what is known of packages: the project's own rows, then ours. It writes one JSON object to the
// file `facts`: `symbols`, the `files` with the names in each, `finds`, `unread` and `broken`. It starts nothing of
// the project and needs none of its packages.

import { readFileSync, writeFileSync } from 'node:fs'
import { isBuiltin } from 'node:module'
import path from 'node:path'
import { pathToFileURL } from 'node:url'

const [, , typescript, root, facts] = process.argv
const load = (file) => import(pathToFileURL(path.join(typescript, 'dist', file)).href)
const { API, SymbolFlags, TypeFlags } = await load('api/sync/api.js')
const ast = await load('ast/index.js')
const { SyntaxKind } = ast
const { version } = JSON.parse(readFileSync(path.join(typescript, 'package.json'), 'utf8'))

const SCRIPT = /\.[cm]?[jt]sx?$/
const DECLARES = /\.d\.[cm]?ts$/
/** How the name of a script may go on where a text names it. */
const ENDS = ['', '.ts', '.tsx', '.js', '.jsx', '.mjs', '.mts', '/index.ts', '/index.tsx', '/index.js', '/index.mjs']
/** How many branches make a chain. */
const CHAIN = 3
/** The methods that call their first argument for each item. */
const EACH = new Set(['every', 'filter', 'find', 'findIndex', 'findLast', 'flatMap', 'forEach', 'map', 'reduce', 'some'])
/** Those that look through all items for one. */
const SEEKS = new Set(['includes', 'indexOf', 'lastIndexOf'])
/** Those that run their arguments once, as a part of whoever calls them. */
const ONCE = new Set(['catch', 'finally', 'then'])
/** The operators that set a variable that is yes or no. */
const SETS = new Set([SyntaxKind.EqualsToken, SyntaxKind.BarBarEqualsToken, SyntaxKind.AmpersandAmpersandEqualsToken, SyntaxKind.QuestionQuestionEqualsToken])
/** What asks a server, by its name in the browser's and Node's own library. */
const ASKS = new Set(['EventSource', 'WebSocket', 'XMLHttpRequest', 'fetch', 'sendBeacon'])

/** The paths of the commit; and the packages that are known, the project's own rows before ours. */
const { paths: given, tests, modules } = JSON.parse(readFileSync(0, 'utf8'))
const TESTS = new Set(tests)
const scripts = given.filter((file) => SCRIPT.test(file) && !DECLARES.test(file))
const paths = new Set(given)
const whole = (file) => path.join(root, file)

/** Each `package.json` that npm would read, by its path. */
const manifests = new Map(
  given
    .filter((file) => path.posix.basename(file) === 'package.json')
    .flatMap((file) => {
      try {
        const says = JSON.parse(readFileSync(whole(file), 'utf8'))
        return says && typeof says === 'object' ? [[file, says]] : []
      } catch {
        return []
      }
    }),
)
const known = new Set(scripts)
/** The script that `name` means in the file `from`. */
const found = (from, name) => {
  const base = path.posix.normalize(path.posix.join(path.posix.dirname(from), name.split(/[?#]/)[0]))
  return ENDS.map((end) => base + end).find((one) => known.has(one))
}
/** The script that a package gives as `value`: what a build writes comes from the source beside it. */
const sourceOf = (file, value) => found(file, value) ?? found(file, value.replace(/^(\.\/)?(dist|build|lib|out)\//, 'src/').replace(/(\.d)?\.[cm]?[jt]s$/, ''))
const each = (value, take) => {
  if (typeof value === 'string') take(value)
  else if (value && typeof value === 'object') for (const one of Object.values(value)) each(one, take)
}
/** Where a name of the project's own packages leads, whose builds are not there. */
const packaged = {}
for (const [file, { name, exports, main }] of manifests) {
  if (typeof name !== 'string') continue
  const parts = exports && typeof exports === 'object' && Object.keys(exports).some((key) => key.startsWith('.')) ? exports : { '.': exports ?? main ?? 'index' }
  for (const [part, value] of Object.entries(parts)) {
    const all = new Set()
    each(value, (one) => all.add(sourceOf(file, one)))
    all.delete(undefined)
    if (all.size) packaged[path.posix.join(name, part)] = [...all].map(whole)
  }
}
/** How a name is looked up where no settings say otherwise. */
const USUAL = { target: 99, module: 99, moduleResolution: 100, jsx: 4 }
/** What no settings change: `files` and `include` may leave scripts out, and no build is here. */
const ALWAYS = {
  allowJs: true,
  checkJs: true,
  allowImportingTsExtensions: true,
  incremental: false,
  composite: false,
  noEmit: true,
  resolveJsonModule: true,
  skipLibCheck: true,
  strict: true,
  types: [],
}
const compilerOptions = { ...USUAL, ...ALWAYS, paths: packaged }

const api = new API({ cwd: root })
const inside = (at) => path.relative(root, at)
/** The settings files that do not read whole. */
const broken = new Set()
/** The settings that one of the project's own packages gives as `name`. */
const settingsAt = (name) => {
  for (const [file, { name: own }] of manifests) {
    if (typeof own !== 'string' || !`${name}/`.startsWith(`${own}/`)) continue
    const at = path.posix.join(path.posix.dirname(file), name.slice(own.length) || 'tsconfig.json')
    return [at, `${at}.json`].find((one) => paths.has(one))
  }
}
/** The package of `text`, what an import names: `@a/b` of `@a/b/c`. `name` is what is taken out of it. None where no string stands
 * there, as in a template. */
const packageAt = (text, name) => text && ({ module: text.split('/').slice(0, text.startsWith('@') ? 2 : 1).join('/'), name })
/** The names of the project's own packages. */
const ownPackages = new Set([...manifests.values()].map(({ name }) => name))
const settings = new Map()
/** What the settings in `file` say: their options, what they lack, the files that they hold, and the settings that they refer to. */
const settingsOf = (file) => {
  if (!settings.has(file)) {
    // Settings that go on from themselves add nothing.
    settings.set(file, { options: {}, lacks: false, holds: new Set(), refers: [] })
    settings.set(file, readSettings(file))
  }
  return settings.get(file)
}
const parsed = (file) => {
  try {
    if (api.readConfigFile(whole(file)).error) broken.add(file)
    return api.parseConfigFile(whole(file))
  } catch {
    broken.add(file)
    return {}
  }
}
const readSettings = (file) => {
  const { options = {}, errors = [], fileNames, projectReferences, raw } = parsed(file)
  // They go on from a file of the project that is not there.
  if (errors.some(({ code }) => code === 5083)) broken.add(file)
  // The compiler seeks a package where it would be installed, and none is.
  const above = errors.filter(({ code }) => code === 6053).flatMap(({ fileName }) => (inside(fileName) === file ? [raw.extends].flat().map(settingsAt) : [inside(fileName)]))
  const from = above.filter(Boolean).map(settingsOf)
  const refers = (projectReferences ?? []).map((one) => inside(one.path)).map((one) => (one.endsWith('.json') ? one : path.posix.join(one, 'tsconfig.json')))
  return {
    options: Object.assign({}, ...from.map((one) => one.options), options),
    /** Whether they go on from a package that is not here. */
    lacks: from.length < above.length || from.some((one) => one.lacks),
    holds: new Set(fileNames),
    refers: refers.filter((one) => paths.has(one)),
  }
}
/** The settings that hold each script, wherever they stand; read once, for a script that the ones near it leave out. */
let holders
const holdersOf = (file) => {
  if (!holders) {
    holders = new Map()
    for (const one of given.filter((path) => /(^|\/)tsconfig[^/]*\.json$/.test(path))) for (const held of settingsOf(one).holds) holders.set(held, [...(holders.get(held) ?? []), one])
  }
  return holders.get(whole(file)) ?? []
}
/** The settings that say what a name in `file` means, the first that lead somewhere: `undefined` stands for none. */
const settingsFor = (file) => {
  let folder = path.posix.dirname(file)
  while (folder !== '.' && !paths.has(`${folder}/tsconfig.json`)) folder = path.posix.dirname(folder)
  const outer = path.posix.join(folder, 'tsconfig.json')
  if (!paths.has(outer)) return [undefined]
  const { refers } = settingsOf(outer)
  const holder = [outer, ...refers].find((one) => settingsOf(one).holds.has(whole(file)))
  if (holder) return [holder]
  const isBelow = (folder) => folder === '.' || file.startsWith(`${folder}/`)
  const above = refers.filter((one) => isBelow(path.posix.dirname(one)))
  return [...new Set([outer, ...above, ...holdersOf(file)])]
}
const resolvers = new Map()
const resolverOf = (file) => {
  if (!resolvers.has(file)) {
    const { baseUrl, pathsBasePath, paths: own = {}, ...options } = file ? settingsOf(file).options : {}
    const base = baseUrl ?? pathsBasePath
    const led = Object.entries({ ...(baseUrl && { '*': ['*'] }), ...own }).map(([name, to]) => [name, to.map((one) => path.resolve(base, one))])
    resolvers.set(file, api.createModuleResolver({ ...USUAL, ...options, ...ALWAYS, paths: { ...packaged, ...Object.fromEntries(led) } }))
  }
  return resolvers.get(file)
}
const programOf = (files, entries) => {
  const moduleResolver = api.createModuleResolver(compilerOptions, { moduleResolutions: { fallback: 'resolve', entries } })
  const shot = api.createSnapshot({ createPrograms: [{ rootFiles: files.map(whole), options: { moduleResolver }, compilerOptions, currentDirectory: root }] })
  const program = shot.operation.createdPrograms[0]
  return { program, checker: shot.getProject(program.id)?.checker ?? program.checker }
}
/** Where the names lead that the project's files load, each by the settings of its file. The program knows
 * no settings, so a name that is missing here leads nowhere. */
const resolutions = () => {
  const files = given.filter((file) => SCRIPT.test(file))
  const { program } = programOf(files, [])
  const asked = new Set()
  const out = new Map()
  for (const file of files) {
    const folder = path.dirname(whole(file))
    const all = settingsFor(file)
    for (const { text: moduleName } of program.getSourceFile(whole(file))?.imports ?? []) {
      const key = JSON.stringify([folder, moduleName])
      // An own package is the same one everywhere, and often the settings at the top alone name its source.
      const atTop = paths.has('tsconfig.json') && ownPackages.has(packageAt(moduleName, '')?.module) ? ['tsconfig.json'] : []
      for (const one of [...all, ...atTop]) {
        const question = JSON.stringify([one, key])
        if (out.has(key)) break
        if (asked.has(question)) continue
        asked.add(question)
        const resolvedFileName = resolverOf(one).resolveModuleName(moduleName, folder).resolvedModule?.resolvedFileName
        if (resolvedFileName) out.set(key, { moduleName, containingDirectory: folder, result: { resolvedFileName } })
      }
    }
  }
  return [...out.values()]
}
const { program, checker } = programOf(scripts, resolutions())

/** The scripts that the compiler gave no tree of. */
const unread = []
const finds = []

/** What `{ name }` takes out of a file that `import(...)` loads: the name beside it is a new one to the compiler. */
const takes = new Map()
const takenOf = (all) => {
  const patterns = all.filter((node) => ast.isObjectBindingPattern(node))
  const from = checker.getTypeAtLocation(patterns)
  return patterns.flatMap((pattern, at) => {
    const type = from[at]
    if (!type) return []
    return pattern.elements.flatMap((one) => {
      const name = one.propertyName ?? one.name
      let symbol = ast.isIdentifier(name) && checker.getPropertyOfType(type, name.text)
      if (symbol && symbol.flags & SymbolFlags.Alias) symbol = checker.getAliasedSymbol(symbol)
      if (!symbol) return []
      takes.set(name, symbol)
      if (ast.isIdentifier(one.name)) takes.set(one.name, symbol)
      return [symbol]
    })
  })
}

/** What the parts of an object are to the type that is wanted of it: `{ depart() {} }` gives the `depart` of a `Train`, as
 * `<Train depart={...} />` does. */
const gives = new Map()
const givenTo = (all) => {
  for (const object of all) {
    const type = (ast.isObjectLiteralExpression(object) || object.kind === SyntaxKind.JsxAttributes) && object.properties.length && checker.getContextualType(object)
    const wanted = type && checker.getNonNullableType(type)
    if (!wanted) continue
    for (const { name } of object.properties) {
      const symbol = name && ast.isIdentifier(name) && checker.getPropertyOfType(wanted, name.text)
      if (symbol) gives.set(name, symbol)
    }
  }
}

// Every name with what it means, asked file by file.
const symbols = new Map()
const meaning = (name) => symbols.get(name)
const aliased = new Map()
const trees = []
for (const file of scripts) {
  const tree = program.getSourceFile(whole(file))
  if (!tree) {
    unread.push(file)
    continue
  }
  const names = []
  const all = []
  const walk = (node) => {
    all.push(node)
    if (ast.isIdentifier(node) || node.kind === SyntaxKind.PrivateIdentifier) names.push(node)
    node.forEachChild(walk)
  }
  walk(tree)
  const meant = checker.getSymbolAtLocation(names)
  const taken = takenOf(all)
  givenTo(all)
  for (const [at, name] of names.entries()) {
    let symbol = meant[at]
    if (ast.isShorthandPropertyAssignment(name.parent)) symbol = checker.getShorthandAssignmentValueSymbol(name.parent) ?? symbol
    if (symbol && symbol.flags & SymbolFlags.Alias) {
      if (!aliased.has(symbol.id)) aliased.set(symbol.id, checker.getAliasedSymbol(symbol))
      const end = aliased.get(symbol.id)
      if (end?.declarations?.length) symbol = end
    }
    if (symbol) symbols.set(name, symbol)
  }
  trees.push({ file, tree, names, all, taken, test: TESTS.has(file) })
}

/** Whether most of a text stands in lines that nobody writes by hand. */
const isPacked = (text) => 2 * text.split('\n').reduce((sum, one) => sum + (one.length > 500 ? one.length : 0), 0) > text.length
const line = (tree, node) => tree.getLineAndCharacterOfPosition(node.getStart(tree)).line + 1
const bare = (node) => {
  while (node.kind === SyntaxKind.ParenthesizedExpression || node.kind === SyntaxKind.NonNullExpression) node = node.expression
  return node
}
const text = (tree, node) => tree.text.slice(node.getStart(tree), node.end).replace(/\s+/g, ' ')
const short = (words) => (words.length > 60 ? `${words.slice(0, 57)}...` : words)
/** The name that an expression ends with. */
const named = (node) => (ast.isIdentifier(node) ? node : ast.isPropertyAccessExpression(node) ? node.name : undefined)
const means = (node) => {
  const name = named(bare(node))
  return name && meaning(name)
}
const types = new Map()
const typeOf = (node) => {
  if (!types.has(node)) types.set(node, checker.getTypeAtLocation(node))
  return types.get(node)
}
const parts = (type) => (type?.isUnionType?.() ? type.getTypes() : type ? [type] : [])

const isLibrary = (symbol) => symbol.declarations?.length > 0 && symbol.declarations.every((one) => !one.path.startsWith(root.toLowerCase()) && !one.path.startsWith(root))

/** Whether `node` is a condition's alone: `if`, `else if` and `? :` alike. */
const isBranch = (node) => ast.isIfStatement(node) || ast.isConditionalExpression(node)
const asked = (node) => (ast.isIfStatement(node) ? node.expression : node.condition)
const otherwise = (node) => {
  const next = ast.isIfStatement(node) ? node.elseStatement : bare(node.whenFalse)
  return next && next.kind === node.kind ? next : undefined
}

/** The chains of a file: branches each asked where the one before fails, and `if`s side by side without an `else`. */
function* chains(all) {
  for (const node of all) {
    if (isBranch(node)) {
      let above = node.parent
      while (above?.kind === SyntaxKind.ParenthesizedExpression) above = above.parent
      if (above && isBranch(above) && otherwise(above) === node) continue
      const steps = []
      for (let step = node; step; step = otherwise(step)) steps.push(step)
      const last = steps.at(-1)
      if (steps.length > 1) yield { steps, rest: ast.isIfStatement(last) ? last.elseStatement !== undefined : true }
    }
    const statements = node.statements
    if (!statements) continue
    let steps = []
    for (const one of [...statements, undefined]) {
      if (one && ast.isIfStatement(one) && !one.elseStatement) {
        steps.push(one)
        continue
      }
      if (steps.length > 1) yield { steps, rest: one !== undefined }
      steps = []
    }
  }
}

/** The value that `condition` compares with texts or numbers, and these; none where it asks anything else. */
const compared = (tree, condition) => {
  const node = bare(condition)
  if (!ast.isBinaryExpression(node)) return undefined
  const how = node.operatorToken.kind
  if (how === SyntaxKind.BarBarToken) {
    const [one, other] = [compared(tree, node.left), compared(tree, node.right)]
    return one && other && one.on === other.on ? { ...one, cases: [...one.cases, ...other.cases] } : undefined
  }
  if (how !== SyntaxKind.EqualsEqualsEqualsToken && how !== SyntaxKind.EqualsEqualsToken) return undefined
  const [value, literal] = [bare(node.left), bare(node.right)]
  const isText = ast.isStringLiteral(literal) || literal.kind === SyntaxKind.NoSubstitutionTemplateLiteral
  if (!isText && !ast.isNumericLiteral(literal)) return undefined
  return { on: text(tree, value), value, cases: [isText ? literal.text : Number(literal.text)] }
}

/** The runs of `steps` that ask about one value, longest first come. */
function* runs(steps, about) {
  let run = []
  for (const step of [...steps, undefined]) {
    const own = step && about(asked(step))
    if (own && (!run.length || run[0].on === own.on)) {
      run.push({ ...own, step })
      continue
    }
    if (run.length) yield run
    run = own ? [{ ...own, step }] : []
  }
}

/** Branches on one value, with the cases of its type that none of them names. */
const branches = ({ file, tree, all }) => {
  for (const { steps } of chains(all)) {
    for (const run of runs(steps, (condition) => compared(tree, condition))) {
      if (run.length < CHAIN) continue
      const kinds = parts(typeOf(run[0].value))
      const closed = kinds.length > 1 && kinds.every((one) => one.flags & (TypeFlags.StringLiteral | TypeFlags.NumberLiteral))
      const met = new Set(run.flatMap((one) => one.cases))
      const left = closed ? kinds.map((one) => one.value).filter((one) => !met.has(one)) : []
      const out = left.length ? `, and none for ${left.map((one) => `\`${one}\``).join(', ')}` : ''
      finds.push({
        file,
        line: line(tree, run[0].step),
        lint: 'branches-on-one-value',
        of: [run[0].on],
        size: run.length,
        says: `${run.length} branches on \`${short(run[0].on)}\`${out}`,
      })
    }
  }
}

/** The names that a condition asks for yes or no; none where it asks anything else. */
const flags = (condition) => {
  const node = bare(condition)
  if (ast.isPrefixUnaryExpression(node) && node.operator === SyntaxKind.ExclamationToken) return flags(node.operand)
  if (ast.isBinaryExpression(node)) {
    const how = node.operatorToken.kind
    if (how !== SyntaxKind.BarBarToken && how !== SyntaxKind.AmpersandAmpersandToken) return undefined
    const [one, other] = [flags(node.left), flags(node.right)]
    return one && other ? [...one, ...other] : undefined
  }
  const name = named(node)
  return name && isFlag(name) ? [node] : undefined
}
/** Whether a name holds a state of its own that is yes or no: one worked out of others is none, nor is a sign that a loop gathers. */
const isFlag = (name) => {
  const symbol = meaning(name)
  const at = symbol?.declarations?.[0]
  if (!at || isLibrary(symbol)) return false
  const kinds = parts(typeOf(name)).filter((one) => !(one.flags & (TypeFlags.Undefined | TypeFlags.Null)))
  const isBoolean = kinds.length > 0 && kinds.every((one) => one.flags & (TypeFlags.Boolean | TypeFlags.BooleanLiteral))
  const node = at.resolve()
  if (!node) return false
  if (node.kind === SyntaxKind.BindingElement && startsAsFlag(node)) return true
  if (!isBoolean) return false
  if (ast.isVariableDeclaration(node)) return !(node.parent.flags & 2) && !gathered.get(symbol.id)
  return [SyntaxKind.PropertySignature, SyntaxKind.PropertyDeclaration, SyntaxKind.PropertyAssignment].includes(node.kind)
}
/** Whether `node` is the first of what `useState(false)` gives: without React's types nothing else says that it is a flag. */
const startsAsFlag = (node) => {
  const holder = node.parent?.parent
  const from = holder && ast.isVariableDeclaration(holder) && holder.initializer
  if (!from || !ast.isCallExpression(from) || node.parent.elements[0] !== node) return false
  const first = from.arguments[0]?.kind
  return named(from.expression)?.text === 'useState' && (first === SyntaxKind.FalseKeyword || first === SyntaxKind.TrueKeyword)
}
/** Where a flag stands: the object that holds it, or the function that keeps it. */
const holder = (tree, node) => {
  if (ast.isPropertyAccessExpression(node)) return `${text(tree, node.expression)}.`
  return keeper(means(node).declarations[0].resolve())
}
const keeper = (at) => {
  let above = at.parent
  while (above && !ast.isFunctionLike(above) && !ast.isSourceFile(above)) above = above.parent
  return `${above?.getStart?.() ?? 0}`
}

/** What `node` gives a value to, and that value: `loading = …`, `let loading = …` and React's `setLoading(…)`. */
const givenBy = (node) => {
  if (ast.isVariableDeclaration(node)) return node.initializer && ast.isIdentifier(node.name) ? { to: node.name, value: node.initializer } : undefined
  if (ast.isBinaryExpression(node)) return node.operatorToken.kind === SyntaxKind.EqualsToken ? { to: bare(node.left), value: node.right } : undefined
  if (!ast.isCallExpression(node) || !ast.isIdentifier(node.expression) || !node.arguments.length) return undefined
  const pair = meaning(node.expression)?.declarations?.[0]?.resolve()
  const first = pair && pair.kind === SyntaxKind.BindingElement && pair.parent.elements[0]
  // `const [, setOpen] = …` leaves the flag without a name.
  return first?.name && first !== pair && startsAsFlag(first) ? { to: first.name, value: node.arguments[0] } : undefined
}
/** The flag that `node`, a statement, sets to `true` or `false`. */
const setTo = (tree, node) => {
  const set = givenBy(bare(node.expression))
  const kind = set && bare(set.value).kind
  const name = (kind === SyntaxKind.TrueKeyword || kind === SyntaxKind.FalseKeyword) && named(set.to)
  return name && isFlag(name) ? { flag: set.to, in: holder(tree, set.to), to: kind === SyntaxKind.TrueKeyword } : undefined
}

/** What tells a name from another one: what it means, else its letters. */
const identity = (name) => meaning(name)?.id ?? name.text
/** `work`, done once for each value. */
const once = (work) => {
  const known = new Map()
  return (value) => {
    if (!known.has(value)) known.set(value, work(value))
    return known.get(value)
  }
}
/** What the `const` that `name` names is given; none for any other name. */
const constant = (name) => {
  const at = meaning(name)?.declarations?.[0]?.resolve()
  return at && ast.isVariableDeclaration(at) && at.parent.flags & 2 ? at.initializer : undefined
}
/** The names that `value` is worked out of, through each `const` on the way. */
const sources = once((value) => {
  const [found, passed] = [new Set(), new Set()]
  const visit = (node) => {
    if (ast.isCallExpression(node) && ast.isIdentifier(node.expression) && isLibrary(meaning(node.expression) ?? {})) return node.arguments.forEach(visit)
    if (ast.isPropertyAccessExpression(node) && !named(bare(node.expression))) visit(node.expression)
    const name = named(node)
    if (!name) return node.forEachChild(visit)
    if (name.text === 'undefined' || passed.has(identity(name))) return
    passed.add(identity(name))
    const given = constant(name)
    if (given) visit(given)
    else found.add(identity(name))
  }
  visit(value)
  return found
})
/** The names that are `false` wherever `value` holds: `focus` in `!focus && fits` and in `!(focus || zoomed)`. */
const denied = once((value) => {
  const [found, passed] = [new Set(), new Set()]
  const visit = (at, holds) => {
    const node = bare(at)
    if (ast.isPrefixUnaryExpression(node) && node.operator === SyntaxKind.ExclamationToken) return visit(node.operand, !holds)
    if (ast.isBinaryExpression(node)) {
      if (node.operatorToken.kind !== (holds ? SyntaxKind.AmpersandAmpersandToken : SyntaxKind.BarBarToken)) return
      visit(node.left, holds)
      return visit(node.right, holds)
    }
    if (ast.isCallExpression(node) && named(node.expression)?.text === 'Boolean' && node.arguments.length) return visit(node.arguments[0], holds)
    const name = named(node)
    const step = name && `${identity(name)} ${holds}`
    if (!name || passed.has(step)) return
    passed.add(step)
    const given = constant(name)
    if (given) visit(given, holds)
    else if (!holds) found.add(identity(name))
  }
  visit(value, true)
  return found
})
/** Those of `flags` that stand for one state: one worked out of another and of something besides them is a result, and what it
 * comes from may hold beside it, unless the result denies it. */
const ofOneState = (flags) => {
  const own = new Set(flags.map((one) => identity(named(one))))
  const isResult = (flag) =>
    (values.get(identity(named(flag))) ?? []).some((value) => {
      const from = [...sources(value)].filter((one) => one !== identity(named(flag)))
      return from.some((one) => own.has(one) && !denied(value).has(one)) && from.some((one) => !own.has(one))
    })
  return own.size > 1 ? flags.filter((one) => !isResult(one)) : flags
}

/** The flags that stand together for one state, by the place where the code shows it. */
function* together(tree, all) {
  for (const { steps } of chains(all)) {
    const about = (condition) => {
      const own = flags(condition)
      const on = own && new Set(own.map((one) => holder(tree, one)))
      return on?.size === 1 ? { on: [...on][0], own } : undefined
    }
    const asks = steps.map((step) => ({ step, ...about(asked(step)) })).filter((one) => one.on)
    for (const on of new Set(asks.map((one) => one.on))) {
      const run = asks.filter((one) => one.on === on)
      if (run.length > 1) yield { at: run[0].step, in: on, flags: run.flatMap((one) => one.own), how: 'asked one after the other' }
    }
  }
  for (const node of all) {
    if (ast.isJsxElement(node) || ast.isJsxFragment(node)) {
      const shown = node.children.flatMap((one) => {
        const inner = ast.isJsxExpression(one) && one.expression && bare(one.expression)
        const condition = inner && (ast.isConditionalExpression(inner) ? inner.condition : ast.isBinaryExpression(inner) && inner.operatorToken.kind === SyntaxKind.AmpersandAmpersandToken ? inner.left : undefined)
        return condition ? (flags(condition) ?? []) : []
      })
      for (const on of new Set(shown.map((one) => holder(tree, one)))) yield { at: node, in: on, flags: shown.filter((one) => holder(tree, one) === on), how: 'shown side by side' }
    }
    const sets = (node.statements ?? []).map((one) => ast.isExpressionStatement(one) && setTo(tree, one)).filter(Boolean)
    for (const on of new Set(sets.map((one) => one.in))) {
      const own = sets.filter((one) => one.in === on)
      if (new Set(own.map((one) => one.to)).size > 1) yield { at: node.statements[0], in: on, flags: own.map((one) => one.flag), how: 'set against each other' }
    }
  }
}

/** Two flags or more that together stand for one state. */
const states = ({ file, tree, all }) => {
  const groups = []
  for (const { flags, ...shown } of together(tree, all)) {
    const one = { ...shown, names: ofOneState(flags).map((flag) => text(tree, flag)) }
    if (new Set(one.names).size < 2) continue
    const met = groups.filter((group) => group.in === one.in && one.names.some((name) => group.names.has(name)))
    const group = met.shift() ?? { in: one.in, names: new Set(), hows: new Set(), at: one.at }
    for (const other of [one, ...met.splice(0)]) {
      for (const name of other.names) group.names.add(name)
      for (const how of other.hows ?? [other.how]) group.hows.add(how)
      if (groups.includes(other)) groups.splice(groups.indexOf(other), 1)
    }
    if (!groups.includes(group)) groups.push(group)
  }
  for (const { names, hows, at } of groups) {
    const all = [...names]
    finds.push({
      file,
      line: line(tree, at),
      lint: 'flags-for-one-state',
      of: all,
      says: `${all.map((one) => `\`${short(one)}\``).join(', ')} are ${[...hows].join(' and ')}`,
    })
  }
}

/** What `node` goes over, item by item; none for a loop that does not say it. */
const over = (node) => {
  if (ast.isForOfStatement(node) || ast.isForInStatement(node)) return node.expression
  if (!ast.isCallExpression(node)) return undefined
  const calls = bare(node.expression)
  return ast.isPropertyAccessExpression(calls) && EACH.has(calls.name.text) && node.arguments.length ? calls.expression : undefined
}

/** Whether `node` runs again and again while `flag` lives: a loop, or a method that calls for each item, stands between them. */
const isRepeated = (node, flag) => {
  for (let above = node.parent; above && above.pos > flag.pos; above = above.parent) {
    if (ast.isIterationStatement(above, false)) return true
    if (!ast.isFunctionLike(above)) continue
    const call = above.parent
    return ast.isCallExpression(call) && call.arguments[0] === above && over(call) !== undefined
  }
  return false
}
/** Each variable that is set, by its symbol, and whether loops alone set it, by `||=`: it is then a sign of its own, and several
 * such signs can hold at once. */
const gathered = new Map()
/** Each value that a name is given, by what tells the name. */
const values = new Map()
for (const { all } of trees)
  for (const node of all) {
    const set = givenBy(node)
    const to = set && named(set.to)
    if (to) {
      if (!values.has(identity(to))) values.set(identity(to), [])
      values.get(identity(to)).push(set.value)
    }
    if (!ast.isBinaryExpression(node) || !SETS.has(node.operatorToken.kind) || !ast.isIdentifier(bare(node.left))) continue
    const symbol = means(node.left)
    const flag = symbol?.declarations?.[0]?.resolve()
    if (!flag) continue
    const gathers = node.operatorToken.kind === SyntaxKind.BarBarEqualsToken && isRepeated(node, flag)
    gathered.set(symbol.id, gathers && gathered.get(symbol.id) !== false)
  }

/** Each loop around `node` that runs it once for each item, the innermost first. */
function* around(node) {
  for (let [inner, above] = [node, node.parent]; above; [inner, above] = [above, above.parent]) {
    if (ast.isForOfStatement(above) || ast.isForInStatement(above)) {
      if (above.statement === inner) yield above
    } else if (ast.isFunctionLike(above)) {
      const call = above.parent
      if (!call || !ast.isCallExpression(call)) return
      const calls = bare(call.expression)
      if (calls === above || (ast.isPropertyAccessExpression(calls) && ONCE.has(calls.name.text))) continue
      if (over(call) === undefined || call.arguments[0] !== above) return
      yield call
    }
  }
}

/** A loop in a loop over the same data. */
const doubled = ({ file, tree, all }) => {
  for (const node of all) {
    const calls = ast.isCallExpression(node) ? bare(node.expression) : undefined
    const seeks = calls && ast.isPropertyAccessExpression(calls) && SEEKS.has(calls.name.text)
    const data = seeks ? calls.expression : over(node)
    const meant = data && means(data)
    if (!meant || parts(typeOf(data)).every((one) => one.flags & (TypeFlags.String | TypeFlags.StringLiteral))) continue
    const words = text(tree, bare(data))
    for (const outer of around(node)) {
      const same = over(outer)
      if (means(same)?.id !== meant.id || text(tree, bare(same)) !== words) continue
      finds.push({
        file,
        line: line(tree, node),
        lint: 'loop-in-loop',
        of: [words],
        says: `\`${short(words)}\` is gone through once for each of its own items`,
      })
      break
    }
  }
}

/** The function that a node runs in, by its symbol: a function given to `then` or to a loop is a part of the one around. */
const runsIn = (node) => {
  for (let above = node.parent; above; above = above.parent) {
    if (!ast.isFunctionLike(above)) continue
    const name = above.name ?? (named(above.parent?.name ?? above) && above.parent.initializer === above ? above.parent.name : undefined)
    if (name) return meaning(name)
    const call = above.parent
    if (!call || !ast.isCallExpression(call)) return undefined
    const calls = bare(call.expression)
    if (calls === above) continue
    if (!ast.isPropertyAccessExpression(calls) || !(ONCE.has(calls.name.text) || EACH.has(calls.name.text))) return undefined
  }
  return undefined
}

const isCall = (node) => ast.isCallExpression(node) || ast.isNewExpression(node) || ast.isTaggedTemplateExpression(node)
/** What a call calls. */
const calledBy = (node) => bare(ast.isTaggedTemplateExpression(node) ? node.tag : node.expression)
/** Every call and `new`, with what it means and what it asks. A package is not there, so a call of it may mean nothing. */
const callsOf = (all) =>
  all.filter(isCall).flatMap((node) => {
    const symbol = means(calledBy(node))
    const asks = askOf(node, symbol)
    return symbol || asks ? [{ node, symbol, asks }] : []
  })

/** What a package is known by: the row that fits its name the closest, of the project's own before ours. */
const rowOf = (module) => {
  const fits = ({ name }) => (name === module ? Infinity : name.endsWith('*') && module.startsWith(name.slice(0, -1)) ? name.length : 0)
  for (const rows of modules) {
    const row = rows.filter(fits).sort((one, other) => fits(other) - fits(one))[0]
    if (row) return row
  }
  return undefined
}
/** The packages that the project says it needs, but for its own. */
const needed = new Set(
  [...manifests.values()].flatMap((says) =>
    ['dependencies', 'devDependencies', 'optionalDependencies', 'peerDependencies'].flatMap((field) => (says[field] && typeof says[field] === 'object' ? Object.keys(says[field]) : [])),
  ),
)
for (const name of ownPackages) needed.delete(name)

/** The text of an import that stands as a call: `import('a')` or `require('a')`. */
const loadedBy = (node) => {
  if (!ast.isCallExpression(node) || !(node.expression.kind === SyntaxKind.ImportKeyword || (ast.isIdentifier(node.expression) && node.expression.text === 'require'))) return undefined
  const [one] = node.arguments
  return one && ast.isStringLiteral(one) ? one.text : undefined
}
const origins = new Map()
/** The package that `node` comes from, by the import that brings it or what it is made of; `name` where it is the import's own. */
const originOf = (node) => {
  if (!node) return undefined
  if (!origins.has(node)) {
    // One that is made of itself comes from nowhere.
    origins.set(node, undefined)
    origins.set(node, originAt(bare(node)))
  }
  return origins.get(node)
}
const partOf = (node) => {
  const of = originOf(node)
  return of && { module: of.module }
}
/** The operators that give their right side, or the left one in its place. */
const EITHER = new Set([SyntaxKind.BarBarToken, SyntaxKind.QuestionQuestionToken])
const RIGHT = new Set([...EITHER, SyntaxKind.EqualsToken, SyntaxKind.BarBarEqualsToken, SyntaxKind.QuestionQuestionEqualsToken])
const originAt = (node) => {
  if (ast.isIdentifier(node)) return declaredOf(meaning(node))
  if (ast.isPropertyAccessExpression(node)) {
    // What the project declares itself is no part of a package, though the object around it is.
    const own = meaning(node.name)
    const of = own ? undefined : originOf(node.expression)
    return own ? declaredOf(own) : of && { module: of.module, name: node.name.text }
  }
  if (ast.isBinaryExpression(node)) {
    const by = node.operatorToken.kind
    return (RIGHT.has(by) ? originOf(node.right) : undefined) ?? (EITHER.has(by) ? originOf(node.left) : undefined)
  }
  if (ast.isConditionalExpression(node)) return originOf(node.whenTrue) ?? originOf(node.whenFalse)
  if (ast.isElementAccessExpression(node)) return partOf(node.expression)
  if (ast.isAsExpression(node) || ast.isSatisfiesExpression(node)) return typedOf(node.type) ?? originOf(node.expression)
  if (ast.isAwaitExpression(node)) return originOf(node.expression)
  if (node.kind === SyntaxKind.ThisKeyword) {
    let above = node.parent
    while (above && !ast.isClassLikeDeclaration(above)) above = above.parent
    return declaredAt(above)
  }
  if (!isCall(node)) return undefined
  const loads = loadedBy(node)
  if (loads !== undefined) return packageAt(loads, 'default')
  // What a server answers is no part of the package that asked it, but for a client.
  const asks = askOf(node)
  return (asks?.is || asks?.sends) && !asks.gives ? undefined : (partOf(calledBy(node)) ?? returnedBy(means(calledBy(node))))
}
const returns = new Map()
/** The package that what a function of the project returns comes from. */
const returnedBy = (symbol) => {
  if (!symbol) return undefined
  if (!returns.has(symbol.id)) {
    // One whose type is its own result comes from nowhere.
    returns.set(symbol.id, undefined)
    returns.set(symbol.id, returnedAt(symbol.declarations?.[0]?.resolve()))
  }
  return returns.get(symbol.id)
}
const returnedAt = (at) => {
  const by = at && ast.isVariableDeclaration(at) && at.initializer ? bare(at.initializer) : at
  if (!by || !ast.isFunctionLike(by)) return undefined
  const returned = by.body && !ast.isBlock(by.body) ? [by.body] : partsOf(by).filter(ast.isReturnStatement).map((one) => one.expression)
  return typedOf(by.type) ?? returned.map(partOf).find(Boolean)
}
const originsAt = new Map()
const declaredOf = (symbol) => {
  if (!symbol) return undefined
  if (!originsAt.has(symbol.id)) {
    originsAt.set(symbol.id, undefined)
    // The compiler finds no end of a name that a file hands on from a package, but each step to it.
    const next = symbol.flags & SymbolFlags.Alias ? checker.getImmediateAliasedSymbol(symbol) : undefined
    originsAt.set(symbol.id, next?.declarations?.length ? declaredOf(next) : declaredAt(symbol.declarations?.[0]?.resolve()))
  }
  return originsAt.get(symbol.id)
}
const declaredAt = (at) => {
  if (!at) return undefined
  if (ast.isImportSpecifier(at)) return packageAt(at.parent.parent.parent.moduleSpecifier.text, (at.propertyName ?? at.name).text)
  if (ast.isNamespaceImport(at)) return packageAt(at.parent.parent.moduleSpecifier.text, 'default')
  if (ast.isImportClause(at)) return packageAt(at.parent.moduleSpecifier.text, 'default')
  if (ast.isImportEqualsDeclaration(at)) return ast.isExternalModuleReference(at.moduleReference) ? packageAt(at.moduleReference.expression.text, 'default') : undefined
  if (ast.isExportSpecifier(at)) {
    const from = at.parent.parent.moduleSpecifier
    return from && packageAt(from.text, (at.propertyName ?? at.name).text)
  }
  if (ast.isExportAssignment(at)) return originOf(at.expression)
  if (ast.isBindingElement(at)) {
    const name = at.propertyName ?? at.name
    const of = declaredAt(at.parent.parent)
    return of ? { module: of.module, name: name.text } : declaredOf(takes.get(name))
  }
  if (ast.isTypeAliasDeclaration(at) || ast.isPropertySignatureDeclaration(at)) return typedOf(at.type)
  if (ast.isPropertyAssignment(at)) return originOf(at.initializer)
  if (ast.isGetAccessorDeclaration(at)) return returnedAt(at)
  if (ast.isShorthandPropertyAssignment(at)) return declaredOf(meaning(at.name))
  if (ast.isClassLikeDeclaration(at) || ast.isInterfaceDeclaration(at)) {
    const above = (at.heritageClauses ?? []).flatMap((one) => [...one.types])
    return above.map((one) => typedOf(one) ?? partOf(one.expression)).find(Boolean)
  }
  if (!ast.isVariableDeclaration(at) && !ast.isParameterDeclaration(at) && !ast.isPropertyDeclaration(at)) return undefined
  return typedOf(at.type) ?? originOf(at.initializer)
}
/** The package of a type that is written out, that of what a function returns or a promise gives included. */
const typedOf = (type) => {
  if (!type) return undefined
  if (ast.isUnionTypeNode(type) || ast.isIntersectionTypeNode(type)) return type.types.map(typedOf).find(Boolean)
  if (ast.isParenthesizedTypeNode(type)) return typedOf(type.type)
  if (ast.isTypeQueryNode(type)) return declaredOf(meaning(ast.isQualifiedName(type.exprName) ? type.exprName.right : type.exprName))
  if (ast.isImportTypeNode(type)) {
    const { qualifier, argument, isTypeOf } = type
    const name = qualifier && ast.isQualifiedName(qualifier) ? qualifier.right : qualifier
    const own = name && meaning(name)
    const from = ast.isLiteralTypeNode(argument) && ast.isStringLiteral(argument.literal) ? argument.literal.text : undefined
    const of = own && !isLibrary(own) ? declaredOf(own) : packageAt(from, name?.text ?? 'default')
    // `typeof` gives what stands there and not a value of that type, so its call goes by its own name.
    return of ? (isTypeOf ? of : { module: of.module }) : undefined
  }
  if (!ast.isTypeReferenceNode(type)) return undefined
  const [one] = type.typeArguments ?? []
  const wraps = one && ast.isIdentifier(type.typeName) ? type.typeName.text : undefined
  if (wraps === 'Awaited' || wraps === 'Promise') return typedOf(one)
  if (wraps === 'ReturnType' && ast.isTypeQueryNode(one)) return returnedBy(meaning(one.exprName))
  const name = ast.isQualifiedName(type.typeName) ? type.typeName.left : type.typeName
  const of = ast.isIdentifier(name) && declaredOf(meaning(name))
  return of ? { module: of.module } : undefined
}
/** What the call `node` of `symbol` asks: whether it `is` known to, or `sends` a write, its name, and whether it `gives` a client;
 * none where it asks nobody. */
const askOf = (node, symbol) => {
  if (symbol && ASKS.has(symbol.name) && isLibrary(symbol)) return { is: true, name: symbol.name }
  // `new` makes a client and asks nobody yet.
  const of = loadedBy(node) === undefined && !ast.isNewExpression(node) ? originOf(calledBy(node)) : undefined
  if (!of) return undefined
  const called = of.name ?? 'default'
  const row = rowOf(of.module)
  const name = called === 'default' ? of.module : called
  if (row?.sends.includes(called)) return { sends: true, name }
  if (row) return row.calls.includes(called) ? { is: true, name, gives: row.gives.includes(called) } : undefined
  return needed.has(of.module) ? { is: false, name, module: of.module } : undefined
}

/** The function around `node`, or the file. */
const functionOf = (node) => {
  let above = node.parent
  while (above.parent && !ast.isFunctionLike(above)) above = above.parent
  return above
}
/** What of `node` runs in the function that `node` itself stands in. */
const partsOf = (node) => {
  const all = []
  const walk = (one) => {
    all.push(one)
    if (!ast.isFunctionLike(one)) one.forEachChild(walk)
  }
  node.forEachChild(walk)
  return all
}
/** Whether an `await` of `loop` itself is around `node`: true or false where that is plain, none where the loop keeps it for later. */
const isAwaited = (loop, node) => {
  const home = functionOf(loop)
  for (let above = node.parent; above !== loop; above = above.parent) {
    if (ast.isAwaitExpression(above) && functionOf(above) === home) return true
    if (functionOf(above) === home && ast.isExpressionStatement(above)) return false
  }
  return undefined
}
/** Whether the next item of `loop` waits for what `node` asks. */
const isWaited = (loop, node) => isAwaited(loop, node) ?? partsOf(loop).some((one) => ast.isAwaitExpression(one) && one.pos > node.end)
/** Whether each turn of `loop` has what `symbol` names anew. */
const isInside = (loop, symbol) => {
  for (let above = symbol.declarations?.[0]?.resolve(); above; above = above.parent) if (above === loop) return true
  return false
}
/** The names that `node` is given of what each turn of `loop` has anew, by their symbols. */
const givenOf = (loop, node) =>
  partsOf(node)
    .filter(ast.isIdentifier)
    .map(meaning)
    .filter((symbol) => symbol && isInside(loop, symbol))
    .map(({ id }) => id)
/** Whether what `node` asks may end `loop`. */
const mayEnd = (loop, node) => {
  const ends = (one) => {
    if (ast.isReturnStatement(one)) return true
    if (!ast.isBreakStatement(one)) return false
    if (one.label) return true
    let above = one.parent
    while (above !== loop && !ast.isIterationStatement(above, false) && !ast.isSwitchStatement(above)) above = above.parent
    return above === loop
  }
  return partsOf(loop).some((one) => one.end >= node.end && ends(one))
}
/** Whether `node` is given what a turn of `loop` before set. */
const isCarried = (loop, node) => {
  const carried = partsOf(loop).filter((one) => ast.isBinaryExpression(one) && one.operatorToken.kind === SyntaxKind.EqualsToken).map((one) => means(one.left)?.id)
  return partsOf(node).some((one) => ast.isIdentifier(one) && meaning(one) && carried.includes(meaning(one).id) && !isInside(loop, meaning(one)))
}

const keys = new Map()
/** What stands for a function: where it is declared, since a method has another symbol at its class than at an object of it. */
const keyOf = (symbol) => {
  if (!keys.has(symbol.id)) keys.set(symbol.id, symbol.declarations?.[0]?.resolve() ?? symbol.id)
  return keys.get(symbol.id)
}
/** The functions that ask what is `meant`, themselves or through one another, each with the ask that it leads to. */
const askers = (calls, meant) => {
  const callers = new Map()
  const asking = new Map()
  const open = []
  for (const [, all] of calls) {
    for (const { node, symbol, asks } of all) {
      const within = runsIn(node)
      if (!within) continue
      const by = keyOf(within)
      if (asks) {
        if (!meant(asks) || asking.has(by)) continue
        asking.set(by, asks)
        open.push(by)
      } else {
        const calls = keyOf(symbol)
        if (!callers.has(calls)) callers.set(calls, [])
        callers.get(calls).push(by)
      }
    }
  }
  while (open.length) {
    const at = open.shift()
    for (const by of callers.get(at) ?? []) {
      if (asking.has(by)) continue
      asking.set(by, asking.get(at))
      open.push(by)
    }
  }
  return asking
}

/** Those of a loop's `calls` that could ask for all items at once. A read of an item that the turn then sends has to stand right before
 * that, so neither of the two is among them, though the one that sends may read what it did. A call that reads and sends by itself is,
 * unless such a read stands above it; one that takes what the turn before gave is not. */
const atOnce = (calls) => {
  const inTurn = new Set()
  const next = new Map()
  for (const one of calls.toSorted((one, other) => other.node.end - one.node.end)) {
    const [send] = one.given.flatMap((of) => next.get(of) ?? []).sort((one, other) => one.node.end - other.node.end)
    if (send && one.by?.is && !one.sends) inTurn.add(one).add(send)
    if (one.sends) for (const of of one.given) next.set(of, one)
  }
  return calls.filter((one) => one.by && !one.carried && !inTurn.has(one))
}

/** A request to a server that a loop waits for before it sends the next, by itself or through functions that send it; and each
 * package that a loop without one waits for, where nobody told whether it asks. */
const requests = () => {
  const calls = trees.map((one) => [one, callsOf(one.all)])
  const known = askers(calls, ({ is }) => is)
  const unknown = askers(calls, ({ is, sends }) => !is && !sends)
  const sending = askers(calls, ({ sends }) => sends)
  for (const [{ file, tree, test }, all] of calls) {
    if (test || isPacked(tree.text)) continue
    const turns = new Map()
    for (const { node, symbol, asks } of all) {
      const sends = asks ? asks.sends : sending.has(keyOf(symbol))
      const by = asks ? (asks.sends ? undefined : asks) : (known.get(keyOf(symbol)) ?? unknown.get(keyOf(symbol)))
      if (!by && !sends) continue
      const [loop] = around(node)
      // A method of a list waits for nothing that it calls.
      if (!loop || ast.isCallExpression(loop) || !isWaited(loop, node) || mayEnd(loop, node)) continue
      if (!turns.has(loop)) turns.set(loop, [])
      turns.get(loop).push({ loop, node, name: asks ? asks.name : symbol?.name, by, sends, given: givenOf(loop, node), carried: isCarried(loop, node) })
    }
    const loops = new Map()
    const untold = new Map()
    for (const { loop, node, name, by } of [...turns.values()].flatMap(atOnce)) {
      if (!by.is) {
        if (isAwaited(loop, node)) untold.set(loop, [...(untold.get(loop) ?? []), { node, by }])
        continue
      }
      const own = loops.get(loop) ?? { node, by: by.name, names: new Set() }
      loops.set(loop, own)
      own.names.add(name)
    }
    for (const { node, by, names } of loops.values()) {
      const all = [...names].map((one) => `\`${one}\``).join(', ')
      const reaches = names.has(by) ? '' : ` and ${names.size > 1 ? 'reach' : 'reaches'} \`${by}\``
      finds.push({ file, line: line(tree, node), lint: 'ask-in-loop', of: [...names], says: `${all} ${names.size > 1 ? 'run' : 'runs'} once for each item${reaches}` })
    }
    const told = new Set()
    for (const [loop, all] of untold) {
      if (loops.has(loop)) continue
      for (const { node, by } of all) {
        if (told.has(by.module)) continue
        told.add(by.module)
        finds.push({ file, line: line(tree, node), lint: 'ask-not-known', of: [by.module], says: `\`${by.name}\` of \`${by.module}\`` })
      }
    }
  }
}

/** What declares a name that a whole file knows. */
const isTop = (node) => {
  if (ast.isVariableDeclaration(node)) {
    // That of a `catch` or a loop stands in no statement of its own.
    const by = node.parent.parent
    return by.kind === SyntaxKind.VariableStatement && ast.isSourceFile(by.parent)
  }
  const kinds = [
    SyntaxKind.FunctionDeclaration,
    SyntaxKind.ClassDeclaration,
    SyntaxKind.InterfaceDeclaration,
    SyntaxKind.TypeAliasDeclaration,
    SyntaxKind.EnumDeclaration,
    SyntaxKind.JSTypeAliasDeclaration,
  ]
  return kinds.includes(node.kind) && ast.isSourceFile(node.parent)
}
/** What gives a name on, and is no use of it: the import's own, and the export's of a file that is no entry. */
const isPassed = (name) => {
  const kind = name.parent.kind
  return kind === SyntaxKind.ImportSpecifier || kind === SyntaxKind.ImportClause || kind === SyntaxKind.ExportSpecifier || kind === SyntaxKind.NamespaceImport
}

/** The texts that name the file of an `import`, an `export` or an `import(...)`. */
const isSource = (node) => {
  if (!ast.isStringLiteral(node)) return false
  const by = node.parent
  if (ast.isCallExpression(by)) return by.expression.kind === SyntaxKind.ImportKeyword
  return ast.isImportDeclaration(by) || ast.isExportDeclaration(by) || (ast.isLiteralTypeNode(by) && ast.isImportTypeNode(by.parent))
}
/** Whether what `import(...)` gives is taken apart on the spot, where the compiler sees which names go. */
const isTakenApart = (call) => {
  const by = call.parent
  if (ast.isPropertyAccessExpression(by)) return true
  if (!ast.isAwaitExpression(by)) return false
  let above = by.parent
  while (above.kind === SyntaxKind.ParenthesizedExpression) above = above.parent
  return ast.isPropertyAccessExpression(above) || ast.isVariableDeclaration(above) || ast.isExpressionStatement(above)
}

/** Whether `name`, which leads nowhere, may mean a file here: it is no part of Node and no package that the project needs. */
const isUnknown = (name) => !isBuiltin(name) && !needed.has(packageAt(name, '')?.module)
const endings = new Map()
/** The scripts that a name from an unknown end may mean, whatever its first part stands for: `src/ui/button.tsx` for `@/ui/button`. */
const maybe = (name) => {
  const rest = name.split(/[?#]/)[0].replace(/^(\.\.?\/)+/, './').split('/').slice(1).join('/')
  if (!endings.has(rest)) endings.set(rest, rest ? scripts.filter((file) => ENDS.some((end) => `/${file}`.endsWith(`/${rest}${end}`))) : [])
  return endings.get(rest)
}
/** The names that `source` takes from its unknown end, in the statement that loads it and out of the whole that it is given. */
const takenBy = (source, names) => {
  let above = source.parent
  while (above.parent && !ast.isStatement(above)) above = above.parent
  const near = names.filter((name) => name.pos >= above.pos && name.end <= above.end)
  const whole = new Set(near.filter((name) => ast.isNamespaceImport(name.parent)).map((name) => name.text))
  const parts = names.filter(({ parent: by }) => ast.isPropertyAccessExpression(by) && ast.isIdentifier(by.expression) && whole.has(by.expression.text)).map((name) => name.parent.name)
  return [...near, ...parts].map((name) => name.text)
}

/** The names that are taken from an end that no script fits. */
const sought = new Set()
/** The modules that somebody has whole, whom the compiler does not follow: each of their exports may be used. */
const handed = () => {
  const out = new Set()
  const named = (from, name) => {
    const hit = found(from, name)
    if (hit) out.add(hit)
    return hit !== undefined
  }
  const read = (file) => readFileSync(whole(file), 'utf8')
  // What a package gives to others, and what a worker's settings start.
  for (const file of given) {
    const name = path.posix.basename(file)
    if (name === 'package.json') {
      for (const field of ['main', 'module', 'browser', 'types', 'typings', 'bin', 'exports']) {
        each(manifests.get(file)?.[field], (value) => {
          const source = sourceOf(file, value)
          if (source) out.add(source)
        })
      }
    } else if (/^wrangler\.(jsonc?|toml)$/.test(name)) {
      for (const [, main] of read(file).matchAll(/^\s*"?main"?\s*[:=]\s*["']([^"'\n]+)/gm)) named(file, main)
    } else if (/\.(astro|html|mdx|svelte|vue)$/.test(name)) {
      // They load scripts, and the compiler does not read them.
      for (const [, text] of read(file).matchAll(/["']([^"'\n]+)["']/g)) if (!named(file, text)) named('', text.replace(/^\//, ''))
    }
  }
  const loaded = new Set()
  const modules = []
  for (const { file, all, names } of trees) {
    const sources = all.filter(isSource)
    const symbols = checker.getSymbolAtLocation(sources)
    for (const [at, source] of sources.entries()) {
      const module = symbols[at]
      if (!module && isUnknown(source.text)) {
        for (const one of settingsFor(file)) if (one && settingsOf(one).lacks) broken.add(one)
        const all = maybe(source.text)
        for (const one of all) out.add(one)
        if (!all.length) for (const name of takenBy(source, names)) sought.add(name)
      }
      for (const one of module?.declarations ?? []) loaded.add(one.path.toLowerCase())
      if (module && ast.isCallExpression(source.parent) && !isTakenApart(source.parent)) modules.push(module)
    }
    // A build names a script to a packer, a test to a server.
    for (const node of all) {
      if (ast.isStringLiteral(node) && SCRIPT.test(node.text) && !isSource(node) && !named(file, node.text)) named('', node.text.replace(/^\//, ''))
    }
    for (const name of names) {
      const module = meaning(name)
      const by = name.parent
      if (!module || !(module.flags & SymbolFlags.ValueModule) || isPassed(name)) continue
      if (!ast.isPropertyAccessExpression(by) && by.kind !== SyntaxKind.QualifiedName) modules.push(module)
    }
  }
  // Nothing here loads it, so somebody outside does: a tool by its settings, a page, a server by its folder.
  const files = trees.filter(({ file }) => out.has(file) || !loaded.has(whole(file).toLowerCase()))
  modules.push(...checker.getSymbolAtLocation(files.map((one) => one.tree)).filter(Boolean))
  const met = new Map(modules.map((one) => [one.id, one]))
  return [...met.values()].flatMap((one) => checker.getExportsOfModule(one) ?? []).map((one) => (one.flags & SymbolFlags.Alias ? checker.getAliasedSymbol(one) : one))
}

/** A name that nobody uses: not the file that declares it either. */
const unused = () => {
  const used = new Set()
  const declared = []
  const key = (one) => `${one.path}#${one.index}`
  for (const symbol of handed()) for (const one of symbol?.declarations ?? []) used.add(key(one))
  // The names of a script that is no module belong to each page that loads it.
  const modules = checker.getSymbolAtLocation(trees.map((one) => one.tree))
  for (const [nth, { file, tree, names, taken, test }] of trees.entries()) {
    const isAsked = !test && modules[nth] !== undefined && !isPacked(tree.text)
    for (const symbol of taken) for (const one of symbol.declarations ?? []) used.add(key(one))
    for (const name of names) {
      const symbol = meaning(name)
      if (!symbol?.declarations?.length) continue
      const at = symbol.declarations.map((one) => one.resolve?.()).find((one) => one && ast.getNameOfDeclaration(one) === name)
      if (at) {
        if (isAsked && isTop(at)) declared.push({ file, tree, name, symbol, module: modules[nth] })
        continue
      }
      if (isPassed(name)) continue
      // A name that stands in its own declaration alone is used by nobody.
      let above = name.parent
      const own = symbol.declarations.filter((one) => one.path === meaning(name)?.declarations[0].path).map((one) => one.resolve?.())
      while (above && !own.includes(above)) above = above.parent
      if (!above) for (const one of symbol.declarations) used.add(key(one))
    }
  }
  const told = new Set()
  const isGiven = (symbol, module) => (checker.getExportsOfModule(module) ?? []).some((one) => (one.flags & SymbolFlags.Alias ? checker.getAliasedSymbol(one) : one)?.id === symbol.id)
  for (const { file, tree, name, symbol, module } of declared) {
    // Each form of a function declares the same name.
    if (told.has(symbol.id) || symbol.declarations.some((one) => used.has(key(one)))) continue
    told.add(symbol.id)
    if (sought.has(name.text) && isGiven(symbol, module)) continue
    finds.push({ file, line: line(tree, name), lint: 'unused-code', of: [name.text], says: `nobody uses \`${name.text}\`` })
  }
}

/** The name and version that each `package.json` gives, by its folder. */
const packages = new Map(
  [...manifests].map(([file, says]) => {
    const word = (value) => (typeof value === 'string' && value ? value.replace(/\s+/g, '-') : '.')
    return [path.dirname(file), `${word(says.name)} ${word(says.version)}`]
  }),
)
/** The package of `file`: the closest one above it. */
const packageOf = (file) => {
  for (let at = path.dirname(file); ; at = path.dirname(at)) {
    if (packages.has(at)) return packages.get(at)
    if (at === path.dirname(at)) return '. .'
  }
}
const quoted = (name) => (/^[\w$+-]+$/.test(name) ? name : `\`${name.replaceAll('`', '')}\``)
/** The file at `at`, as the first part of a name. */
const moduleOf = (at) => {
  const inside = path.relative(root, at)
  const own = !inside.startsWith('..')
  const file = own ? inside : `lib/${path.basename(at)}`
  return `scip-typescript npm ${own ? packageOf(file) : `typescript ${version}`} ${file.split('/').map(quoted).join('/')}/`
}
const TYPES = new Set([SyntaxKind.ClassDeclaration, SyntaxKind.InterfaceDeclaration, SyntaxKind.TypeAliasDeclaration, SyntaxKind.EnumDeclaration])
const FUNCTIONS = new Set([
  SyntaxKind.FunctionDeclaration,
  SyntaxKind.MethodDeclaration,
  SyntaxKind.MethodSignature,
  SyntaxKind.GetAccessor,
  SyntaxKind.SetAccessor,
  SyntaxKind.Constructor,
])
const VALUES = new Set([SyntaxKind.VariableDeclaration, SyntaxKind.PropertyDeclaration, SyntaxKind.PropertySignature, SyntaxKind.EnumMember])
/** What stands between a declaration and what it belongs to. */
const BETWEEN = new Set([SyntaxKind.VariableDeclarationList, SyntaxKind.VariableStatement, SyntaxKind.ModuleBlock])
const isFunction = (node) => node && (ast.isArrowFunction(node) || node.kind === SyntaxKind.FunctionExpression)
/** Whether `node` is a constant or a part of a type that holds a function, which is called as one is. */
const isCalled = (node) => (ast.isVariableDeclaration(node) && isFunction(node.initializer)) || ((node.kind === SyntaxKind.PropertyDeclaration || node.kind === SyntaxKind.PropertySignature) && (isFunction(node.initializer) || node.type?.kind === SyntaxKind.FunctionType))
const ends = (node) => (TYPES.has(node.kind) ? '#' : FUNCTIONS.has(node.kind) || isCalled(node) ? '().' : VALUES.has(node.kind) ? '.' : undefined)
const scipPaths = new Map()
/** The name of what `node` declares, as SCIP writes it; none for what stands inside a function. */
const pathOf = (node) => {
  if (!scipPaths.has(node)) scipPaths.set(node, madeOf(node))
  return scipPaths.get(node)
}
const madeOf = (node) => {
  if (ast.isSourceFile(node)) return moduleOf(node.fileName)
  if (BETWEEN.has(node.kind) || (node.kind === SyntaxKind.TypeLiteral && ast.isTypeAliasDeclaration(node.parent))) return pathOf(node.parent)
  const name = node.kind === SyntaxKind.Constructor ? 'constructor' : node.name?.text
  const around = name && ends(node) && pathOf(node.parent)
  return around ? around + quoted(name) + ends(node) : undefined
}
/** The names of what `symbol` means, one for each place that declares it. */
const pathsOf = (symbol) => {
  const all = (symbol.declarations ?? []).map((one) => one.resolve()).map((node) => node && pathOf(node))
  return [...new Set(all.filter(Boolean))]
}
/** What `node` declares with all that belongs to it; its name alone for a value. */
const extent = (node) => {
  if (ast.isVariableDeclaration(node)) return isFunction(node.initializer) ? node.parent.parent : node.name
  return VALUES.has(node.kind) && !isFunction(node.initializer) ? node.name : node
}
/** Whether `node` is a text that names something: the file that a script loads, or a part of a type, as in `Train['depart']`. */
const isName = (node) => {
  const by = node.parent
  if (by?.kind === SyntaxKind.LiteralType && (by.parent.kind === SyntaxKind.ImportType || by.parent.kind === SyntaxKind.IndexedAccessType)) return true
  return ast.isStringLiteral(node) && (ast.isImportDeclaration(by) || ast.isExportDeclaration(by) || (ast.isCallExpression(by) && by.expression.kind === SyntaxKind.ImportKeyword))
}

/** Each name of the project's scripts: its line, its column, the number of what it means, and the lines of what it declares. */
const calls = () => {
  const numbers = new Map()
  const number = (one) => {
    if (!numbers.has(one)) numbers.set(one, numbers.size)
    return numbers.get(one)
  }
  /** What a name taken out of `import(...)` means, by the number of the name that it is to the compiler. */
  const taken = new Map([...takes].map(([name, symbol]) => [symbols.get(name)?.id, symbol]))
  const met = new Map()
  const meant = (symbol) => {
    if (!symbol) return []
    if (!met.has(symbol.id)) met.set(symbol.id, pathsOf(taken.get(symbol.id) ?? symbol).map(number))
    return met.get(symbol.id)
  }
  const files = trees.map(({ file, tree, names, all }) => {
    const row = (at) => tree.getLineAndCharacterOfPosition(at).line + 1
    const out = [[1, 0, number(moduleOf(whole(file))), 1, row(tree.end)]]
    const place = (node) => [line(tree, node), tree.getLineAndCharacterOfPosition(node.getStart(tree)).character]
    for (const name of names) {
      const own = name.parent.name === name && pathOf(name.parent)
      if (own) {
        const around = extent(name.parent)
        out.push([...place(name), number(own), line(tree, around), row(around.end)])
      } else {
        const all = new Set([...meant(symbols.get(name)), ...meant(gives.get(name))])
        for (const one of all) out.push([...place(name), one])
      }
    }
    const texts = all.filter(isName)
    for (const [at, symbol] of checker.getSymbolAtLocation(texts).entries()) for (const one of meant(symbol)) out.push([...place(texts[at]), one])
    return { file, names: out }
  })
  return { symbols: [...numbers.keys()], files }
}

const written = trees.filter((one) => !isPacked(one.tree.text))
for (const one of written) {
  if (one.test) continue
  branches(one)
  states(one)
  doubled(one)
}
requests()
unused()
const told = { ...calls(), finds, unread, broken: [...broken].sort() }
api.close()
writeFileSync(facts, JSON.stringify(told))
