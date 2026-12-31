// A small npm registry for proving packages before they are published. It has the packages of the
// given folders and nothing else, so nothing can come from the real one by accident.
//
// node packaging/npm/registry.mjs <port> <folder>…
import { createHash } from 'node:crypto'
import fs from 'node:fs'
import http from 'node:http'
import path from 'node:path'
import zlib from 'node:zlib'

const [port, ...folders] = process.argv.slice(2)
const base = `http://127.0.0.1:${port}`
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

const server = http.createServer((request, response) => {
  const url = decodeURIComponent(new URL(request.url, base).pathname)
  const send = (status, type, body) => {
    response.writeHead(status, { 'content-type': type, 'content-length': body.length })
    response.end(body)
  }
  if (files.has(url)) return send(200, 'application/octet-stream', files.get(url))
  const tags = url.match(/^\/-\/package\/(.+)\/dist-tags$/)
  const found = packages.get(tags ? tags[1] : url.slice(1))
  if (!found) return send(404, 'application/json', Buffer.from('{"error":"not found"}'))
  send(200, 'application/json', Buffer.from(JSON.stringify(tags ? found['dist-tags'] : found)))
})
server.listen(Number(port), '127.0.0.1', () => console.log(`${packages.size} packages at ${base}`))
