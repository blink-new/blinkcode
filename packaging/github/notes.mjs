// The notes of a release on GitHub, out of CHANGELOG.md: node packaging/github/notes.mjs <version>
//
// A section begins with one or two sentences and up to three points, before its first heading. They stand on top.
import fs from 'node:fs'
import path from 'node:path'
import { fileURLToPath } from 'node:url'

const root = path.join(path.dirname(fileURLToPath(import.meta.url)), '../..')
const version = process.argv[2]
const whole = fs.readFileSync(path.join(root, 'CHANGELOG.md'), 'utf8')
const start = whole.indexOf(`\n## [${version}] - `)
if (!version || start < 0) throw new Error(`CHANGELOG.md has no section for ${version}`)
const from = whole.indexOf('\n', start + 1) + 1
const next = whole.indexOf('\n## [', from)
const section = whole.slice(from, next < 0 ? undefined : next).trim()
const at = section.search(/^#{3,} /m)
const [top, rest] = at < 0 ? [section, ''] : [section.slice(0, at).trim(), section.slice(at).trim()]
if (!top) throw new Error(`The section for ${version} has to begin with what matters most, before its first heading`)
const points = top.match(/^- /gm)?.length ?? 0
if (points > 3) throw new Error(`The section for ${version} begins with ${points} points. Three are enough`)
// The links of the changelog begin at the top of the repository.
const linked = (text) =>
  text.replace(/\]\((?!https?:|#)([^)]+)\)/g, `](https://github.com/blink-new/blinkcode/blob/v${version}/$1)`)

console.log(`${linked(top)}

## Install or update

\`\`\`
npm install -g blinkcode
\`\`\`

Have it already? Run \`blinkcode update\`.${rest ? `\n\n## Everything that changed\n\n${linked(rest)}` : ''}

## Check what you downloaded

\`SHA256SUMS\` has the sum of each file. GitHub also keeps a signed record of which commit and which workflow built it:

\`\`\`
gh attestation verify blinkcode-x86_64-unknown-linux-musl.tar.gz --repo blink-new/blinkcode
\`\`\`

If Blink Code helps you, [give it a star](https://github.com/blink-new/blinkcode).`)
