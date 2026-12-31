// What Node.js in front of the program costs at each start:
//   node packaging/npm/measure.mjs <packages>
// A start that doesn't end is reported and ended, and then this fails.
import { execFileSync, spawnSync } from 'node:child_process'
import fs from 'node:fs'
import os from 'node:os'
import path from 'node:path'

const isWindows = process.platform === 'win32'
const folder = path.resolve(process.argv[2])
const system = `${process.platform}-${process.arch}`
const packed = fs.readdirSync(folder).find((file) => file.startsWith(`blinkdotnew-blinkcode-${system}-`))
const main = fs.readdirSync(folder).find((file) => /^blinkcode-\d/.test(file))
const home = fs.mkdtempSync(path.join(os.tmpdir(), 'blinkcode-measure-'))
const place = (name) => path.join(home, 'node_modules', name === 'blinkcode' ? name : `@blinkdotnew/${name}`)
for (const [file, to] of [[packed, `blinkcode-${system}`], [main, 'blinkcode']]) {
  fs.mkdirSync(place(to), { recursive: true })
  // By its input: the tar of Git for Windows takes `D:` for the name of a computer.
  const input = fs.readFileSync(path.join(folder, file))
  execFileSync('tar', ['-xz', '-f', '-', '--strip-components=1'], { cwd: place(to), input })
}
const program = path.join(place(`blinkcode-${system}`), `bin/blinkcode${isWindows ? '.exe' : ''}`)
const starter = path.join(place('blinkcode'), 'bin/blinkcode')
const LIMIT = 10_000
const stuck = []
const middle = (command, args) => {
  const times = []
  for (let count = 0; count < 41; count += 1) {
    const started = process.hrtime.bigint()
    const ended = spawnSync(command, [...args, '--version'], { timeout: LIMIT, killSignal: 'SIGKILL' })
    if (ended.error?.code === 'ETIMEDOUT') {
      stuck.push(`${path.basename(command)}${args.length ? ' with the starter' : ''}, start ${count + 1}`)
      // One is a fault to look for. More of them only take time.
      if (stuck.length === 3) report()
      continue
    }
    if (ended.status !== 0) throw new Error(`${command}: ${ended.error ?? ended.stderr}`)
    times.push(Number(process.hrtime.bigint() - started) / 1e6)
  }
  return times.sort((a, b) => a - b)[times.length >> 1]
}
function report() {
  if (stuck.length === 0) return
  const words = `${system}: ${stuck.length} starts did not end within ${LIMIT / 1000} s (${stuck.join('; ')}).`
  console.log(process.env.GITHUB_ACTIONS ? `::error title=A start hangs::${words}` : words)
  process.exit(1)
}
middle(program, [])
const [alone, behind] = [middle(program, []), middle(process.execPath, [starter])]
const size = (fs.statSync(program).size / 1024 / 1024).toFixed(1)
console.log(
  `${system}: the program has ${size} MB. --version takes ${alone.toFixed(0)} ms alone and ` +
    `${behind.toFixed(0)} ms behind Node.js ${process.version}, so the starter costs ${(behind - alone).toFixed(0)} ms.`
)
report()
fs.rmSync(home, { recursive: true, force: true, maxRetries: 5 })
