import * as Y from 'ywasm'
import * as t from 'lib0/testing'
import { init } from './testHelper.js'

/**
 * @param {Array<[string, any?]>} ops
 * @return {any}
 */
const text = (...ops) => ({ children: ops.map(([insert, format]) => format == null ? { type: 'insert', insert } : { type: 'insert', insert, format }) })

/**
 * @param {t.TestCase} _tc
 */
export const testInconsistentFormat = _tc => {
  /**
   * @param {Y.Doc} ydoc
   */
  const testYjsMerge = ydoc => {
    const content = ydoc.get('text')
    content.format(0, 6, { bold: null })
    content.format(6, 4, { type: 'text' })
    t.compare(content.toDelta(), text(['Merge Test', { type: 'text' }], [' After', { type: 'text', italic: true }]))
  }
  const initializeYDoc = () => {
    const yDoc = new Y.Doc({ gc: false })
    const content = yDoc.get('text')
    content.insert(0, ' After', { type: 'text', italic: true })
    content.insert(0, 'Test', { type: 'text' })
    content.insert(0, 'Merge ', { type: 'text', bold: true })
    return yDoc
  }
  testYjsMerge(initializeYDoc())
  const yDoc = new Y.Doc({ gc: false })
  Y.applyUpdate(yDoc, Y.encodeStateAsUpdate(initializeYDoc()))
  testYjsMerge(yDoc)
}

/**
 * @param {t.TestCase} tc
 */
export const testInfiniteCaptureTimeout = tc => {
  const { array0 } = init(tc, { users: 3 })
  const undoManager = new Y.UndoManager(array0, { captureTimeout: Number.MAX_VALUE })
  array0.push([1, 2, 3])
  undoManager.stopCapturing()
  array0.push([4, 5, 6])
  undoManager.undo()
  t.compare(array0.toArray(), [1, 2, 3])
}

/**
 * Changes made within `captureTimeout` are merged into one stack item.
 *
 * @param {t.TestCase} _tc
 */
export const testCaptureTimeout = async _tc => {
  const array = new Y.Doc().get()
  const undoManager = new Y.UndoManager(array, { captureTimeout: 20 })
  array.push([1])
  array.push([2])
  t.compare(undoManager.undoStack.length, 1)
  await new Promise(resolve => setTimeout(resolve, 30))
  array.push([3])
  t.compare(undoManager.undoStack.length, 2)
  undoManager.undo()
  t.compare(array.toArray(), [1, 2])
}

/**
 * @param {t.TestCase} tc
 */
export const testUndoText = tc => {
  const { testConnector, text0, text1 } = init(tc, { users: 3 })
  const undoManager = new Y.UndoManager(text0)
  // items that are added & deleted in the same transaction won't be undo
  text0.insert(0, 'test')
  text0.delete(0, 4)
  undoManager.undo()
  t.assert(text0.toString() === '')
  // follow redone items
  text0.insert(0, 'a')
  undoManager.stopCapturing()
  text0.delete(0, 1)
  undoManager.stopCapturing()
  undoManager.undo()
  t.assert(text0.toString() === 'a')
  undoManager.undo()
  t.assert(text0.toString() === '')
  text0.insert(0, 'abc')
  text1.insert(0, 'xyz')
  testConnector.syncAll()
  undoManager.undo()
  t.assert(text0.toString() === 'xyz')
  undoManager.redo()
  t.assert(text0.toString() === 'abcxyz')
  testConnector.syncAll()
  text1.delete(0, 1)
  testConnector.syncAll()
  undoManager.undo()
  t.assert(text0.toString() === 'xyz')
  undoManager.redo()
  t.assert(text0.toString() === 'bcxyz')
  // test marks
  text0.format(1, 3, { bold: true })
  t.compare(text0.toDelta(), text(['b'], ['cxy', { bold: true }], ['z']))
  undoManager.undo()
  t.compare(text0.toDelta(), text(['bcxyz']))
  undoManager.redo()
  t.compare(text0.toDelta(), text(['b'], ['cxy', { bold: true }], ['z']))
}

/**
 * Test case to fix #241
 *
 * @param {t.TestCase} _tc
 */
