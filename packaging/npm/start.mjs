// How long programs take from their start to the first request, as people get them from npm:
//
//   node packaging/npm/start.mjs <name>=<program or package> [<name>=…]
//
// A package is the one with the program for this system, such as `blinkdotnew-blinkcode-linux-x64-0.1.6.tgz`.
// They take turns, so whatever else the computer does slows all of them down alike. What the limits in
// `crates/cli/tests/load.rs` measure is built in another way, and on Linux with another libc.
//
// It writes a table in Markdown. The model is a scripted one.
import { execFileSync, spawn } from 'node:child_process'
import fs from 'node:fs'
import http from 'node:http'
import os from 'node:os'
import path from 'node:path'

const STARTS = 20
const SKILLS = [0, 20, 1000]
const MODEL = 'test/model'
const isWindows = process.platform === 'win32'

const made = []
process.on('exit', () => made.forEach((folder) => fs.rmSync(folder, { recursive: true, force: true, maxRetries: 5 })))
function folder(name) {
  made.push(fs.mkdtempSync(path.join(os.tmpdir(), `blinkcode-${name}-`)))
  return made.at(-1)
}

function unpacked(file) {
  const to = folder('program')
  // By its input: the tar of Git for Windows takes `D:` for the name of a computer.
  execFileSync('tar', ['-xz', '-f', '-', '--strip-components=1'], { cwd: to, input: fs.readFileSync(file) })
  return path.join(to, 'bin', `blinkcode${isWindows ? '.exe' : ''}`)
}

const programs = process.argv.slice(2).map((given) => {
  const at = given.indexOf('=')
  const file = path.resolve(given.slice(at + 1))
  return { name: given.slice(0, at), program: file.endsWith('.tgz') ? unpacked(file) : file }
})
if (!programs.length) throw new Error('name at least one: start.mjs this=target/release/blinkcode')

let asked
const model = { id: MODEL, type: 'language', context_window: 200_000, max_tokens: 8_000, supported_parameters: ['tools'] }
const server = http.createServer((request, response) => {
  const now = performance.now()
  let body = ''
  request.on('data', (part) => (body += part))
  request.on('end', () => {
    if (!request.url.endsWith('/chat/completions')) {
      const data = request.url.startsWith('/api/v1/ai/models') ? [model] : { plan: 'pro' }
      response.writeHead(200, { 'content-type': 'application/json' })
      return response.end(JSON.stringify({ data }))
    }
    asked ??= { now, body }
    const say = (delta, finish_reason) => `data: ${JSON.stringify({ id: 'x', choices: [{ index: 0, delta, finish_reason }] })}\n\n`
    response.writeHead(200, { 'content-type': 'text/event-stream' })
    response.end(`${say({ role: 'assistant', content: 'Hi.' }, null)}${say({}, 'stop')}data: [DONE]\n\n`)
  })
})
await new Promise((resolve) => server.listen(0, '127.0.0.1', resolve))
const address = `http://127.0.0.1:${server.address().port}`

/** A home with this many skills, and a project. */
function home(skills) {
  const home = folder('home')
  for (let number = 0; number < skills; number++) {
    const name = `skill-${String(number).padStart(4, '0')}`
    fs.mkdirSync(path.join(home, '.claude', 'skills', name), { recursive: true })
    const head = `name: ${name}\ndescription: ${'It does one thing and does it well. '.repeat(10)}`
    fs.writeFileSync(path.join(home, '.claude', 'skills', name, 'SKILL.md'), `---\n${head}\n---\nDo it.\n`)
  }
  fs.mkdirSync(path.join(home, 'work', '.git'), { recursive: true })
  return home
}

async function start(program, home, skills) {
  asked = undefined
  const env = {
    ...process.env,
    HOME: home,
    USERPROFILE: home,
    BLINKCODE_HOME: path.join(home, 'blinkcode'),
    BLINKCODE_MODEL: MODEL,
    BLINK_API_KEY: `blnk_ak_${'a'.repeat(32)}`,
    BLINK_APIS_URL: address,
    BLINK_APP_URL: address,
    CI: '',
  }
  const began = performance.now()
  const child = spawn(program, ['-p', 'hi'], { cwd: path.join(home, 'work'), env, stdio: ['ignore', 'ignore', 'pipe'] })
  let said = ''
  child.stderr.on('data', (part) => (said += part))
  const code = await new Promise((resolve, reject) => child.on('error', reject).on('close', resolve))
  if (code !== 0 || !asked) throw new Error(`${program} ended with ${code}: ${said}`)
  const last = `skill-${String(skills - 1).padStart(4, '0')}`
  if (skills && !asked.body.includes(last)) throw new Error(`${program} didn't tell the model of ${last}`)
  return asked.now - began
}

const middle = (times) => times.toSorted((a, b) => a - b)[times.length >> 1]
const shown = (times) => `${middle(times).toFixed(0)} / ${Math.min(...times).toFixed(0)}`
console.log(`From the start to the first request on ${process.platform} ${process.arch}, ${STARTS} starts each by turns, middle / best in ms:\n`)
console.log(`| Skills | ${programs.map(({ name }) => name).join(' | ')} |\n|---|${programs.map(() => '---|').join('')}`)
for (const skills of SKILLS) {
  const all = programs.map((one) => ({ ...one, home: home(skills), times: [] }))
  // The first start of each keeps things for the next ones, so it doesn't count.
  for (let turn = 0; turn <= STARTS; turn++) {
    for (const one of all) {
      const took = await start(one.program, one.home, skills)
      if (turn) one.times.push(took)
    }
  }
  console.log(`| ${skills.toLocaleString('en-US')} | ${all.map(({ times }) => shown(times)).join(' | ')} |`)
}
server.close()
server.closeAllConnections()
