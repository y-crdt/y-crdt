import * as Y from 'ywasm'
import * as t from 'lib0/testing'
import * as delta from 'lib0/delta'

/**
 * @param {t.TestCase} _tc
 */
export const testPrelimNode = _tc => {
  const p = new Y.Node('p')
  p.insert(0, 'hello')
  p.insert(5, ' world!')
  p.delete(11, 1)
  p.setAttr('class', 'title')
  t.compare([p.name, p.doc, p.length, p.toString()], ['p', null, 0, '<p />'])
  const doc = new Y.Doc()
  const root = doc.get('root')
  root.push([p])
  t.assert(root.get(0) === p && p.parent === root && p.doc === doc)
  t.compare(p.toString(), '<p class="title">hello world</p>')
  t.compare(p.toJSON(), { name: 'p', children: ['hello world'], attrs: { class: 'title' } })
  p.insert(0, '>')
  t.compare(p.toString(), '<p class="title">>hello world</p>')
  t.fails(() => root.push([p]))
}

/**
 * Prelim nodes nested in prelim nodes are bound once the outermost one is inserted.
 *
 * @param {t.TestCase} _tc
 */
export const testNestedPrelimNodes = _tc => {
  const outer = new Y.Node('ul')
  const inner = new Y.Node('li')
  inner.insert(0, 'item')
  outer.push([inner])
  const meta = new Y.Node()
  outer.setAttr('meta', meta)
  outer.unshift(['first']) // moves `inner` after it was buffered
  const doc = new Y.Doc()
  doc.get('root').setAttr('list', outer)
  t.assert(inner.parent === outer && meta.parent === outer && outer.get(1) === inner)
  t.assert(outer.getAttr('meta') === meta)
  t.compare(outer.toString(), '<ul meta=< />>first<li>item</li></ul>')
  const copy = Y.createDocFromUpdate(Y.encodeStateAsUpdate(doc))
  t.compare(copy.toJSON(), doc.toJSON())
}

/**
 * @param {t.TestCase} _tc
 */
export const testInsertIntegratedNodeFails = _tc => {
  const doc = new Y.Doc()
  const root = doc.get('root')
  const node = new Y.Node()
  root.push([node])
  t.fails(() => root.push([node]))
  t.fails(() => root.push([doc.get('other')]))
  const twice = new Y.Node()
  t.fails(() => root.push([twice, twice]))
  t.compare(root.length, 1)
}

/**
 * A node inserted into a deleted node is not integrated and stays prelim.
 *
 * @param {t.TestCase} _tc
 */
export const testInsertIntoDeletedNode = _tc => {
  const doc = new Y.Doc()
  const root = doc.get('root')
  const parent = new Y.Node()
  root.push([parent])
  root.delete(0, 1)
  const node = new Y.Node()
  node.insert(0, 'a')
  parent.push([node])
  t.assert(node.doc === null)
  root.push([node])
  t.assert(node.doc === doc && node.parent === root)
  t.compare(node.toString(), 'a')
}

/**
 * @param {t.TestCase} _tc
 */
export const testNodeIdentity = _tc => {
  const doc = new Y.Doc()
  const root = doc.get('root')
  root.push([new Y.Node(), new Y.Node()])
  const first = root.get(0)
  t.assert(first === root.get(0) && first === root.toArray()[0] && first !== root.get(1))
  t.assert(first.parent === root)
  const remote = new Y.Doc()
  Y.applyUpdate(remote, Y.encodeStateAsUpdate(doc))
  const rroot = remote.get('root')
  /** @type {any} */
  let target = null
  rroot.get(0).observe((/** @type {Y.YEvent} */ e) => { target = e.target })
  first.setAttr('k', 1)
  Y.applyUpdate(remote, Y.encodeStateAsUpdate(doc))
  t.assert(target === rroot.get(0))
}

/**
 * @param {t.TestCase} _tc
 */
export const testNestedDeltaObjects = _tc => {
  const root = new Y.Doc().get('root')
  root.applyDelta({
    children: [{ type: 'insert', insert: [{ type: 'delta', name: 'b', children: [{ type: 'insert', insert: 'bold' }] }] }],
    attrs: { cfg: { type: 'insert', value: { type: 'delta', attrs: { x: { type: 'insert', value: 1 } } } } }
  })
  t.compare(root.toJSON(), { children: [{ name: 'b', children: ['bold'] }], attrs: { cfg: { attrs: { x: 1 } } } })
  root.applyDelta({
    children: [{ type: 'modify', value: { children: [{ type: 'retain', retain: 4 }, { type: 'insert', insert: '!' }] } }],
    attrs: { cfg: { type: 'modify', value: { attrs: { y: { type: 'insert', value: 2 } } } } }
  })
  t.compare(root.toJSON(), { children: [{ name: 'b', children: ['bold!'] }], attrs: { cfg: { attrs: { x: 1, y: 2 } } } })
}