export const testEmptyTypeScope = _tc => {
  const ydoc = new Y.Doc()
  const um = new Y.UndoManager([], { doc: ydoc })
  const yarray = ydoc.get()
  um.addToScope(yarray)
  yarray.insert(0, [1])
  um.undo()
  t.assert(yarray.length === 0)
}

/**
 * Changes of a restricted type made by remote updates are undone.
 *
 * @param {t.TestCase} _tc
 */
export const testRejectUpdateExample = _tc => {
  const tmpydoc1 = new Y.Doc()
  tmpydoc1.get('restricted').insert(0, [1])
  tmpydoc1.get('public').insert(0, [1])
  const update1 = Y.encodeStateAsUpdate(tmpydoc1)
  const tmpydoc2 = new Y.Doc()
  tmpydoc2.get('public').insert(0, [2])
  const update2 = Y.encodeStateAsUpdate(tmpydoc2)
  const ydoc = new Y.Doc()
  const restrictedType = ydoc.get('restricted')
  /**
   * @param {Uint8Array} update
   */
  const updateHandler = update => {
    const um = new Y.UndoManager(restrictedType, { trackedOrigins: new Set(['remote change']) })
    try {
      Y.applyUpdate(ydoc, update, 'remote change')
    } finally {
      while (um.undoStack.length) {
        um.undo()
      }
      um.destroy()
    }
  }
  updateHandler(update1)
  updateHandler(update2)
  t.assert(restrictedType.length === 0)
  t.assert(ydoc.get('public').length === 2)
}

/**
 * @param {t.TestCase} _tc
 */
export const testGlobalScope = _tc => {
  const ydoc = new Y.Doc()
  const um = new Y.UndoManager(ydoc)
  const yarray = ydoc.get()
  yarray.insert(0, [1])
  um.undo()
  t.assert(yarray.length === 0)
}

/**
 * @param {t.TestCase} _tc
 */
export const testDoubleUndo = _tc => {
  const text = new Y.Doc().get()
  text.insert(0, '1221')
  const manager = new Y.UndoManager(text)
  text.insert(2, '3')
  text.insert(3, '3')
  manager.undo()
  manager.undo()
  text.insert(2, '3')
  t.compareStrings(text.toString(), '12321')
}

/**
 * @param {t.TestCase} tc
 */
export const testUndoMap = tc => {
  const { testConnector, map0, map1 } = init(tc, { users: 2 })
  map0.setAttr('a', 0)
  const undoManager = new Y.UndoManager(map0)
  map0.setAttr('a', 1)
  undoManager.undo()
  t.assert(map0.getAttr('a') === 0)
  undoManager.redo()
  t.assert(map0.getAttr('a') === 1)
  // testing sub-types and if it can restore a whole type
  const subType = new Y.Node()
  map0.setAttr('a', subType)
  subType.setAttr('x', 42)
  t.compare(map0.toJSON().attrs, { a: { attrs: { x: 42 } } })
  undoManager.undo()
  t.assert(map0.getAttr('a') === 1)
  undoManager.redo()
  t.compare(map0.toJSON().attrs, { a: { attrs: { x: 42 } } })
  testConnector.syncAll()
  // if content is overwritten by another user, undo operations should be skipped
  map1.setAttr('a', 44)
  testConnector.syncAll()
  undoManager.undo()
  t.assert(map0.getAttr('a') === 44)
  undoManager.redo()
  t.assert(map0.getAttr('a') === 44)
  // test setting value multiple times
  map0.setAttr('b', 'initial')
  undoManager.stopCapturing()
  map0.setAttr('b', 'val1')
  map0.setAttr('b', 'val2')
  undoManager.stopCapturing()
  undoManager.undo()
  t.assert(map0.getAttr('b') === 'initial')
}

/**
 * Undoing a deletion of an embedded type together with an attribute change converges remotely.
 *
 * @param {t.TestCase} tc
 */
