// Fixes up wasm-pack output in `wasm/`: keeps it publishable and loadable from this ESM package.
import fs from 'node:fs'
import path from 'node:path'
import { fileURLToPath } from 'node:url'

const dir = path.join(path.dirname(fileURLToPath(import.meta.url)), '..', 'wasm')
// wasm-pack ignores all of its output, which would make `npm publish` skip it
fs.rmSync(path.join(dir, '.gitignore'), { force: true })
// `--target nodejs` emits CommonJS, while this package is `"type": "module"`
fs.writeFileSync(path.join(dir, 'package.json'), '{ "type": "commonjs" }\n')
// npm shows the crate's README and LICENSE
for (const file of ['README.md', 'LICENSE']) {
  fs.copyFileSync(path.join(dir, '..', '..', file), path.join(dir, '..', file))
}
