import * as Y from 'ywasm'
import * as t from 'lib0/testing'
import { init, compare } from './testHelper.js'

/**
 * https://github.com/yjs/yjs/issues/308
 *
 * @param {t.TestCase} _tc
 */
export const testDiffStateVectorOfUpdateIsEmpty = _tc => {
  const ydoc = new Y.Doc()
  /** @type {any} */
  let sv = null
  ydoc.get().insert(0, 'a')
  ydoc.on('update', (/** @type {Uint8Array} */ update) => { sv = Y.encodeStateVectorFromUpdate(update) })
  // should produce an update with an empty state vector (because previous ops are missing)
  ydoc.get().insert(0, 'a')
  t.assert(sv !== null && sv.byteLength === 1 && sv[0] === 0)
}

/**
 * https://github.com/yjs/yjs/issues/308
 *
 * @param {t.TestCase} _tc
 */
export const testDiffStateVectorOfUpdateIgnoresSkips = _tc => {
  const ydoc = new Y.Doc()
  /** @type {Array<Uint8Array>} */
  const updates = []
  ydoc.on('update', (/** @type {Uint8Array} */ update) => { updates.push(update) })
  ydoc.get().insert(0, 'a')
  ydoc.get().insert(0, 'b')
  ydoc.get().insert(0, 'c')
  const update13 = Y.mergeUpdates([updates[0], updates[2]])
  const state = Y.decodeStateVector(Y.encodeStateVectorFromUpdate(update13))
  t.assert(state.get(ydoc.clientID) === 1)
  t.assert(state.size === 1)
}

/**
 * @typedef {Object} Enc
 * @property {function(Array<Uint8Array>):Uint8Array} mergeUpdates
 * @property {function(Y.Doc, Uint8Array=):Uint8Array} encodeStateAsUpdate
 * @property {function(Y.Doc, Uint8Array):void} applyUpdate
 * @property {function(Uint8Array):Uint8Array} encodeStateVectorFromUpdate
 * @property {function(Uint8Array, Uint8Array):Uint8Array} diffUpdate
 * @property {'update'|'updateV2'} updateEventName
 * @property {string} description
 */

/** @type {Enc} */
const encV1 = {
  mergeUpdates: Y.mergeUpdates,
  encodeStateAsUpdate: Y.encodeStateAsUpdate,
  applyUpdate: Y.applyUpdate,
  encodeStateVectorFromUpdate: Y.encodeStateVectorFromUpdate,
  diffUpdate: Y.diffUpdate,
  updateEventName: 'update',
  description: 'V1'
}

/** @type {Enc} */
const encV2 = {
  mergeUpdates: Y.mergeUpdatesV2,
  encodeStateAsUpdate: Y.encodeStateAsUpdateV2,
  applyUpdate: Y.applyUpdateV2,
  encodeStateVectorFromUpdate: Y.encodeStateVectorFromUpdateV2,
  diffUpdate: Y.diffUpdateV2,
  updateEventName: 'updateV2',
  description: 'V2'
}

/** @type {Enc} */
const encDoc = {
  mergeUpdates: updates => {
    const ydoc = new Y.Doc({ gc: false })
    updates.forEach(update => Y.applyUpdateV2(ydoc, update))
    return Y.encodeStateAsUpdateV2(ydoc)
  },
  encodeStateAsUpdate: Y.encodeStateAsUpdateV2,
  applyUpdate: Y.applyUpdateV2,
  encodeStateVectorFromUpdate: Y.encodeStateVectorFromUpdateV2,
  diffUpdate: (update, sv) => {
    const ydoc = new Y.Doc({ gc: false })
    Y.applyUpdateV2(ydoc, update)
    return Y.encodeStateAsUpdateV2(ydoc, sv)
  },
  updateEventName: 'updateV2',
  description: 'Merge via Y.Doc'
}

const encoders = [encV1, encV2, encDoc]

/**
 * @param {t.TestCase} tc
 */
export const testMergeUpdates = tc => {
  const { users, array0, array1 } = init(tc, { users: 3 })
  array0.insert(0, [1])
  array1.insert(0, [2])
  const states = encoders.map(enc => users.map((/** @type {Y.Doc} */ u) => enc.encodeStateAsUpdate(u)))
  compare(users)
  const expected = array0.toArray()
  encoders.forEach((enc, i) => {
    const merged = new Y.Doc()
    enc.applyUpdate(merged, enc.mergeUpdates(states[i]))
    t.compareArrays(merged.get('array').toArray(), expected)
  })
}