export const testUndoEmbeddedTypeAttribute = tc => {
  const { testConnector, text0, text1 } = init(tc, { users: 2 })
  const button = new Y.Node()
  button.setAttr('type', 'button')
  button.setAttr('test', true)
  button.insert(0, 'Click me')
  text0.insert(0, [button])
  testConnector.syncAll()
  const undoManager = new Y.UndoManager(text0)
  undoManager.stopCapturing()
  button.setAttr('type', 'paragraph')
  text0.delete(0, 1)
  undoManager.undo()
  const expected = { type: 'button', test: true }
  t.compare(text0.get(0).getAttrs(), expected)
  testConnector.syncAll()
  t.compare(text1.get(0).getAttrs(), expected)
}

/**
 * @param {t.TestCase} tc
 */
export const testUndoArray = tc => {
  const { testConnector, array0, array1 } = init(tc, { users: 3 })
  const undoManager = new Y.UndoManager(array0)
  array0.insert(0, [1, 2, 3])
  array1.insert(0, [4, 5, 6])
  testConnector.syncAll()
  t.compare(array0.toArray(), [1, 2, 3, 4, 5, 6])
  undoManager.undo()
  t.compare(array0.toArray(), [4, 5, 6])
  undoManager.redo()
  t.compare(array0.toArray(), [1, 2, 3, 4, 5, 6])
  testConnector.syncAll()
  array1.delete(0, 1) // user1 deletes [1]
  testConnector.syncAll()
  undoManager.undo()
  t.compare(array0.toArray(), [4, 5, 6])
  undoManager.redo()
  t.compare(array0.toArray(), [2, 3, 4, 5, 6])
  array0.delete(0, 5)
  // test nested structure
  const ymap = new Y.Node()
  array0.insert(0, [ymap])
  t.compare(array0.toJSON().children, [{}])
  undoManager.stopCapturing()
  ymap.setAttr('a', 1)
  t.compare(array0.toJSON().children, [{ attrs: { a: 1 } }])
  undoManager.undo()
  t.compare(array0.toJSON().children, [{}])
  undoManager.undo()
  t.compare(array0.toJSON().children, [2, 3, 4, 5, 6])
  undoManager.redo()
  t.compare(array0.toJSON().children, [{}])
  undoManager.redo()
  t.compare(array0.toJSON().children, [{ attrs: { a: 1 } }])
  testConnector.syncAll()
  array1.get(0).setAttr('b', 2)
  testConnector.syncAll()
  t.compare(array0.toJSON().children, [{ attrs: { a: 1, b: 2 } }])
  undoManager.undo()
  t.compare(array0.toJSON().children, [{ attrs: { b: 2 } }])
  undoManager.undo()
  t.compare(array0.toJSON().children, [2, 3, 4, 5, 6])
  undoManager.redo()
  t.compare(array0.toJSON().children, [{ attrs: { b: 2 } }])
  undoManager.redo()
  t.compare(array0.toJSON().children, [{ attrs: { a: 1, b: 2 } }])
}

/**
 * @param {t.TestCase} tc
 */
export const testUndoXml = tc => {
  const { xml0 } = init(tc, { users: 3 })
  const undoManager = new Y.UndoManager(xml0)
  const child = new Y.Node('p')
  xml0.insert(0, [child])
  const textchild = Y.Node.from({ children: [{ type: 'insert', insert: 'content' }] })
  child.insert(0, [textchild])
  // format textchild and revert that change
  undoManager.stopCapturing()
  textchild.format(3, 4, { bold: true })
  /**
   * @param {any} content
   */
  const wrap = content => ({ children: [{ type: 'insert', insert: [{ type: 'delta', name: 'p', children: [{ type: 'insert', insert: [{ type: 'delta', ...content }] }] }] }] })
  const v1 = wrap(text(['con'], ['tent', { bold: true }]))
  const v2 = wrap(text(['content']))
  t.compare(xml0.toDeltaDeep(), v1)
  undoManager.undo()
  t.compare(xml0.toDeltaDeep(), v2)
  undoManager.redo()
  t.compare(xml0.toDeltaDeep(), v1)
  xml0.delete(0, 1)
  t.compare(xml0.toDeltaDeep(), {})
  undoManager.undo()
  t.compare(xml0.toDeltaDeep(), v1)
}

/**
 * @param {t.TestCase} tc
 */
