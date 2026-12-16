import * as Y from 'ywasm'
import * as t from 'lib0/testing'
import { init } from './testHelper.js'

/**
 * @param {t.TestCase} _tc
 */
export const testBasic = _tc => {
  const ydoc = new Y.Doc({ gc: false })
  ydoc.get().insert(0, 'world!')
  const snapshot = Y.snapshot(ydoc)
  ydoc.get().insert(0, 'hello ')
  const restored = Y.createDocFromSnapshot(ydoc, snapshot)
  t.compare(restored.get().toDelta(), { children: [{ type: 'insert', insert: 'world!' }] })
}

/**
 * @param {t.TestCase} _tc
 */
export const testBasicRestoreSnapshot = _tc => {
  const doc = new Y.Doc({ gc: false })
  doc.get('array').insert(0, ['hello'])
  const snap = Y.snapshot(doc)
  doc.get('array').insert(1, ['world'])
  const docRestored = Y.createDocFromSnapshot(doc, snap)
  t.compare(docRestored.get('array').toArray(), ['hello'])
  t.compare(doc.get('array').toJSON().children, ['hello', 'world'])
}

/**
 * @param {t.TestCase} _tc
 */
export const testEmptyRestoreSnapshot = _tc => {
  const doc = new Y.Doc({ gc: false })
  const snap = Y.snapshot(doc)
  doc.get().insert(0, ['world'])
  t.compare(Y.createDocFromSnapshot(doc, snap).get().toArray(), [])
  t.compare(doc.get().toArray(), ['world'])
  // now this snapshot reflects the latest state. It should still work.
  const snap2 = Y.snapshot(doc)
  t.compare(Y.createDocFromSnapshot(doc, snap2).get().toArray(), ['world'])
}

/**
 * @param {t.TestCase} _tc
 */
export const testRestoreSnapshotWithSubType = _tc => {
  const doc = new Y.Doc({ gc: false })
  doc.get('array').insert(0, [new Y.Node()])
  const subMap = doc.get('array').get(0)
  subMap.setAttr('key1', 'value1')
  const snap = Y.snapshot(doc)
  subMap.setAttr('key2', 'value2')
  const docRestored = Y.createDocFromSnapshot(doc, snap)
  t.compare(docRestored.get('array').toJSON().children, [{ attrs: { key1: 'value1' } }])
  t.compare(doc.get('array').toJSON().children, [{ attrs: { key1: 'value1', key2: 'value2' } }])
}

/**
 * @param {t.TestCase} _tc
 */
export const testRestoreDeletedItem1 = _tc => {
  const doc = new Y.Doc({ gc: false })
  doc.get('array').insert(0, ['item1', 'item2'])
  const snap = Y.snapshot(doc)
  doc.get('array').delete(0)
  t.compare(Y.createDocFromSnapshot(doc, snap).get('array').toArray(), ['item1', 'item2'])
  t.compare(doc.get('array').toArray(), ['item2'])
}

/**
 * @param {t.TestCase} _tc
 */
export const testRestoreLeftItem = _tc => {
  const doc = new Y.Doc({ gc: false })
  doc.get('array').insert(0, ['item1'])
  doc.get('map').setAttr('test', 1)
  doc.get('array').insert(0, ['item0'])
  const snap = Y.snapshot(doc)
  doc.get('array').delete(1)
  t.compare(Y.createDocFromSnapshot(doc, snap).get('array').toArray(), ['item0', 'item1'])
  t.compare(doc.get('array').toArray(), ['item0'])
}

/**
 * @param {t.TestCase} _tc
 */
export const testDeletedItemsBase = _tc => {
  const doc = new Y.Doc({ gc: false })
  doc.get('array').insert(0, ['item1'])
  doc.get('array').delete(0)
  const snap = Y.snapshot(doc)
  doc.get('array').insert(0, ['item0'])
  t.compare(Y.createDocFromSnapshot(doc, snap).get('array').toArray(), [])
  t.compare(doc.get('array').toArray(), ['item0'])
}

/**
 * @param {t.TestCase} _tc
 */
export const testDeletedItems2 = _tc => {
  const doc = new Y.Doc({ gc: false })
  doc.get('array').insert(0, ['item1', 'item2', 'item3'])
  doc.get('array').delete(1)
  const snap = Y.snapshot(doc)
  doc.get('array').insert(0, ['item0'])
  t.compare(Y.createDocFromSnapshot(doc, snap).get('array').toArray(), ['item1', 'item3'])
  t.compare(doc.get('array').toArray(), ['item0', 'item1', 'item3'])
}

/**
 * @param {t.TestCase} tc
 */
export const testDependentChanges = tc => {
  const { array0, array1, testConnector } = init(tc, { users: 2, docOpts: { gc: false } })
  array0.insert(0, ['user1item1'])
  testConnector.syncAll()
  array1.insert(1, ['user2item1'])
  testConnector.syncAll()
  const snap = Y.snapshot(array0.doc)
  array0.insert(2, ['user1item2'])
  testConnector.syncAll()
  array1.insert(3, ['user2item2'])
  testConnector.syncAll()
  t.compare(Y.createDocFromSnapshot(array0.doc, snap).get('array').toArray(), ['user1item1', 'user2item1'])
  t.compare(Y.createDocFromSnapshot(array1.doc, snap).get('array').toArray(), ['user1item1', 'user2item1'])
}

/**
 * @param {t.TestCase} _tc
 */
export const testSnapshotEncoding = _tc => {
  const doc = new Y.Doc({ gc: false, clientID: 7 })
  doc.get().insert(0, 'abc')
  doc.get().delete(1, 1)
  const snap = Y.snapshot(doc)
  t.assert(Y.equalSnapshots(snap, Y.decodeSnapshot(Y.encodeSnapshot(snap))))
  t.assert(Y.equalSnapshots(snap, Y.decodeSnapshotV2(Y.encodeSnapshotV2(snap))))
  t.compare(snap.sv, new Map([[7, 3]]))
  doc.get().insert(0, 'x')
  t.assert(!Y.equalSnapshots(snap, Y.snapshot(doc)))
  t.fails(() => Y.createDocFromSnapshot(new Y.Doc(), snap))
}
