// The licences of everything that is built into the program of one system, read from what Cargo downloaded:
// node packaging/licences.mjs [target] prints the text. Without a target it checks all systems, as CI does.
//
// The text is made while a release is packed, so it can't be older than Cargo.lock.
import { execFileSync } from 'node:child_process'
import fs from 'node:fs'
import path from 'node:path'
import { fileURLToPath } from 'node:url'

const here = path.dirname(fileURLToPath(import.meta.url))
const root = path.join(here, '..')
export const FILE = 'THIRD-PARTY-LICENSES.txt'

/** They ask for their text and their names, and for nothing of the program around them. Another one is a decision. */
const ALLOWED = new Set([
  '0BSD',
  'Apache-2.0',
  'Apache-2.0 WITH LLVM-exception',
  'BSD-2-Clause',
  'BSD-3-Clause',
  'CC0-1.0',
  // The certificates of Mozilla, a list and not a program.
  'CDLA-Permissive-2.0',
  'ISC',
  'MIT',
  'MIT-0',
  'Unicode-3.0',
  'Unlicense',
  'Zlib',
])
/** What C libraries and the system's own library add. Cargo knows nothing of them. */
const ADDED = [
  { name: 'SQLite', licence: 'public domain', text: 'sqlite.txt', isIn: (_, crates) => crates.some(({ name }) => name === 'libsqlite3-sys') },
  { name: 'musl', licence: 'MIT', text: 'musl.txt', isIn: (target) => target.endsWith('-musl') },
]
const IS_LICENCE = /^(?!.*\.(?:rs|c|h|py|go|js|ya?ml|toml)$)(?:(?:un)?licen[cs]e|copying|copyright|notice|authors|.*_licen[cs]e)/i
/** `zstd` is given under BSD or this one. It is taken under BSD. */
const IS_NOT_TAKEN = /^\s*GNU (?:LESSER )?GENERAL PUBLIC LICENSE/

const cargo = (...args) => execFileSync('cargo', args, { cwd: root, encoding: 'utf8', maxBuffer: 2 ** 30 })
const inOrder = (one, other) => (one < other ? -1 : one > other ? 1 : 0)

/** Whether an expression like `(MIT OR Apache-2.0) AND Unicode-3.0` can be kept with the allowed ones. */
export function isAllowed(expression) {
  const words = expression.replaceAll('/', ' OR ').match(/[()]|[^\s()]+/g) ?? []
  const one = () => {
    const word = words.shift()
    if (word === '(') {
      const inside = any()
      words.shift()
      return inside
    }
    return ALLOWED.has(words[0] === 'WITH' ? [word, words.shift(), words.shift()].join(' ') : word)
  }
  const every = () => {
    let is = one()
    while (words[0] === 'AND') is = [words.shift(), one()][1] && is
    return is
  }
  const any = () => {
    let is = every()
    while (words[0] === 'OR') is = [words.shift(), every()][1] || is
    return is
  }
  const is = any()
  return is && words.length === 0
}

function textsIn(folder) {
  const files = fs.readdirSync(folder, { recursive: true, withFileTypes: true })
  return files
    .filter((file) => file.isFile() && IS_LICENCE.test(file.name))
    .map((file) => path.join(file.parentPath, file.name))
    .sort()
    .map((file) => fs.readFileSync(file, 'utf8'))
    .filter((text) => !IS_NOT_TAKEN.test(text))
}

let packages
/** The crates of one system, without our own. */
function cratesFor(target) {
  packages ??= new Map(JSON.parse(cargo('metadata', '--locked', '--format-version', '1')).packages.map((one) => [`${one.name} v${one.version}`, one]))
  const tree = cargo('tree', '--locked', '-p', 'blinkcode', '-e', 'normal', '--target', target, '--prefix', 'none', '-f', '{p}')
  const names = new Set(tree.split('\n').map((line) => line.split(' ').slice(0, 2).join(' ')))
  const crates = [...names].filter(Boolean).map((name) => packages.get(name)).filter((one) => one.source)
  return crates.map((one) => {
    const folder = path.dirname(one.manifest_path)
    return { name: one.name, version: one.version, licence: one.license ?? 'none given', url: one.repository, texts: textsIn(folder) }
  })
}

/** A few crates leave their licence out. It stands in another crate of the same source, or here. */
function withoutGaps(crates) {
  return crates.map((crate) => {
    if (crate.texts.length > 0) return crate
    const kept = [crate.name, ...crates.filter(({ url }) => url === crate.url).map(({ name }) => name)]
      .map((name) => path.join(here, 'licences', `${name}.txt`))
      .find((file) => fs.existsSync(file))
    const sister = crates.find(({ url, texts }) => url && url === crate.url && texts.length > 0)
    if (!kept && !sister) {
      throw new Error(`${crate.name} ${crate.version} comes without the text of its licence. Put it into packaging/licences/${crate.name}.txt, from ${crate.url}`)
    }
    return { ...crate, texts: kept ? [fs.readFileSync(kept, 'utf8')] : sister.texts }
  })
}