export const testUndoEvents = tc => {
  const { text0 } = init(tc, { users: 3 })
  const undoManager = new Y.UndoManager(text0)
  let counter = 0
  let receivedMetadata = -1
  /** @type {Array<string>} */
  const types = []
  undoManager.on('stack-item-added', (/** @type {any} */ event) => {
    types.push('added:' + event.type)
    t.assert(event.changedParentTypes.has(text0))
    event.stackItem.meta.set('test', counter++)
  })
  undoManager.on('stack-item-popped', (/** @type {any} */ event) => {
    types.push('popped:' + event.type)
    t.assert(event.changedParentTypes.has(text0))
    receivedMetadata = event.stackItem.meta.get('test')
  })
  text0.insert(0, 'abc')
  undoManager.undo()
  t.assert(receivedMetadata === 0)
  undoManager.redo()
  t.assert(receivedMetadata === 1)
  t.compare(types, ['added:undo', 'added:redo', 'popped:undo', 'added:undo', 'popped:redo'])
}

/**
 * @param {t.TestCase} _tc
 */
export const testStackEvents = _tc => {
  const text = new Y.Doc().get()
  const undoManager = new Y.UndoManager(text)
  /** @type {Array<any>} */
  const events = []
  for (const name of ['stack-item-added', 'stack-item-updated', 'stack-cleared']) {
    undoManager.on(name, (/** @type {any} */ e) => events.push([name, e.type ?? e]))
  }
  text.insert(0, 'a')
  text.insert(1, 'b')
  undoManager.undo()
  text.insert(0, 'c') // clears the redo stack
  undoManager.clear()
  t.compare(events, [
    ['stack-item-added', 'undo'],
    ['stack-item-updated', 'undo'],
    ['stack-item-added', 'redo'],
    ['stack-cleared', { undoStackCleared: false, redoStackCleared: true }],
    ['stack-item-added', 'undo'],
    ['stack-cleared', { undoStackCleared: true, redoStackCleared: true }]
  ])
  t.assert(!undoManager.canUndo() && !undoManager.canRedo())
}

/**
 * @param {t.TestCase} tc
 */
export const testTrackClass = tc => {
  const { users, text0 } = init(tc, { users: 3 })
  // only track origins that are numbers
  const undoManager = new Y.UndoManager(text0, { trackedOrigins: new Set([Number]) })
  users[0].transact(() => {
    text0.insert(0, 'abc')
  }, 42)
  t.assert(text0.toString() === 'abc')
  undoManager.undo()
  t.assert(text0.toString() === '')
}

/**
 * @param {t.TestCase} tc
 */
export const testTypeScope = tc => {
  const { array0 } = init(tc, { users: 3 })
  const text0 = new Y.Node()
  const text1 = new Y.Node()
  array0.insert(0, [text0, text1])
  const undoManager = new Y.UndoManager(text0)
  const undoManagerBoth = new Y.UndoManager([text0, text1])
  text1.insert(0, 'abc')
  t.assert(undoManager.undoStack.length === 0)
  t.assert(undoManagerBoth.undoStack.length === 1)
  t.assert(text1.toString() === 'abc')
  undoManager.undo()
  t.assert(text1.toString() === 'abc')
  undoManagerBoth.undo()
  t.assert(text1.toString() === '')
}

/**
 * @param {t.TestCase} tc
 */
export const testUndoInEmbed = tc => {
  const { text0 } = init(tc, { users: 3 })
  const undoManager = new Y.UndoManager(text0)
  const nestedText = Y.Node.from({ children: [{ type: 'insert', insert: 'initial text' }] })
  undoManager.stopCapturing()
  text0.insert(0, [nestedText], { bold: true })
  t.assert(nestedText.toString() === 'initial text')
  undoManager.stopCapturing()
  nestedText.delete(0, nestedText.length)
  nestedText.insert(0, 'other text')
  t.assert(nestedText.toString() === 'other text')
  undoManager.undo()
  t.assert(nestedText.toString() === 'initial text')
  undoManager.undo()
  t.assert(text0.length === 0)
}

/**
 * https://discuss.yjs.dev/t/undomanager-with-external-updates/454/6
 *
 * @param {t.TestCase} _tc
 */
