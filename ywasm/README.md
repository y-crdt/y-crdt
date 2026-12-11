# Ywasm

WebAssembly bindings of [Yrs](../yrs/README.md) - a Rust port of the [Yjs](https://github.com/yjs/yjs)
CRDT - exposing the Yjs v14 API (`Doc`, `Node`, `UndoManager`, update encoding...).
Documents created by ywasm and Yjs v14 can exchange updates.

## Example

```js
import * as Y from 'ywasm'

const doc = new Y.Doc()
const text = doc.get('text')

text.observe(event => console.log('changed:', event.delta))

// append text to our collaborative document
text.insert(0, 'hello world', { bold: true })

// nodes are text, arrays, maps and XML elements at once
const p = new Y.Node('p')
p.setAttr('class', 'title')
p.insert(0, 'paragraph')
doc.get('content').push([p, 42])

// group changes into a single transaction
doc.transact(() => {
  text.delete(0, 6)
  text.applyDelta({ children: [{ type: 'retain', retain: 5 }, { type: 'insert', insert: '!' }] })
}, 'my-origin')

// simulate update with remote peer
const remoteDoc = new Y.Doc()
// state vector describes what the remote document already has
const remoteSV = Y.encodeStateVector(remoteDoc)
// differential update with changes missing on the remote side
const update = Y.encodeStateAsUpdate(doc, remoteSV)
Y.applyUpdate(remoteDoc, update)

console.log(remoteDoc.get('text').toString()) // world!
console.log(remoteDoc.get('content').toString()) // <p class="title">paragraph</p>42

// undo/redo local changes of the `text`
const undoManager = new Y.UndoManager(text)
text.insert(0, '>')
undoManager.undo()
```

## Building

```sh
cd js
npm install
npm run build # wasm-pack build into js/wasm
npm run types # TypeScript declarations into js/types
```

The npm package is the `js` directory. Tests live in [tests-wasm](../tests-wasm).
