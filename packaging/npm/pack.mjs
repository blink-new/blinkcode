// Makes the packages for npm: node packaging/npm/pack.mjs <folder with programs> <folder for packages>
//
// The first folder has a folder for each system, named like Rust's target, with the program in it.
// `--only-there` leaves out systems whose program is missing, for a look at one computer. A release
// needs all of them. `--version 0.0.9` is for proving an update. `--tight` packs once more with
// `libdeflate-gzip`: the same files, and 5% less to download.
import { execFileSync } from 'node:child_process'
import { createHash } from 'node:crypto'
import fs from 'node:fs'
import os from 'node:os'
import path from 'node:path'
import { fileURLToPath } from 'node:url'
import { parseArgs } from 'node:util'
import { gunzipSync } from 'node:zlib'
import { FILE as LICENCES, licences } from '../licences.mjs'

const here = path.dirname(fileURLToPath(import.meta.url))
const root = path.join(here, '../..')
const { positionals, values } = parseArgs({
  allowPositionals: true,
  options: { 'only-there': { type: 'boolean' }, version: { type: 'string' }, tight: { type: 'boolean' } },
})
const [programs, out] = positionals.map((folder) => path.resolve(folder))
if (!out) throw new Error('Usage: pack.mjs <folder with programs> <folder for packages>')

const MAIN = 'blinkcode'
/** The same under the name that 0.1.0 had, for those who have it from there. */
const ALSO = '@blinkdotnew/blinkcode'
/** The limit of docs/performance.md for the download. */
const LARGEST = 20 * 1024 * 1024
/** From here on it is time to look what has grown. */
const LARGE = 19.5 * 1024 * 1024
const cargo = fs.readFileSync(path.join(root, 'Cargo.toml'), 'utf8')
const version = values.version ?? cargo.match(/^\[workspace\.package\]\nversion = "([^"]+)"/m)[1]
const common = {
  version,
  license: 'Apache-2.0',
  repository: { type: 'git', url: 'git+https://github.com/blink-new/blinkcode.git' },
  homepage: 'https://github.com/blink-new/blinkcode#readme',
  bugs: 'https://github.com/blink-new/blinkcode/issues',
}
const work = fs.mkdtempSync(path.join(os.tmpdir(), 'blinkcode-npm-'))
fs.rmSync(out, { recursive: true, force: true })
fs.mkdirSync(out, { recursive: true })

function pack(name, fill, about) {
  const folder = path.join(work, name)
  fs.mkdirSync(folder, { recursive: true })
  for (const text of ['LICENSE', 'NOTICE']) fs.copyFileSync(path.join(root, text), path.join(folder, text))
  fill(folder)
  fs.writeFileSync(path.join(folder, 'package.json'), `${JSON.stringify({ name, ...common, ...about }, null, 2)}\n`)
  const isWindows = process.platform === 'win32'
  const args = ['pack', '--ignore-scripts', '--json', '--pack-destination', out]
  execFileSync('npm', args, { cwd: folder, shell: isWindows, stdio: ['ignore', 'ignore', 'inherit'] })
}

const optionalDependencies = {}
const systems = JSON.parse(fs.readFileSync(path.join(here, 'systems.json'), 'utf8'))
for (const [target, { name, os: system, cpu }] of Object.entries(systems)) {
  const file = system === 'win32' ? 'blinkcode.exe' : 'blinkcode'
  const program = path.join(programs, target, file)
  if (!fs.existsSync(program)) {
    if (values['only-there']) continue
    throw new Error(`The program for ${target} is missing: ${program}`)
  }
  const fill = (folder) => {
    fs.mkdirSync(path.join(folder, 'bin'))
    fs.copyFileSync(program, path.join(folder, 'bin', file))
    // Passing files between machines loses this right.
    fs.chmodSync(path.join(folder, 'bin', file), 0o755)
    fs.writeFileSync(path.join(folder, LICENCES), licences(target))
    fs.writeFileSync(
      path.join(folder, 'README.md'),
      `The program of [\`${MAIN}\`](https://www.npmjs.com/package/${MAIN}) for ${name}. Install that one.\n`
    )
  }
  pack(`${ALSO}-${name}`, fill, {
    description: `The program of ${MAIN} for ${name}`,
    os: [system],
    cpu: [cpu],
    files: ['bin', 'NOTICE', LICENCES],
    // Yarn would keep it in an archive, where nothing can be started.
    preferUnplugged: true,
  })
  optionalDependencies[`${ALSO}-${name}`] = version
}

const fill = (folder) => {
  fs.cpSync(path.join(here, 'blinkcode/bin'), path.join(folder, 'bin'), { recursive: true })
  fs.chmodSync(path.join(folder, 'bin/blinkcode'), 0o755)
  fs.copyFileSync(path.join(root, 'CHANGELOG.md'), path.join(folder, 'CHANGELOG.md'))
  // npm shows this page for as long as the version is there, so its pictures come from this commit and not from main.
  const page = fs.readFileSync(path.join(root, 'README.md'), 'utf8')
  const pictures = `/blink-new/blinkcode/${process.env.GITHUB_SHA || 'main'}/.github/readme/`
  fs.writeFileSync(path.join(folder, 'README.md'), page.replaceAll('/blink-new/blinkcode/main/.github/readme/', pictures))
}
for (const name of [MAIN, ALSO]) {
  pack(name, fill, {
    description: 'An open-source coding agent for your terminal. Early preview.',
    keywords: ['coding-agent', 'ai', 'cli', 'terminal', 'llm', 'mcp'],
    bin: { blinkcode: 'bin/blinkcode' },
    files: ['bin', 'CHANGELOG.md', 'NOTICE'],
    engines: { node: '>=16' },
    optionalDependencies,
  })
}
if (values.tight) {
  for (const file of fs.readdirSync(out)) {
    const [packed, plain] = [path.join(out, file), path.join(work, 'plain.tar')]
    const before = gunzipSync(fs.readFileSync(packed))
    fs.writeFileSync(plain, before)
    execFileSync('libdeflate-gzip', ['-12', '-f', plain])
    if (!gunzipSync(fs.readFileSync(`${plain}.gz`)).equals(before)) throw new Error(`${file} is not the same any more`)
    fs.copyFileSync(`${plain}.gz`, packed)
  }
}
fs.rmSync(work, { recursive: true, force: true })

let sums = ''
let isTooLarge = false
for (const file of fs.readdirSync(out).sort()) {
  const bytes = fs.readFileSync(path.join(out, file))
  sums += `${createHash('sha256').update(bytes).digest('hex')}  ${file}\n`
  isTooLarge ||= bytes.length > LARGEST
  const size = `${(bytes.length / 1024 / 1024).toFixed(1)} MB`
  console.log(`${size.padStart(9)}  ${file}`)
  // GitHub shows it at the top of the run. The list itself goes into a file.
  if (bytes.length > LARGE && process.env.GITHUB_ACTIONS) console.error(`::warning title=A large package::${file} has ${size}`)
}
fs.writeFileSync(path.join(out, 'SHA256SUMS'), sums)
if (isTooLarge) throw new Error(`A package is larger than ${LARGEST / 1024 / 1024} MB, the limit of docs/performance.md`)