export const testUndoUntilChangePerformed = _tc => {
  const doc = new Y.Doc()
  const doc2 = new Y.Doc()
  doc.on('update', (/** @type {Uint8Array} */ update) => Y.applyUpdate(doc2, update))
  doc2.on('update', (/** @type {Uint8Array} */ update) => Y.applyUpdate(doc, update))
  const yArray = doc.get('array')
  const yArray2 = doc2.get('array')
  const yMap = new Y.Node()
  yMap.setAttr('hello', 'world')
  yArray.push([yMap])
  const yMap2 = new Y.Node()
  yMap2.setAttr('key', 'value')
  yArray.push([yMap2])
  const undoManager = new Y.UndoManager([yArray], { trackedOrigins: new Set([doc.clientID]) })
  const undoManager2 = new Y.UndoManager([doc2.get('array')], { trackedOrigins: new Set([doc2.clientID]) })
  Y.transact(doc, () => yMap2.setAttr('key', 'value modified'), doc.clientID)
  undoManager.stopCapturing()
  Y.transact(doc, () => yMap.setAttr('hello', 'world modified'), doc.clientID)
  Y.transact(doc2, () => yArray2.delete(0), doc2.clientID)
  undoManager2.undo()
  undoManager.undo()
  t.compareStrings(yMap2.getAttr('key'), 'value')
}

/**
 * https://github.com/yjs/yjs/issues/317
 *
 * @param {t.TestCase} _tc
 */
export const testUndoNestedUndoIssue = _tc => {
  const doc = new Y.Doc({ gc: false })
  const design = doc.get()
  const undoManager = new Y.UndoManager(design, { captureTimeout: 0 })
  const text = new Y.Node()
  const blocks1 = new Y.Node()
  const blocks1block = new Y.Node()
  doc.transact(() => {
    blocks1block.setAttr('text', 'Type Something')
    blocks1.push([blocks1block])
    text.setAttr('blocks', blocks1block)
    design.setAttr('text', text)
  })
  const blocks2 = new Y.Node()
  const blocks2block = new Y.Node()
  doc.transact(() => {
    blocks2block.setAttr('text', 'Something')
    blocks2.push([blocks2block])
    text.setAttr('blocks', blocks2block)
  })
  const blocks3 = new Y.Node()
  const blocks3block = new Y.Node()
  doc.transact(() => {
    blocks3block.setAttr('text', 'Something Else')
    blocks3.push([blocks3block])
    text.setAttr('blocks', blocks3block)
  })
  /**
   * @param {string} s
   */
  const state = s => ({ attrs: { text: { attrs: { blocks: { attrs: { text: s } } } } } })
  t.compare(design.toJSON(), state('Something Else'))
  undoManager.undo()
  t.compare(design.toJSON(), state('Something'))
  undoManager.undo()
  t.compare(design.toJSON(), state('Type Something'))
  undoManager.undo()
  t.compare(design.toJSON(), {})
  undoManager.redo()
  t.compare(design.toJSON(), state('Type Something'))
  undoManager.redo()
  t.compare(design.toJSON(), state('Something'))
  undoManager.redo()
  t.compare(design.toJSON(), state('Something Else'))
}

/**
 * https://github.com/yjs/yjs/issues/355
 *
 * @param {t.TestCase} _tc
 */
export const testConsecutiveRedoBug = _tc => {
  const yRoot = new Y.Doc().get()
  const undoMgr = new Y.UndoManager(yRoot)
  let yPoint = new Y.Node()
  yPoint.setAttr('x', 0)
  yPoint.setAttr('y', 0)
  yRoot.setAttr('a', yPoint)
  undoMgr.stopCapturing()
  for (const v of [100, 200, 300]) {
    yPoint.setAttr('x', v)
    yPoint.setAttr('y', v)
    undoMgr.stopCapturing()
  }
  t.compare(yPoint.toJSON().attrs, { x: 300, y: 300 })
  for (const v of [200, 100, 0]) {
    undoMgr.undo()
    t.compare(yPoint.toJSON().attrs, { x: v, y: v })
  }
  undoMgr.undo()
  t.compare(yRoot.getAttr('a'), undefined)
  undoMgr.redo()
  yPoint = yRoot.getAttr('a')
  t.compare(yPoint.toJSON().attrs, { x: 0, y: 0 })
  for (const v of [100, 200, 300]) {
    undoMgr.redo()
    t.compare(yPoint.toJSON().attrs, { x: v, y: v })
  }
}