/**
 * Values passed to mutators stay plain, even if they look like nodes or subdocuments.
 *
 * @param {t.TestCase} _tc
 */
export const testNodeLikeValues = _tc => {
  const doc = new Y.Doc()
  const root = doc.get('root')
  const pm = { type: 'doc', content: [{ type: 'paragraph' }] }
  const d = { type: 'delta', children: [{ type: 'insert', insert: 'x' }] }
  root.setAttr('pm', pm)
  root.push([pm, d])
  const prelim = new Y.Node()
  prelim.setAttr('d', d)
  root.push([prelim])
  t.compare(root.getAttr('pm'), pm)
  t.compare(root.toArray().slice(0, 2), [pm, d])
  t.compare(prelim.getAttr('d'), d)
  t.assert(doc.getSubdocs().size === 0)
  const remote = new Y.Doc()
  Y.applyUpdate(remote, Y.encodeStateAsUpdate(doc))
  t.compare(remote.get('root').getAttr('pm'), pm)
}

/**
 * Prelim nodes inside `modify` ops are bound too.
 *
 * @param {t.TestCase} _tc
 */
export const testPrelimNodeInModify = _tc => {
  const root = new Y.Doc().get('root')
  root.push([new Y.Node()])
  const child = new Y.Node('c')
  root.applyDelta({ children: [{ type: 'modify', value: { children: [{ type: 'insert', insert: [child] }] } }] })
  t.assert(child.parent === root.get(0))
}

/**
 * Deltas carrying `toJSON()` (lib0 deltas) are accepted.
 *
 * @param {t.TestCase} _tc
 */
export const testToJSONDelta = _tc => {
  const text = new Y.Doc().get('text')
  text.applyDelta(delta.create().insert('abc', { bold: true }).insert([1]))
  text.applyDelta({ toJSON: () => ({ children: [{ type: 'retain', retain: 1 }, { delete: 1 }] }) })
  t.compare(text.toDelta(), { children: [{ type: 'insert', insert: 'ac', format: { bold: true } }, { type: 'insert', insert: [1] }] })
  t.assert(text.applyDelta({}) === null)
}

/**
 * @param {t.TestCase} _tc
 */
export const testToDeltaDeep = _tc => {
  const doc = new Y.Doc()
  const root = doc.get('root')
  const child = new Y.Node('b')
  root.push(['a', child])
  child.insert(0, 'x')
  t.assert(root.toDelta().children[0].insert[1] === child)
  const deep = root.toDeltaDeep()
  t.compare(deep, { children: [{ type: 'insert', insert: ['a', { type: 'delta', name: 'b', children: [{ type: 'insert', insert: 'x' }] }] }] })
  const copy = new Y.Node()
  doc.get('copy').push([copy])
  copy.applyDelta(deep)
  t.compare(copy.toJSON(), root.toJSON())
  t.compare(Y.Node.from(deep).toDelta(), {})
}

/**
 * @param {t.TestCase} _tc
 */
export const testObserveUnobserve = _tc => {
  const root = new Y.Doc().get('root')
  let calls = 0
  const f = root.observe(() => { calls++ })
  root.push([1])
  t.compare(calls, 1)
  root.unobserve(f)
  root.push([2])
  t.compare(calls, 1)
}

/**
 * `observeDeep` gets a single event of the observed node (yjs v14).
 *
 * @param {t.TestCase} _tc
 */
export const testObserveDeep = _tc => {
  const doc = new Y.Doc()
  const root = doc.get('root')
  const a = new Y.Node()
  const b = new Y.Node()
  root.push([a, b])
  /** @type {Array<any>} */
  const events = []
  const f = root.observeDeep((/** @type {Y.YEvent} */ e, /** @type {Y.Transaction} */ tr) => { events.push([e.target, e.currentTarget, e.childListChanged, e.deltaDeep, tr.origin]) })
  doc.transact(() => {
    a.insert(0, 'x')
    b.setAttr('k', 1)
  }, 'origin')
  t.compare(events.length, 1)
  t.assert(events[0][0] === root && events[0][1] === root && events[0][2] === false)
  t.compare(events[0][3], {
    children: [
      { type: 'modify', value: { children: [{ type: 'insert', insert: 'x' }] } },
      { type: 'modify', value: { attrs: { k: { type: 'insert', value: 1 } } } }
    ]
  })
  t.compare(events[0][4], 'origin')
  root.unobserveDeep(f)
  a.insert(0, 'y')
  t.compare(events.length, 1)
}

/**
 * @param {t.TestCase} _tc
 */
