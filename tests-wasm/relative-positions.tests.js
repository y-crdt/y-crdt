import * as Y from 'ywasm'
import * as t from 'lib0/testing'

/**
 * Checks that all positions are encoded and restored correctly. Encoding keeps only the sign of
 * `assoc` (yrs), so only `-1` and `0` are checked.
 *
 * @param {Y.Node} ytext
 */
const checkRelativePositions = ytext => {
  for (let i = 0; i < ytext.length; i++) {
    for (let assoc = -1; assoc < 1; assoc++) {
      const rpos = Y.createRelativePositionFromTypeIndex(ytext, i, assoc)
      const decodedRpos = Y.decodeRelativePosition(Y.encodeRelativePosition(rpos))
      t.assert(Y.compareRelativePositions(rpos, decodedRpos))
      const absPos = /** @type {Y.AbsolutePosition} */ (Y.createAbsolutePositionFromRelativePosition(decodedRpos, /** @type {Y.Doc} */ (ytext.doc)))
      t.assert(absPos.index === i && absPos.assoc === assoc && absPos.type === ytext)
    }
  }
}

/**
 * @param {t.TestCase} _tc
 */
export const testRelativePositionCase1 = _tc => {
  const ytext = new Y.Doc().get()
  ytext.insert(0, '1')
  ytext.insert(0, 'abc')
  ytext.insert(0, 'z')
  ytext.insert(0, 'y')
  ytext.insert(0, 'x')
  checkRelativePositions(ytext)
}

/**
 * @param {t.TestCase} _tc
 */
export const testRelativePositionCase2 = _tc => {
  const ytext = new Y.Doc().get()
  ytext.insert(0, 'abc')
  checkRelativePositions(ytext)
}

/**
 * @param {t.TestCase} _tc
 */
export const testRelativePositionCase3 = _tc => {
  const ytext = new Y.Doc().get()
  ytext.insert(0, 'abc')
  ytext.insert(0, '1')
  ytext.insert(0, 'xyz')
  checkRelativePositions(ytext)
}

/**
 * @param {t.TestCase} _tc
 */
export const testRelativePositionCase4 = _tc => {
  const ytext = new Y.Doc().get()
  ytext.insert(0, '1')
  checkRelativePositions(ytext)
}

/**
 * @param {t.TestCase} _tc
 */
export const testRelativePositionCase5 = _tc => {
  const ytext = new Y.Doc().get()
  ytext.insert(0, '2')
  ytext.insert(0, '1')
  checkRelativePositions(ytext)
}

/**
 * @param {t.TestCase} _tc
 */
export const testRelativePositionCase6 = _tc => {
  checkRelativePositions(new Y.Doc().get())
}

/**
 * https://github.com/yjs/yjs/issues/657
 *
 * @param {t.TestCase} _tc
 */
export const testRelativePositionCase7 = _tc => {
  const docA = new Y.Doc()
  const textA = docA.get('text')
  textA.insert(0, 'abcde')
  const relativePosition = Y.createRelativePositionFromTypeIndex(textA, 2)
  t.assert(Y.createAbsolutePositionFromRelativePosition(relativePosition, docA, true)?.index === 2)
  t.assert(Y.createAbsolutePositionFromRelativePosition(relativePosition, docA, false)?.index === 2)
}

/**
 * @param {t.TestCase} _tc
 */
export const testRelativePositionAssociationDifference = _tc => {
  const ydoc = new Y.Doc()
  const ytext = ydoc.get()
  ytext.insert(0, '2')
  ytext.insert(0, '1')
  const rposRight = Y.createRelativePositionFromTypeIndex(ytext, 1, 0)
  const rposLeft = Y.createRelativePositionFromTypeIndex(ytext, 1, -1)
  ytext.insert(1, 'x')
  t.assert(Y.createAbsolutePositionFromRelativePosition(rposRight, ydoc)?.index === 2)
  t.assert(Y.createAbsolutePositionFromRelativePosition(rposLeft, ydoc)?.index === 1)
}

/**
 * @param {t.TestCase} _tc
 */
export const testRelativePositionWithUndo = _tc => {
  const ydoc = new Y.Doc()
  const ytext = ydoc.get()
  ytext.insert(0, 'hello world')
  const rpos = Y.createRelativePositionFromTypeIndex(ytext, 1)
  const um = new Y.UndoManager(ytext)
  ytext.delete(0, 6)
  t.assert(Y.createAbsolutePositionFromRelativePosition(rpos, ydoc)?.index === 0)
  um.undo()
  t.assert(Y.createAbsolutePositionFromRelativePosition(rpos, ydoc)?.index === 1)
  t.assert(Y.createAbsolutePositionFromRelativePosition(rpos, ydoc, false)?.index === 6)
  const ydocClone = new Y.Doc()
  Y.applyUpdate(ydocClone, Y.encodeStateAsUpdate(ydoc))
  t.assert(Y.createAbsolutePositionFromRelativePosition(rpos, ydocClone)?.index === 6)
  t.assert(Y.createAbsolutePositionFromRelativePosition(rpos, ydocClone, false)?.index === 6)
}

/**
 * @param {t.TestCase} _tc
 */
export const testRelativePositionJSON = _tc => {
  const doc = new Y.Doc()
  const nested = doc.get('root').setAttr('nested', new Y.Node())
  const empty = Y.createRelativePositionFromTypeIndex(nested, 0)
  t.compare(Y.relativePositionToJSON(empty), { type: Y.createID(nested._id.client, nested._id.clock), assoc: 0 })
  const root = Y.createRelativePositionFromTypeIndex(doc.get('text'), 0, -1)
  t.compare(Y.relativePositionToJSON(root), { tname: 'text', assoc: -1 })
  doc.get('text').insert(0, 'ab')
  const rpos = Y.createRelativePositionFromTypeIndex(doc.get('text'), 1)
  const json = JSON.parse(JSON.stringify(Y.relativePositionToJSON(rpos)))
  t.assert(Y.compareRelativePositions(Y.createRelativePositionFromJSON(json), rpos))
  t.compare(Y.createAbsolutePositionFromRelativePosition(Y.createRelativePositionFromJSON(json), doc)?.index, 1)
  t.assert(Y.compareIDs(Y.createID(1, 2), { client: 1, clock: 2 }))
}