/**
 * https://github.com/yjs/yjs/issues/304
 *
 * @param {t.TestCase} _tc
 */
export const testUndoXmlBug = _tc => {
  const origin = 'origin'
  const doc = new Y.Doc()
  const fragment = doc.get('t')
  const undoManager = new Y.UndoManager(fragment, { captureTimeout: 0, trackedOrigins: new Set([origin]) })
  doc.transact(() => {
    const e = new Y.Node('test-node')
    e.setAttr('a', '100')
    e.setAttr('b', '0')
    fragment.insert(fragment.length, [e])
  }, origin)
  doc.transact(() => {
    fragment.get(0).setAttr('a', '200')
  }, origin)
  doc.transact(() => {
    const e = fragment.get(0)
    e.setAttr('a', '180')
    e.setAttr('b', '50')
  }, origin)
  undoManager.undo()
  undoManager.undo()
  undoManager.undo()
  undoManager.redo()
  undoManager.redo()
  undoManager.redo()
  t.compare(fragment.toString(), '<test-node a="180" b="50" />')
}

/**
 * https://github.com/yjs/yjs/issues/343
 *
 * @param {t.TestCase} _tc
 */
export const testUndoBlockBug = _tc => {
  const doc = new Y.Doc({ gc: false })
  const design = doc.get()
  const undoManager = new Y.UndoManager(design, { captureTimeout: 0 })
  const text = new Y.Node()
  for (const i of ['1', '2', '3', '4']) {
    const blocks = new Y.Node()
    const block = new Y.Node()
    doc.transact(() => {
      block.setAttr('text', i)
      blocks.push([block])
      text.setAttr('blocks', block)
      if (i === '1') design.setAttr('text', text)
    })
  }
  for (let i = 0; i < 4; i++) undoManager.undo()
  for (let i = 0; i < 4; i++) undoManager.redo()
  t.compare(design.toJSON().attrs, { text: { attrs: { blocks: { attrs: { text: '4' } } } } })
}

/**
 * Undo text formatting delete should not corrupt peer state (yjs#392).
 *
 * @param {t.TestCase} _tc
 */
export const testUndoDeleteTextFormat = _tc => {
  const doc = new Y.Doc()
  const text0 = doc.get()
  text0.insert(0, 'Attack ships on fire off the shoulder of Orion.')
  const doc2 = new Y.Doc()
  const text2 = doc2.get()
  Y.applyUpdate(doc2, Y.encodeStateAsUpdate(doc))
  const undoManager = new Y.UndoManager(text0)
  text0.format(13, 7, { bold: true })
  undoManager.stopCapturing()
  Y.applyUpdate(doc2, Y.encodeStateAsUpdate(doc))
  text0.format(16, 4, { bold: null })
  undoManager.stopCapturing()
  Y.applyUpdate(doc2, Y.encodeStateAsUpdate(doc))
  undoManager.undo()
  Y.applyUpdate(doc2, Y.encodeStateAsUpdate(doc))
  const expect = text(['Attack ships '], ['on fire', { bold: true }], [' off the shoulder of Orion.'])
  t.compare(text0.toDelta(), expect)
  t.compare(text2.toDelta(), expect)
}

/**
 * https://github.com/yjs/yjs/issues/447
 *
 * @param {t.TestCase} _tc
 */
export const testSpecialDeletionCase = _tc => {
  const origin = 'undoable'
  const doc = new Y.Doc()
  const fragment = doc.get()
  const undoManager = new Y.UndoManager(fragment, { trackedOrigins: new Set([origin]) })
  doc.transact(() => {
    const e = new Y.Node('test')
    e.setAttr('a', '1')
    e.setAttr('b', '2')
    fragment.insert(0, [e])
  })
  t.compareStrings(fragment.toString(), '<test a="1" b="2" />')
  doc.transact(() => {
    // change attribute "b" and delete test-node
    fragment.get(0).setAttr('b', '3')
    fragment.delete(0)
  }, origin)
  t.compareStrings(fragment.toString(), '')
  undoManager.undo()
  t.compareStrings(fragment.toString(), '<test a="1" b="2" />')
}