const plain = (html) =>
  html
    .replace(/<[^>]+>/g, '')
    .replace(/&#(\d+);/g, (_, number) => String.fromCodePoint(Number(number)))
    .replace(/&(lt|gt|quot|amp);/g, (_, name) => ({ lt: '<', gt: '>', quot: '"', amp: '&' })[name])

/** Rust's own library. Its page lists more than is built in, so the files that come with the compiler say what is. */
function standardLibrary() {
  const sysroot = execFileSync('rustc', ['--print', 'sysroot'], { cwd: root, encoding: 'utf8' }).trim()
  const host = execFileSync('rustc', ['-vV'], { cwd: root, encoding: 'utf8' }).match(/^host: (.+)$/m)[1]
  const release = execFileSync('rustc', ['--version'], { cwd: root, encoding: 'utf8' }).split(' ')[1]
  const built = fs.readdirSync(path.join(sysroot, 'lib/rustlib', host, 'lib')).map((file) => file.match(/^lib(.+)-[0-9a-f]+\.rlib$/)?.[1])
  const page = fs.readFileSync(path.join(sysroot, 'share/doc/rust/COPYRIGHT-library.html'), 'utf8')
  const [own, ...others] = page.split('<h3>📦 ')
  const parts = others.flatMap((part) => {
    const [, name, version] = part.match(/^(.+?)-(\d+\.\d+\.\d+[^<]*)<\/h3>/)
    if (!built.includes(name.replaceAll('-', '_')) && !name.startsWith('windows-')) return []
    const licence = plain(part.match(/<b>License:<\/b>([^<]*)/)[1]).trim()
    const texts = [...part.matchAll(/<pre>([\s\S]*?)<\/pre>/g)].map(([, text]) => plain(text))
    return [{ name, version, licence, url: `https://crates.io/crates/${name}`, texts }]
  })
  const about = plain(own.slice(own.indexOf('<h2 id="longer-version">'), own.indexOf('<h2 id="out-of-tree')))
  // Without these the page or the folder has another form than this script knows.
  for (const name of ['libc', 'hashbrown', 'gimli']) {
    if (!parts.some((part) => part.name === name && part.texts.length > 0)) throw new Error(`The licence of ${name} is missing in Rust's own list`)
  }
  if (!about.includes('The Rust Project Developers')) throw new Error("Rust's own list doesn't name its authors any more")
  const library = { name: 'The Rust standard library', version: release, licence: 'MIT OR Apache-2.0', url: 'https://github.com/rust-lang/rust', texts: [about.replace(/\n\s*\n\s*/g, '\n\n')] }
  return [library, ...parts]
}

export function licences(target) {
  const crates = cratesFor(target)
  const added = ADDED.filter(({ isIn }) => isIn(target, crates)).map(({ name, licence, text }) => ({ name, licence, texts: [fs.readFileSync(path.join(here, 'licences', text), 'utf8')] }))
  const parts = [...withoutGaps(crates), ...standardLibrary()]
  const refused = parts.filter(({ licence }) => !isAllowed(licence))
  if (refused.length > 0) {
    const names = refused.map(({ name, version, licence }) => `  ${name} ${version}: ${licence}`)
    throw new Error(`For ${target}, these have a licence that packaging/licences.mjs doesn't allow:\n${names.join('\n')}`)
  }
  // The same text stands here once, with everybody it belongs to.
  const texts = new Map()
  const named = new Map([...parts, ...added].map((part) => [[part.name, part.version].filter(Boolean).join(' '), part]))
  const names = [...named.keys()].sort(inOrder)
  for (const name of names) {
    for (const text of named.get(name).texts) {
      const same = text.replace(/\s+/g, ' ').trim()
      if (!texts.has(same)) texts.set(same, { text: text.replaceAll('\r\n', '\n').replace(/^\s*\n|\s+$/g, ''), names: [] })
      if (!texts.get(same).names.includes(name)) texts.get(same).names.push(name)
    }
  }
  const line = '-'.repeat(80)
  const list = names.map((name) => `${name}\n    ${[named.get(name).licence, named.get(name).url].filter(Boolean).join(', ')}`)
  const blocks = [...texts.values()].map(({ text, names }) => `${line}\n${names.join(', ')}\n${line}\n\n${text}\n`)
  const head = `The program of Blink Code for ${target} contains the work of many others. This is a list of it,\nand then the texts of the licences. Blink Code's own licence is in LICENSE, and NOTICE names the code\nthat was taken over and changed.`
  return `${head}\n\n${list.join('\n')}\n\n${blocks.join('\n')}`
}

if (process.argv[1] === fileURLToPath(import.meta.url)) {
  const [given] = process.argv.slice(2)
  if (given) process.stdout.write(licences(given))
  else {
    const systems = JSON.parse(fs.readFileSync(path.join(here, 'npm/systems.json'), 'utf8'))
    for (const target of Object.keys(systems)) console.log(`${target}: ${Math.round(licences(target).length / 1024)} KB of licences, all allowed`)
  }
}
