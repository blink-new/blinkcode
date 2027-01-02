// Proves the packed packages as a person would use them, before anything is published:
//
//   node packaging/npm/prove.mjs <packages> <the same as a newer version> [npm pnpm yarn bun]
//
// FIRST names a folder with the packages of 0.1.0 as npm has them, to prove the update from there.
//
// Each way to install gets an empty home and a registry on this computer that has nothing but our
// packages. The model is a scripted one. Nothing leaves this computer.
import assert from 'node:assert/strict'
import { spawn, spawnSync } from 'node:child_process'
import fs from 'node:fs'
import os from 'node:os'
import path from 'node:path'
import { fileURLToPath } from 'node:url'
import { FILE as LICENCES } from '../licences.mjs'

const here = path.dirname(fileURLToPath(import.meta.url))
const [packages, newer, ...chosen] = process.argv.slice(2)
const managers = chosen.length ? chosen : ['npm', 'pnpm', 'yarn', 'bun']
const isWindows = process.platform === 'win32'
const MAIN = 'blinkcode'
/** The name that 0.1.0 had. It has the same content and goes on working. */
const ALSO = '@blinkdotnew/blinkcode'
const first = process.env.FIRST
const version = (folder) => {
  const file = fs.readdirSync(folder).find((file) => /^blinkcode-\d/.test(file))
  return file.match(/-(\d+\.\d+\.\d+)\.tgz$/)[1]
}
const [now, next] = [version(packages), version(newer)]