/**
 * @param {t.TestCase} tc
 */
export const testKeyEncoding = tc => {
  const { users, text0, text1 } = init(tc, { users: 2 })
  text0.insert(0, 'a', { italic: true })
  text0.insert(0, 'b')
  text0.insert(0, 'c', { italic: true })
  Y.applyUpdateV2(users[1], Y.encodeStateAsUpdateV2(users[0]))
  t.compare(text1.toDelta(), {
    children: [
      { type: 'insert', insert: 'c', format: { italic: true } },
      { type: 'insert', insert: 'b' },
      { type: 'insert', insert: 'a', format: { italic: true } }
    ]
  })
  compare(users)
}

/**
 * @param {Y.Doc} ydoc
 * @param {Array<Uint8Array>} updates
 * @param {Enc} enc
 */
const checkUpdateCases = (ydoc, updates, enc) => {
  const cases = []
  // Case 1: Simple case, simply merge everything
  cases.push(enc.mergeUpdates(updates))
  // Case 2: Overlapping updates
  cases.push(enc.mergeUpdates([enc.mergeUpdates(updates.slice(2)), enc.mergeUpdates(updates.slice(0, 2))]))
  // Case 3: Overlapping updates
  cases.push(enc.mergeUpdates([enc.mergeUpdates(updates.slice(2)), enc.mergeUpdates(updates.slice(1, 3)), updates[0]]))
  // Case 4: Separated updates (containing skips)
  cases.push(enc.mergeUpdates([enc.mergeUpdates([updates[0], updates[2]]), enc.mergeUpdates([updates[1], updates[3]]), enc.mergeUpdates(updates.slice(4))]))
  // Case 5: overlapping with many duplicates
  cases.push(enc.mergeUpdates(cases))
  for (const mergedUpdates of cases) {
    const merged = new Y.Doc({ gc: false })
    enc.applyUpdate(merged, mergedUpdates)
    t.compareArrays(merged.get().toArray(), ydoc.get().toArray())
    t.compare(Y.encodeStateVector(merged), enc.encodeStateVectorFromUpdate(mergedUpdates))
    for (let j = 1; j < updates.length; j++) {
      // a diff against the state of first `j` updates restores the document
      const targetSV = enc.encodeStateVectorFromUpdate(enc.mergeUpdates(updates.slice(0, j)))
      const diffed = enc.diffUpdate(mergedUpdates, targetSV)
      const part = new Y.Doc({ gc: false })
      enc.applyUpdate(part, enc.mergeUpdates(updates.slice(0, j)))
      enc.applyUpdate(part, diffed)
      t.compareArrays(part.get().toArray(), ydoc.get().toArray())
    }
  }
}

/**
 * @param {t.TestCase} _tc
 */
export const testMergeUpdates1 = _tc => {
  for (const enc of encoders) {
    const ydoc = new Y.Doc({ gc: false })
    /** @type {Array<Uint8Array>} */
    const updates = []
    ydoc.on(enc.updateEventName, (/** @type {Uint8Array} */ update) => { updates.push(update) })
    const array = ydoc.get()
    array.insert(0, [1])
    array.insert(0, [2])
    array.insert(0, [3])
    array.insert(0, [4])
    checkUpdateCases(ydoc, updates, enc)
  }
}

/**
 * @param {t.TestCase} _tc
 */
export const testMergeUpdates2 = _tc => {
  for (const enc of encoders) {
    const ydoc = new Y.Doc({ gc: false })
    /** @type {Array<Uint8Array>} */
    const updates = []
    ydoc.on(enc.updateEventName, (/** @type {Uint8Array} */ update) => { updates.push(update) })
    const array = ydoc.get()
    array.insert(0, [1, 2])
    array.delete(1, 1)
    array.insert(0, [3, 4])
    array.delete(1, 2)
    checkUpdateCases(ydoc, updates, enc)
  }
}

/**
 * @param {t.TestCase} _tc
 */
