// Makes the files of a release on GitHub:
// node packaging/github/assets.mjs <folder with programs> <folder for the files> [list of what is built in]
//
// The first folder is the one that `packaging/npm/pack.mjs` takes, so both ways give out the same programs. The names
// are those that `blinkcode update` and the install scripts ask for: see crates/update/src/release.rs.
import { execFileSync } from 'node:child_process'
import { createHash } from 'node:crypto'
import fs from 'node:fs'
import os from 'node:os'
import path from 'node:path'
import { fileURLToPath } from 'node:url'
import { FILE as LICENCES, licences } from '../licences.mjs'

const root = path.join(path.dirname(fileURLToPath(import.meta.url)), '../..')
const [programs, out, parts] = process.argv.slice(2).map((given) => path.resolve(given))
if (!out) throw new Error('Usage: assets.mjs <folder with programs> <folder for the files> [list of what is built in]')
const systems = JSON.parse(fs.readFileSync(path.join(root, 'packaging/npm/systems.json'), 'utf8'))
const work = fs.mkdtempSync(path.join(os.tmpdir(), 'blinkcode-release-'))
fs.rmSync(out, { recursive: true, force: true })
fs.mkdirSync(out, { recursive: true })

for (const [target, { os: system }] of Object.entries(systems)) {
  const file = system === 'win32' ? 'blinkcode.exe' : 'blinkcode'
  const program = path.join(programs, target, file)
  if (!fs.existsSync(program)) throw new Error(`The program for ${target} is missing: ${program}`)
  const folder = path.join(work, target)
  fs.mkdirSync(folder)
  fs.copyFileSync(program, path.join(folder, file))
  // Passing files between machines loses this right.
  fs.chmodSync(path.join(folder, file), 0o755)
  for (const text of ['LICENSE', 'NOTICE']) fs.copyFileSync(path.join(root, text), path.join(folder, text))
  fs.writeFileSync(path.join(folder, LICENCES), licences(target))
  // Nobody's name and no time stand in it: the same programs always give the same file.
  for (const name of fs.readdirSync(folder)) fs.utimesSync(path.join(folder, name), 0, 0)
  const names = [file, 'LICENSE', 'NOTICE', LICENCES]
  const plain = ['--format=ustar', '--owner=0', '--group=0', '--numeric-owner', '-cf', '-', ...names]
  const tar = execFileSync('tar', plain, { cwd: folder, maxBuffer: 2 ** 30 })
  fs.writeFileSync(path.join(out, `blinkcode-${target}.tar.gz`), execFileSync('gzip', ['-9n'], { input: tar, maxBuffer: 2 ** 30 }))
  // What winget, Scoop and somebody with a mouse open on Windows.
  if (system === 'win32') execFileSync('zip', ['-9Xq', path.join(out, `blinkcode-${target}.zip`), ...names], { cwd: folder })
}
fs.rmSync(work, { recursive: true, force: true })
for (const script of ['install.sh', 'install.ps1']) {
  const from = path.join(root, 'scripts', script)
  if (fs.existsSync(from)) fs.copyFileSync(from, path.join(out, script))
}
if (parts) fs.copyFileSync(parts, path.join(out, 'blinkcode.cdx.json'))

let sums = ''
for (const file of fs.readdirSync(out).sort()) {
  const bytes = fs.readFileSync(path.join(out, file))
  sums += `${createHash('sha256').update(bytes).digest('hex')}  ${file}\n`
  console.log(`${(bytes.length / 1024 / 1024).toFixed(1).padStart(6)} MB  ${file}`)
}
fs.writeFileSync(path.join(out, 'SHA256SUMS'), sums)