export const testDeltaEvent = _tc => {
  const doc = new Y.Doc()
  const root = doc.get('root')
  const child = new Y.Node()
  root.push([child])
  /** @type {Array<any>} */
  const changes = []
  const f = root.on('delta', (/** @type {any} */ d, /** @type {any} */ origin) => changes.push([d, origin]))
  child.setAttr('k', 1)
  root.applyDelta({ children: [{ type: 'retain', retain: 1 }, { type: 'insert', insert: [2] }] }, 'me')
  t.compare(changes, [
    [{ children: [{ type: 'modify', value: { attrs: { k: { type: 'insert', value: 1 } } } }] }, null],
    [{ children: [{ type: 'retain', retain: 1 }, { type: 'insert', insert: [2] }] }, 'me']
  ])
  root.off('delta', f)
  root.push([3])
  t.compare(changes.length, 2)
  root.on('delta', () => changes.push('again'))
  root.destroy() // removes 'delta' listeners
  root.push([4])
  t.compare(changes.length, 2)
}

/**
 * Events of nodes which are no longer referenced are dispatched to listeners of their ancestors.
 *
 * @param {t.TestCase} _tc
 */
export const testEventDeltaRevivesNodes = _tc => {
  const doc = new Y.Doc()
  const root = doc.get('root')
  /** @type {any} */
  let d = null
  root.observe((/** @type {Y.YEvent} */ e) => { d = e.delta })
  const child = new Y.Node('x')
  root.insert(0, [child, 1])
  t.assert(d.children[0].insert[0] === child)
  t.compare(d.children[0].insert[1], 1)
}

/**
 * @param {t.TestCase} _tc
 */
export const testReaders = _tc => {
  const root = new Y.Doc().get('root')
  root.insert(0, 'abc')
  root.insert(3, [{ a: 1 }, null, new Uint8Array([1, 2]), 2n ** 60n])
  t.compare(root.toArray(), ['abc', { a: 1 }, null, new Uint8Array([1, 2]), 2n ** 60n])
  t.compare(root.slice(1, 4), ['b', 'c', { a: 1 }])
  t.compare(root.get(1), 'b')
  t.compare(root.map((/** @type {any} */ x, /** @type {number} */ i) => i), [0, 1, 2, 3, 4])
  root.setAttr('x', 1)
  root.setAttr('y', 'v')
  /** @type {Array<any>} */
  const attrs = []
  root.forEachAttr((v, k, n) => attrs.push([k, v, n === root]))
  t.compare(attrs.sort(), [['x', 1, true], ['y', 'v', true]])
  root.clearAttrs()
  t.compare(root.getAttrs(), {})
  t.compare(root.attrSize, 0)
}

/**
 * @param {t.TestCase} _tc
 */
export const testPathAndParents = _tc => {
  const root = new Y.Doc().get('root')
  const a = root.setAttr('a', new Y.Node())
  a.push(['x', new Y.Node()])
  const b = a.get(1)
  t.compare(Y.getPathTo(root, b), ['a', 1])
  t.compare(Y.getPathTo(a, b), [1])
  t.assert(Y.isParentOf(root, b) && Y.isParentOf(a, b) && !Y.isParentOf(b, a))
}

/**
 * Listeners added to a prelim node work once it's inserted.
 *
 * @param {t.TestCase} _tc
 */
export const testPrelimNodeListeners = _tc => {
  const root = new Y.Doc().get('root')
  const node = new Y.Node()
  /** @type {Array<any>} */
  const events = []
  node.observe((/** @type {Y.YEvent} */ e) => events.push(e.delta))
  root.push([node]) // a new node doesn't emit events
  node.insert(0, 'a')
  t.compare(events, [{ children: [{ type: 'insert', insert: 'a' }] }])
}

/**
 * JS values round trip like in yjs, both locally and through an update. yrs `Any` has no BigInt:
 * BigInts are read back as numbers when safe, and sent as float64 when representable.
 *
 * @param {t.TestCase} _tc
 */
export const testValueRoundTrip = _tc => {
  const values = () => [undefined, null, true, false, 0, 1, -1.5, 2 ** 53 - 1, 1e300, 'x', new Uint8Array([1, 2]), [1, [2, undefined]], { a: { b: null, c: [true] }, u: undefined }]
  const doc = new Y.Doc()
  doc.get('a').insert(0, values())
  doc.get('m').setAttr('k', { nested: values() })
  doc.get('b').insert(0, [5n, 2n ** 60n, -(2n ** 60n)])
  const remote = Y.createDocFromUpdate(Y.encodeStateAsUpdate(doc))
  for (const d of [doc, remote]) {
    t.compare(d.get('a').toArray(), values())
    t.compare(d.get('m').getAttr('k'), { nested: values() })
    t.assert(d.get('a').get(0) === undefined && d.get('a').get(1) === null)
  }
  t.compare(doc.get('b').toArray(), [5, 2n ** 60n, -(2n ** 60n)])
  t.compare(remote.get('b').toArray(), [5, 2 ** 60, -(2 ** 60)])
}