/**
 * Deleted entries in a map should be restored on undo (yjs#500).
 *
 * @param {t.TestCase} tc
 */
export const testUndoDeleteInMap = tc => {
  const { map0 } = init(tc, { users: 3 })
  const undoManager = new Y.UndoManager(map0, { captureTimeout: 0 })
  map0.setAttr('a', 'a')
  map0.deleteAttr('a')
  map0.setAttr('a', 'b')
  map0.deleteAttr('a')
  map0.setAttr('a', 'c')
  map0.deleteAttr('a')
  map0.setAttr('a', 'd')
  t.compare(map0.toJSON().attrs, { a: 'd' })
  for (const expected of [{}, { attrs: { a: 'c' } }, {}, { attrs: { a: 'b' } }, {}, { attrs: { a: 'a' } }]) {
    undoManager.undo()
    t.compare(map0.toJSON(), expected)
  }
}

/**
 * It should expose the StackItem being processed if undoing.
 *
 * @param {t.TestCase} _tc
 */
export const testUndoDoingStackItem = _tc => {
  const text = new Y.Doc().get('text')
  const undoManager = new Y.UndoManager([text])
  undoManager.on('stack-item-added', (/** @type {any} */ event) => {
    event.stackItem.meta.set('str', '42')
  })
  /** @type {any} */
  let metaUndo = null
  /** @type {any} */
  let metaRedo = null
  text.observe(event => {
    const origin = event.transaction.origin
    if (origin === undoManager && origin.undoing) {
      metaUndo = origin.currStackItem?.meta.get('str')
    } else if (origin === undoManager && origin.redoing) {
      metaRedo = origin.currStackItem?.meta.get('str')
    }
  })
  text.insert(0, 'abc')
  undoManager.undo()
  undoManager.redo()
  t.compare(metaUndo, '42')
  t.compare(metaRedo, '42')
  t.compare(undoManager.currStackItem, null)
}

/**
 * A stack item is reverted in the document it was tracked in.
 *
 * @param {t.TestCase} _tc
 */
export const testMultiDocScope = _tc => {
  const text1 = new Y.Doc().get('text')
  const text2 = new Y.Doc().get('text')
  const undoManager = new Y.UndoManager([text1, text2], { captureTimeout: 0 })
  text1.insert(0, 'a')
  text2.insert(0, 'b')
  text1.insert(1, 'c')
  undoManager.undo()
  t.compare([text1.toString(), text2.toString()], ['a', 'b'])
  undoManager.undo()
  t.compare([text1.toString(), text2.toString()], ['a', ''])
  undoManager.redo()
  undoManager.redo()
  t.compare([text1.toString(), text2.toString()], ['ac', 'b'])
}

/**
 * Clearing drops stack items of all documents.
 *
 * @param {t.TestCase} _tc
 */
export const testMultiDocClear = _tc => {
  const text1 = new Y.Doc().get('text')
  const text2 = new Y.Doc().get('text')
  const undoManager = new Y.UndoManager(text1)
  undoManager.addToScope(text2)
  text1.insert(0, 'a')
  text2.insert(0, 'b')
  undoManager.clear()
  t.assert(!undoManager.canUndo())
}

/**
 * Stack items of a destroyed document are dropped, other documents stay tracked.
 *
 * @param {t.TestCase} _tc
 */
export const testMultiDocDestroy = _tc => {
  const text1 = new Y.Doc().get('text')
  const doc2 = new Y.Doc()
  const undoManager = new Y.UndoManager([text1, doc2])
  text1.insert(0, 'a')
  doc2.get('text').insert(0, 'b')
  doc2.destroy()
  t.compare(undoManager.scope, [text1])
  t.compare(undoManager.undoStack.length, 1)
  undoManager.undo()
  t.compare(text1.toString(), '')
}
