// Proves the packed packages as a person would use them, before anything is published:
//
//   node packaging/npm/prove.mjs <packages> <the same as a newer version> [npm pnpm yarn bun]
//
// Each way to install gets an empty home and a registry on this computer that has nothing but our
// packages. The model is a scripted one. Nothing leaves this computer.
import assert from 'node:assert/strict'
import { spawn, spawnSync } from 'node:child_process'
import fs from 'node:fs'
import http from 'node:http'
import os from 'node:os'
import path from 'node:path'
import { fileURLToPath } from 'node:url'

const here = path.dirname(fileURLToPath(import.meta.url))
const [packages, newer, ...chosen] = process.argv.slice(2)
const managers = chosen.length ? chosen : ['npm', 'pnpm', 'yarn', 'bun']
const isWindows = process.platform === 'win32'
const MAIN = '@blinkdotnew/blinkcode'
const version = (folder) => {
  const file = fs.readdirSync(folder).find((file) => /^blinkdotnew-blinkcode-\d/.test(file))
  return file.match(/-(\d+\.\d+\.\d+)\.tgz$/)[1]
}
const [now, next] = [version(packages), version(newer)]

const PORT = 4873
const registry = spawn(process.execPath, [path.join(here, 'registry.mjs'), String(PORT), packages, newer])
await new Promise((resolve, reject) => {
  registry.stdout.once('data', resolve)
  registry.stderr.once('data', (words) => reject(new Error(String(words))))
})

/** Says "It works." to every prompt, in the form of Chat Completions. */
const model = http.createServer((request, response) => {
  request.resume()
  if (!request.url.endsWith('/chat/completions')) {
    response.writeHead(200, { 'content-type': 'application/json' })
    return response.end('{"data":{"plan":"pro","is_free_tier":false}}')
  }
  response.writeHead(200, { 'content-type': 'text/event-stream' })
  const say = (choice, more) => response.write(`data: ${JSON.stringify({ id: 'x', choices: [choice], ...more })}\n\n`)
  say({ index: 0, delta: { role: 'assistant', content: 'It works.' }, finish_reason: null })
  say({ index: 0, delta: {}, finish_reason: 'stop' }, { usage: { prompt_tokens: 1, completion_tokens: 1 } })
  response.end('data: [DONE]\n\n')
})
await new Promise((resolve) => model.listen(0, '127.0.0.1', resolve))

/** An empty home, and a folder for commands that stands first in PATH. */
class Computer {
  constructor(name) {
    this.home = fs.mkdtempSync(path.join(os.tmpdir(), `blinkcode-${name}-`))
    this.project = path.join(this.home, 'work')
    fs.mkdirSync(this.project)
    const at = (...parts) => path.join(this.home, ...parts)
    const prefix = at('prefix')
    this.commands = {
      npm: isWindows ? prefix : path.join(prefix, 'bin'),
      pnpm: at('pnpm'),
      yarn: at('yarn', 'bin'),
      bun: at('bun', 'bin'),
    }
    for (const folder of [prefix, ...Object.values(this.commands)]) fs.mkdirSync(folder, { recursive: true })
    const url = `http://127.0.0.1:${PORT}/`
    this.env = {
      ...process.env,
      HOME: this.home,
      USERPROFILE: this.home,
      APPDATA: at('AppData', 'Roaming'),
      LOCALAPPDATA: at('AppData', 'Local'),
      XDG_CONFIG_HOME: at('.config'),
      XDG_DATA_HOME: at('.local', 'share'),
      XDG_CACHE_HOME: at('.cache'),
      npm_config_registry: url,
      npm_config_prefix: prefix,
      npm_config_cache: at('.npm'),
      npm_config_update_notifier: 'false',
      YARN_REGISTRY: url,
      YARN_PREFIX: at('yarn'),
      YARN_GLOBAL_FOLDER: at('yarn', 'global'),
      BUN_CONFIG_REGISTRY: url,
      BUN_INSTALL: at('bun'),
      PNPM_HOME: this.commands.pnpm,
      BLINK_API_KEY: `blnk_ak_${'a'.repeat(32)}`,
      BLINK_APIS_URL: `http://127.0.0.1:${model.address().port}`,
      BLINK_APP_URL: `http://127.0.0.1:${model.address().port}`,
      BLINKCODE_HOME: at('blinkcode'),
      CI: '',
    }
    const name_of_path = Object.keys(process.env).find((name) => name.toUpperCase() === 'PATH')
    this.env[name_of_path] = [...Object.values(this.commands), process.env[name_of_path]].join(path.delimiter)
  }

  /** Runs a line in the person's shell, and gives what it said. */
  run(line, { cwd = this.project, code = 0 } = {}) {
    const ended = spawnSync(line, { cwd, env: this.env, shell: true, encoding: 'utf8', input: '', timeout: 180_000 })
    const said = `${ended.stdout}${ended.stderr}`
    assert.equal(ended.status, code, `${line}\nended with ${ended.status ?? ended.signal}\n${said}`)
    return said
  }

  /** The file behind the command, with links followed. */
  file(manager) {
    return fs.realpathSync(path.join(this.commands[manager], 'blinkcode'))
  }

  works(line = 'blinkcode') {
    assert.match(this.run(`${line} --version`), new RegExp(`blinkcode ${now} \\(early preview\\)`))
    assert.match(this.run(`${line} -p "are you there"`), /It works\./)
  }

  done() {
    fs.rmSync(this.home, { recursive: true, force: true, maxRetries: 5, retryDelay: 200 })
  }
}