const stage = spawn(process.execPath, [path.join(here, 'stage.mjs'), ...(first ? [first] : []), packages, newer])
const address = await new Promise((resolve, reject) => {
  stage.stdout.once('data', (line) => resolve(String(line).trim()))
  stage.stderr.once('data', (words) => reject(new Error(String(words))))
})
process.on('exit', () => stage.kill())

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
      pnpm: at('pnpm', 'bin'),
      yarn: at('yarn', 'bin'),
      bun: at('bun', 'bin'),
    }
    // The npx of npm 8 wants the place of global packages to be there, whatever it starts.
    for (const folder of [at('prefix', 'lib'), ...Object.values(this.commands)]) fs.mkdirSync(folder, { recursive: true })
    const url = `${address}/`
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
      PNPM_HOME: at('pnpm'),
      pnpm_config_registry: url,
      BLINK_API_KEY: `blnk_ak_${'a'.repeat(32)}`,
      BLINK_APIS_URL: url,
      BLINK_APP_URL: url,
      BLINKCODE_HOME: at('blinkcode'),
      CI: '',
    }
    const name_of_path = Object.keys(process.env).find((name) => name.toUpperCase() === 'PATH')
    this.env[name_of_path] = [...Object.values(this.commands), process.env[name_of_path]].join(path.delimiter)
  }

  /** Runs a line in the person's shell, and gives what it said. */
  run(line, { cwd = this.project, code = 0, input = '', limit = 60_000 } = {}) {
    const ended = spawnSync(line, { cwd, env: this.env, shell: true, encoding: 'utf8', input, timeout: limit })
    const said = `${ended.stdout}${ended.stderr}`
    const isAsWanted = code === 'fails' ? ended.status > 0 : ended.status === code
    assert.ok(isAsWanted, `${line}\nended with ${ended.status ?? ended.signal}\n${said}`)
    return said
  }

  works(line = 'blinkcode', version = now) {
    assert.match(this.run(`${line} --version`), new RegExp(`blinkcode ${version} \\(early preview\\)`))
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
const REMOVE = {
  npm: 'npm uninstall -g',
  pnpm: 'pnpm remove -g',
  yarn: 'yarn global remove',
  bun: 'bun remove -g',
}
const ONCE = { npm: 'npx --yes', pnpm: 'pnpm dlx', bun: 'bunx' }

/** The program says this command. The words around it are free to change, and no release stops over them. */
function names(said, command) {
  assert.ok(said.includes(command), `expected the command \`${command}\` in:\n${said}`)
  return command
}

function everywhere(manager, name) {
  const computer = new Computer(manager)
  computer.run(`${ADD[manager]} ${name}@${now}`)
  computer.works()
  // The scripted account is no real one, and doctor says so. Its first line is about this copy.
  const doctor = computer.run('blinkcode doctor', { code: 1 })
  assert.match(doctor, new RegExp(`ok +program .*installed with ${manager}`, 'i'))
  assert.doesNotMatch(doctor, /another copy|Two packages/)

  // The line it says is the one that works.
  const update = computer.run('blinkcode update --check')
  assert.match(update, new RegExp(`Blink Code ${next} is available`), update)
  computer.run(names(computer.run('blinkcode update'), `${ADD[manager]} ${name}@${next}`))
  // The newer package holds the same program, so it says the same version.
  computer.works()
  assert.equal(installed(computer, manager, name), next)

  const removal = names(computer.run('blinkcode uninstall --dry-run'), `${REMOVE[manager]} ${name}`)
  computer.run(removal)
  const gone = spawnSync('blinkcode --version', { env: computer.env, shell: true })
  assert.notEqual(gone.status, 0, `${removal} left the command`)
  assert.ok(fs.existsSync(path.join(computer.home, 'blinkcode')), 'sessions and settings stay')
  computer.done()
}

/** The version that a manager has installed, by its own word. */
function installed(computer, manager, name) {
  const list = { npm: 'npm ls -g', pnpm: 'pnpm ls -g', yarn: 'yarn global list', bun: 'bun pm ls -g' }[manager]
  const said = computer.run(list)
  const before = name === ALSO ? '@blinkdotnew/' : '(?<!@blinkdotnew/)\\b'
  const found = said.match(new RegExp(`${before}blinkcode["@ ]+(\\d+\\.\\d+\\.\\d+)`))
  assert.ok(found, `${list} doesn't name it:\n${said}`)
  return found[1]
}

function once(manager) {
  const computer = new Computer(`${manager}-once`)
  for (const name of [`${MAIN}@${now}`, `${ALSO}@${now}`]) computer.works(`${ONCE[manager]} ${name}`)
  computer.done()
}

/** Somebody has 0.1.0, which had only the longer name, as npm gives it out. */
function fromTheFirst() {
  const computer = new Computer('first')
  computer.run(`npm install -g ${ALSO}@0.1.0`)
  computer.works('blinkcode', '0.1.0')
  names(computer.run('blinkcode update'), `npm install -g ${ALSO}@${next}`)
  computer.run(`npm install -g ${ALSO}@${now}`)
  computer.works()
  computer.done()
}

/** Both have the command `blinkcode`. npm lets only one have it, and docs/start.md says what to do. */
function fromOneNameToTheOther() {
  const computer = new Computer('names')
  computer.run(`npm install -g ${ALSO}@${now}`)
  assert.match(computer.run(`npm install -g ${MAIN}@${now}`, { code: 'fails' }), /EEXIST/)
  computer.works()
  const page = fs.readFileSync(path.join(here, '../../docs/start.md'), 'utf8')
  const line = page.match(/`(npm uninstall -g @blinkdotnew\/blinkcode)`/)[1]
  computer.run(line)
  computer.run(`npm install -g ${MAIN}@${now}`)
  computer.works()

  // Whoever forces it has both, and `doctor` says so.
  computer.run(`npm install -g --force ${ALSO}@${now}`)
  computer.works()
  names(computer.run('blinkcode doctor', { code: 1 }), line)
  computer.done()
}

function inOneProject() {
  const computer = new Computer('project')
  fs.writeFileSync(path.join(computer.project, 'package.json'), '{"name":"work","private":true}')
  computer.run(`npm install --ignore-scripts ${MAIN}@${now}`)
  computer.works('npx --no-install blinkcode')
  names(computer.run('npx --no-install blinkcode update'), `npm install ${MAIN}@${next}`)
  computer.done()
}

/** The starter's own file, installed by npm for everybody. */
function own(computer) {
  const modules = path.join(computer.commands.npm, isWindows ? 'node_modules' : '../lib/node_modules')
  return fs.realpathSync(path.join(modules, MAIN, 'bin/blinkcode'))
}

/** Without the program of this system nothing can start, and the words say what to do. */
function withoutTheProgram() {
  const computer = new Computer('omit')
  computer.run(`npm install -g ${MAIN}@${now}`)
  const system = `blinkcode-${process.platform}-${process.arch}`
  for (const place of placesOf(computer, system)) fs.rmSync(place, { recursive: true, force: true })
  assert.match(computer.run('blinkcode --version', { code: 1 }), /npm install -g --include=optional blinkcode\b/)
  computer.run(`npm install -g --include=optional ${MAIN}@${now}`)
  computer.works()
  computer.done()
}

/** Nothing changes at a start, so many at once are fine, and a folder that can't be written too. */
async function manyStarts() {
  const computer = new Computer('many')
  computer.run(`npm install -g ${MAIN}@${now}`)
  const folder = path.dirname(own(computer))
  fs.chmodSync(folder, 0o555)
  const before = fs.readFileSync(own(computer), 'utf8')
  const start = () =>
    new Promise((resolve) => {
      const child = spawn('blinkcode', ['--version'], { env: computer.env, cwd: computer.project, shell: isWindows })
      let said = ''
      for (const pipe of [child.stdout, child.stderr]) pipe.on('data', (part) => (said += part))
      child.on('close', (code, signal) => resolve([code ?? signal, said.trim()]))
    })
  const ends = await Promise.all(Array.from({ length: 20 }, start))
  for (const end of ends) assert.deepEqual(end, [0, `blinkcode ${now} (early preview)`])
  assert.equal(fs.readFileSync(own(computer), 'utf8'), before)
  assert.deepEqual(fs.readdirSync(folder), ['blinkcode'])
  fs.chmodSync(folder, 0o755)
  computer.done()
}

/**
 * A key in the keychain of the system, saved by one version and read by the next. macOS asks a person
 * when another program than the one that made an entry wants it, and knows programs by what they hold.
 * Only on machines of CI: it needs the real keychain, and on a person's computer a window could open.
 */
function aKeyAfterAnUpdate() {
  const computer = new Computer('keychain')
  computer.env.HOME = os.homedir()
  computer.env.USERPROFILE = os.homedir()
  for (const name of ['APPDATA', 'LOCALAPPDATA']) if (process.env[name]) computer.env[name] = process.env[name]
  const settings = { providers: { openrouter: { baseUrl: `${address}/locked/v1`, protocol: 'chat' } } }
  fs.mkdirSync(computer.env.BLINKCODE_HOME)
  fs.writeFileSync(path.join(computer.env.BLINKCODE_HOME, 'settings.json'), JSON.stringify(settings))
  computer.run(`npm install -g ${MAIN}@${now}`)
  const said = computer.run('blinkcode login openrouter --with-key', { input: 'sk-proof', limit: 10_000 })
  assert.match(said, /in the system keychain/)
  const turn = () => computer.run('blinkcode -p hello --model openrouter:one', { limit: 10_000 })
  try {
    assert.match(turn(), /It works\./)
    computer.run(`npm install -g ${MAIN}@${next}`)
    if (process.platform === 'darwin') {
      // The newer package holds the same bytes. With another name in its signature it is another
      // program for the system, as every new version of ours is.
      const program = fs.realpathSync(findProgram(computer))
      // The one for Intel has no signature at first, which only ARM asks for.
      const before = fs.readFileSync(program)
      computer.run(`codesign --force --sign - --identifier blinkcode-of-the-next-version "${program}"`)
      assert.ok(!fs.readFileSync(program).equals(before))
    }
    assert.match(turn(), /It works\./)
  } finally {
    computer.run('blinkcode logout openrouter', { limit: 10_000 })
  }
  computer.done()
}

/**
 * Skills that somebody has for other agents bring fields we don't know. Whoever has many saw a line for
 * each at every start, and no machine of CI had any. The screen itself is proved in `lived_in.rs`.
 */
function aHomeThatWasLivedIn() {
  const computer = new Computer('lived-in')
  const fields = ['inputs:\n  - name: topic', 'references:\n  - notes.md', 'author: somebody', 'tags: [mail]']
  for (let number = 0; number < 40; number += 1) {
    const folder = path.join(computer.home, number % 2 ? '.claude' : '.agents', 'skills', `skill-${number}`)
    fs.mkdirSync(folder, { recursive: true })
    const head = `name: skill-${number}\ndescription: Does thing ${number}.\n${fields[number % fields.length]}`
    fs.writeFileSync(path.join(folder, 'SKILL.md'), `---\n${head}\n---\nDo it.\n`)
  }
  computer.run(`npm install -g ${MAIN}@${now}`)
  const said = computer.run('blinkcode -p hello').split('\n').filter((line) => line.trim())
  assert.ok(said.some((line) => /It works\./.test(line)), said.join('\n'))
  assert.ok(said.length <= 2, `more than one line beside the answer:\n${said.slice(0, 12).join('\n')}`)
  computer.done()
}

/** npm packs only what `files` names, and says nothing of what it leaves out. */
function withTheLicences() {
  const computer = new Computer('licences')
  computer.run(`npm install -g ${MAIN}@${now}`)
  const program = path.join(path.dirname(findProgram(computer)), '..')
  const starter = path.join(path.dirname(own(computer)), '..')
  assert.match(fs.readFileSync(path.join(program, LICENCES), 'utf8'), /^libsqlite3-sys \d/m)
  for (const folder of [program, starter]) assert.match(fs.readFileSync(path.join(folder, 'NOTICE'), 'utf8'), /OpenAI Codex/)
  computer.done()
}

/** The program of this system, as npm has put it beside or below the starter. */
function findProgram(computer) {
  const system = `blinkcode-${process.platform}-${process.arch}/bin/blinkcode${isWindows ? '.exe' : ''}`
  return placesOf(computer, system).find((place) => fs.existsSync(place))
}

function placesOf(computer, system) {
  const folder = path.join(own(computer), '../..')
  return ['node_modules/@blinkdotnew', '../@blinkdotnew'].map((place) => path.join(folder, place, system))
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
  for (const name of [MAIN, ALSO]) {
    await prove(`${manager}: ${name}: install, start, a turn, update, uninstall`, () => everywhere(manager, name))
  }
  if (ONCE[manager]) await prove(`${ONCE[manager]}: start once`, () => once(manager))
}
if (managers.includes('npm')) {
  await prove('npm: in one project, with --ignore-scripts', inOneProject)
  await prove('npm: a home with skills for other agents', aHomeThatWasLivedIn)
  await prove('npm: the licences of what is built in', withTheLicences)
  await prove('npm: without optional dependencies', withoutTheProgram)
  await prove('npm: from the longer name to the short one', fromOneNameToTheOther)
  if (first) await prove('npm: from 0.1.0 as npm has it', fromTheFirst)
  if (process.env.GITHUB_ACTIONS && process.platform !== 'linux') {
    await prove('npm: a key in the keychain is there after an update', aKeyAfterAnUpdate)
  }
  await prove('npm: 20 starts at once, in a folder that can’t be written', manyStarts)
}
stage.kill()
process.exit(failed ? 1 : 0)
