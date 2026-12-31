// What prove.mjs needs from the world, in a process of its own: a small npm registry that has the
// packages of the given folders and nothing else, so nothing can come from the real one by
// accident, and a model that says "It works." to every prompt.
//
// node packaging/npm/stage.mjs <folder>…
// Its first line of output is its address.
import { createHash } from 'node:crypto'
import fs from 'node:fs'
import http from 'node:http'
import path from 'node:path'
import zlib from 'node:zlib'

const folders = process.argv.slice(2)
let base
const packages = new Map()
const files = new Map()

/** `package/package.json` out of a packed package. */
function manifest(bytes) {
  const tar = zlib.gunzipSync(bytes)
  for (let at = 0; at + 512 <= tar.length; ) {
    const name = tar.toString('utf8', at, at + 100).replace(/\0.*$/s, '')
    const size = parseInt(tar.toString('utf8', at + 124, at + 136), 8) || 0
    if (name === 'package/package.json') return JSON.parse(tar.toString('utf8', at + 512, at + 512 + size))
    at += 512 + Math.ceil(size / 512) * 512
  }
  throw new Error('no package.json')
}

/** In the form of Chat Completions. */
function answer(response) {
  response.writeHead(200, { 'content-type': 'text/event-stream' })
  const say = (choice, more) => response.write(`data: ${JSON.stringify({ id: 'x', choices: [choice], ...more })}\n\n`)
  say({ index: 0, delta: { role: 'assistant', content: 'It works.' }, finish_reason: null })
  say({ index: 0, delta: {}, finish_reason: 'stop' }, { usage: { prompt_tokens: 1, completion_tokens: 1 } })
  response.end('data: [DONE]\n\n')
}

const server = http.createServer()
server.listen(0, '127.0.0.1')
await new Promise((resolve) => server.once('listening', resolve))
base = `http://127.0.0.1:${server.address().port}`
for (const folder of folders) {
  for (const file of fs.readdirSync(folder).filter((file) => file.endsWith('.tgz'))) {
    const bytes = fs.readFileSync(path.join(folder, file))
    const about = manifest(bytes)
    const place = `/files/${about.version}/${file}`
    files.set(place, bytes)
    const known = packages.get(about.name) ?? { name: about.name, 'dist-tags': {}, versions: {}, time: {} }
    known.versions[about.version] = {
      ...about,
      _id: `${about.name}@${about.version}`,
      dist: {
        tarball: base + place,
        shasum: createHash('sha1').update(bytes).digest('hex'),
        integrity: `sha512-${createHash('sha512').update(bytes).digest('base64')}`,
      },
    }
    // Old enough for package managers that wait before they take something new.
    known.time[about.version] = '2020-01-01T00:00:00.000Z'
    // The folders come in the order of their release.
    known['dist-tags'].latest = about.version
    packages.set(about.name, known)
  }
}

server.on('request', (request, response) => {
  request.resume()
  const url = decodeURIComponent(new URL(request.url, base).pathname)
  const send = (status, type, body) => {
    response.writeHead(status, { 'content-type': type, 'content-length': body.length })
    response.end(body)
  }
  // Another provider, which answers only to the key that prove.mjs has saved for it.
  const isLocked = url.startsWith('/locked/') && request.headers.authorization !== 'Bearer sk-proof'
  if (isLocked) return send(401, 'application/json', Buffer.from('{"error":{"message":"no such key"}}'))
  if (url === '/locked/v1/models') return send(200, 'application/json', Buffer.from('{"data":[{"id":"one"}]}'))
  if (url.endsWith('/chat/completions')) return answer(response)
  if (url.startsWith('/api/')) return send(200, 'application/json', Buffer.from('{"data":{"plan":"pro"}}'))
  if (files.has(url)) return send(200, 'application/octet-stream', files.get(url))
  const tags = url.match(/^\/-\/package\/(.+)\/dist-tags$/)
  const found = packages.get(tags ? tags[1] : url.slice(1))
  if (!found) return send(404, 'application/json', Buffer.from('{"error":"not found"}'))
  send(200, 'application/json', Buffer.from(JSON.stringify(tags ? found['dist-tags'] : found)))
})
console.log(base)