const ADD = {
  npm: 'npm install -g',
  pnpm: 'pnpm add -g',
  yarn: 'yarn global add',
  bun: 'bun add -g',
}
const ONCE = { npm: 'npx --yes', pnpm: 'pnpm dlx', bun: 'bunx' }

function everywhere(manager) {
  const computer = new Computer(manager)
  computer.run(`${ADD[manager]} ${MAIN}@${now}`)
  computer.works()
  computer.works()
  assert.match(computer.run('blinkcode doctor', { code: 0 }), /program/)

  // The line it says is the one that works.
  const update = computer.run('blinkcode update --check')
  assert.match(update, new RegExp(`Blink Code ${next} is available`), update)
  const told = computer.run('blinkcode update').match(/Update it with: (.+)/)
  assert.equal(told?.[1], `${ADD[manager]} ${MAIN}@${next}`)
  computer.run(told[1])
  // The newer package holds the same program, so it says the same version.
  computer.works()
  assert.equal(installed(computer, manager), next)

  const removal = computer.run('blinkcode uninstall --dry-run').match(/Remove it with: (.+)/)
  computer.run(removal[1])
  const gone = spawnSync('blinkcode --version', { env: computer.env, shell: true })
  assert.notEqual(gone.status, 0, `${removal[1]} left the command`)
  assert.ok(fs.existsSync(path.join(computer.home, 'blinkcode')), 'sessions and settings stay')
  computer.done()
}

/** The version that a manager has installed, by its own word. */
function installed(computer, manager) {
  const list = { npm: 'npm ls -g', pnpm: 'pnpm ls -g', yarn: 'yarn global list', bun: 'bun pm ls -g' }[manager]
  const said = computer.run(list)
  const found = said.match(/blinkdotnew\/blinkcode["@ ]+(\d+\.\d+\.\d+)/)
  assert.ok(found, `${list} doesn't name it:\n${said}`)
  return found[1]
}

function once(manager) {
  const computer = new Computer(`${manager}-once`)
  computer.works(`${ONCE[manager]} ${MAIN}@${now}`)
  computer.done()
}

function inOneProject() {
  const computer = new Computer('project')
  fs.writeFileSync(path.join(computer.project, 'package.json'), '{"name":"work","private":true}')
  computer.run(`npm install --ignore-scripts ${MAIN}@${now}`)
  computer.works('npx --no-install blinkcode')
  const told = computer.run('npx --no-install blinkcode update')
  assert.match(told, new RegExp(`Update it with: npm install ${MAIN}@${next}`), told)
  computer.done()
}

/** Without the program of this system nothing can start, and the words say what to do. */
function withoutTheProgram() {
  const computer = new Computer('omit')
  computer.run(`npm install -g --omit=optional ${MAIN}@${now}`)
  assert.match(computer.run('blinkcode --version', { code: 1 }), /--include=optional/)
  computer.run(`npm install -g --include=optional ${MAIN}@${now}`)
  computer.works()
  computer.done()
}

/** The first start puts the program in the place of the starter. Many at once, and where it can't. */
async function firstStarts() {
  const computer = new Computer('first')
  computer.run(`npm install -g ${MAIN}@${now}`)
  const start = () =>
    new Promise((resolve) => {
      const child = spawn('blinkcode', ['--version'], { env: computer.env, cwd: computer.project })
      let said = ''
      for (const pipe of [child.stdout, child.stderr]) pipe.on('data', (part) => (said += part))
      child.on('close', (code) => resolve([code, said.trim()]))
    })
  const ends = await Promise.all(Array.from({ length: 40 }, start))
  for (const end of ends) assert.deepEqual(end, [0, `blinkcode ${now} (early preview)`])
  const folder = path.dirname(computer.file('npm'))
  assert.deepEqual(fs.readdirSync(folder), ['blinkcode'], 'nothing is left beside it')
  assert.ok(fs.statSync(computer.file('npm')).size > 1_000_000, 'the program stands there now')
  computer.run(`npm install -g ${MAIN}@${next}`)
  computer.works()
  computer.run(`npm uninstall -g ${MAIN}`)
  assert.ok(!fs.existsSync(path.join(computer.commands.npm, 'blinkcode')))

  computer.run(`npm install -g ${MAIN}@${now}`)
  const own = path.dirname(computer.file('npm'))
  fs.chmodSync(own, 0o555)
  computer.works()
  computer.works()
  if (process.getuid() !== 0) assert.ok(fs.statSync(computer.file('npm')).size < 10_000, 'it stayed as it was')
  fs.chmodSync(own, 0o755)
  computer.done()
}

let failed = 0
async function prove(name, what) {
  const started = Date.now()
  try {
    await what()
    console.log(`ok      ${name} (${((Date.now() - started) / 1000).toFixed(1)} s)`)
  } catch (error) {
    failed += 1
    console.log(`FAILED  ${name}\n${error.message}\n`)
  }
}

for (const manager of managers) {
  await prove(`${manager}: install, start, a turn, update, uninstall`, () => everywhere(manager))
  if (ONCE[manager]) await prove(`${ONCE[manager]}: start once`, () => once(manager))
}
if (managers.includes('npm')) {
  await prove('npm: in one project, with --ignore-scripts', inOneProject)
  await prove('npm: without optional dependencies', withoutTheProgram)
  if (!isWindows) await prove('npm: 40 first starts at once, and a folder that can’t be written', firstStarts)
}
registry.kill()
model.close()
process.exit(failed ? 1 : 0)