export const testMergeUpdatesStressTest = _tc => {
  const N = 100
  const M = 100
  for (const enc of encoders) {
    /** @type {Array<Uint8Array>} */
    const updates = []
    let state = enc.encodeStateAsUpdate(new Y.Doc())
    for (let clientID = 0; clientID < N; clientID++) {
      // every client continues the document of the previous one
      const ydoc = new Y.Doc({ gc: false, clientID })
      enc.applyUpdate(ydoc, state)
      ydoc.on(enc.updateEventName, (/** @type {Uint8Array} */ update) => { updates.push(update) })
      for (let i = 0; i < M; i++) {
        ydoc.get().push([i])
      }
      state = enc.encodeStateAsUpdate(ydoc)
    }
    const merged = new Y.Doc()
    t.measureTime(`merge via mergeUpdates (${enc.description})`, () => {
      enc.applyUpdate(merged, enc.mergeUpdates(updates))
    })
    const expected = new Y.Doc()
    enc.applyUpdate(expected, state)
    t.compare(merged.get().length, N * M)
    t.compareArrays(merged.get().toArray(), expected.get().toArray())
  }
}

/**
 * @param {t.TestCase} _tc
 */
export const testMergePendingUpdates = _tc => {
  const yDoc = new Y.Doc()
  /** @type {Array<Uint8Array>} */
  const serverUpdates = []
  yDoc.on('update', (/** @type {Uint8Array} */ update) => { serverUpdates.push(update) })
  const yText = yDoc.get('textBlock')
  for (const c of 'ronen') {
    yText.applyDelta({ children: [{ type: 'insert', insert: c }] })
  }
  const yDoc1 = new Y.Doc()
  Y.applyUpdate(yDoc1, serverUpdates[0])
  const update1 = Y.encodeStateAsUpdate(yDoc1)
  const yDoc2 = new Y.Doc()
  Y.applyUpdate(yDoc2, update1)
  Y.applyUpdate(yDoc2, serverUpdates[1])
  const update2 = Y.encodeStateAsUpdate(yDoc2)
  const yDoc3 = new Y.Doc()
  Y.applyUpdate(yDoc3, update2)
  Y.applyUpdate(yDoc3, serverUpdates[3])
  const update3 = Y.encodeStateAsUpdate(yDoc3)
  const yDoc4 = new Y.Doc()
  Y.applyUpdate(yDoc4, update3)
  Y.applyUpdate(yDoc4, serverUpdates[2])
  const update4 = Y.encodeStateAsUpdate(yDoc4)
  const yDoc5 = new Y.Doc()
  Y.applyUpdate(yDoc5, update4)
  Y.applyUpdate(yDoc5, serverUpdates[4])
  t.compareStrings(yDoc5.get('textBlock').toString(), 'nenor')
}

/**
 * @param {t.TestCase} _tc
 */
export const testConvertUpdateFormat = _tc => {
  const doc = new Y.Doc()
  doc.get('text').insert(0, 'hello', { bold: true })
  doc.get('map').setAttr('k', [1, { a: 'b' }])
  const v1 = Y.encodeStateAsUpdate(doc)
  const v2 = Y.convertUpdateFormatV1ToV2(v1)
  t.compare(Y.createDocFromUpdateV2(v2).toJSON(), doc.toJSON())
  t.compare(Y.createDocFromUpdate(Y.convertUpdateFormatV2ToV1(v2)).toJSON(), doc.toJSON())
  t.compare(Y.cloneDoc(doc).toJSON(), doc.toJSON())
  t.compare(Y.encodeStateVectorFromUpdateV2(v2), Y.encodeStateVector(doc))
  t.compare(Y.encodeStateVector(Y.decodeStateVector(Y.encodeStateVector(doc))), Y.encodeStateVector(doc))
}

/**
 * An update missing its predecessor is pending until it arrives.
 *
 * @param {t.TestCase} _tc
 */
export const testPendingUpdate = _tc => {
  const doc = new Y.Doc()
  /** @type {Array<Uint8Array>} */
  const updates = []
  doc.on('update', (/** @type {Uint8Array} */ u) => updates.push(u))
  doc.get('text').insert(0, 'a')
  doc.get('text').insert(1, 'b')
  const remote = new Y.Doc()
  Y.applyUpdate(remote, updates[1])
  t.compare(remote.get('text').toString(), '')
  // pending updates are a part of encoded state
  const copy = Y.createDocFromUpdate(Y.encodeStateAsUpdate(remote))
  Y.applyUpdate(remote, updates[0])
  Y.applyUpdate(copy, updates[0])
  t.compare(remote.get('text').toString(), 'ab')
  t.compare(copy.get('text').toString(), 'ab')
}
