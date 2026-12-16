import * as Y from 'ywasm'
import * as t from 'lib0/testing'
import { init, compare } from './testHelper.js'

/**
 * @param {t.TestCase} tc
 */
export const testSetProperty = tc => {
  const { testConnector, users, xml0, xml1 } = init(tc, { users: 2 })
  xml0.setAttr('height', '10')
  t.assert(xml0.getAttr('height') === '10')
  testConnector.flushAllMessages()
  t.assert(xml1.getAttr('height') === '10')
  compare(users)
}

/**
 * @param {t.TestCase} tc
 */
export const testHasProperty = tc => {
  const { testConnector, users, xml0, xml1 } = init(tc, { users: 2 })
  xml0.setAttr('height', '10')
  t.assert(xml0.hasAttr('height'))
  testConnector.flushAllMessages()
  t.assert(xml1.hasAttr('height'))
  xml0.deleteAttr('height')
  t.assert(!xml0.hasAttr('height'))
  testConnector.flushAllMessages()
  t.assert(!xml1.hasAttr('height'))
  compare(users)
}

/**
 * @param {t.TestCase} _tc
 */
export const testYtextAttributes = _tc => {
  const ytext = new Y.Doc().get('')
  ytext.observe(event => {
    t.assert(event.delta.attrs.test?.type === 'insert')
  })
  ytext.setAttr('test', 42)
  t.compare(ytext.getAttr('test'), 42)
  t.compare(ytext.getAttrs(), { test: 42 })
}

/**
 * @param {t.TestCase} _tc
 */
export const testSiblings = _tc => {
  const yxml = new Y.Doc().get()
  const first = new Y.Node()
  const second = new Y.Node('p')
  yxml.insert(0, [first, second])
  t.assert(first.parent === yxml)
  t.assert(yxml.parent === null)
}

/**
 * @param {t.TestCase} _tc
 */
export const testClone = _tc => {
  const ydoc = new Y.Doc()
  const yxml = ydoc.get()
  const first = new Y.Node('text')
  const second = new Y.Node('p')
  const third = new Y.Node('p')
  yxml.push([first, second, third])
  t.compareArrays(yxml.toArray(), [first, second, third])
  const cloneYxml = yxml.clone()
  ydoc.get('copyarr').insert(0, [cloneYxml])
  t.assert(cloneYxml.length === 3)
  t.compare(cloneYxml.toJSON(), yxml.toJSON())
}

/**
 * @param {t.TestCase} _tc
 */
export const testFormattingBug = _tc => {
  const yxml = new Y.Doc().get()
  const q = {
    children: [
      { type: 'insert', insert: 'A', format: { em: {}, strong: {} } },
      { type: 'insert', insert: 'B', format: { em: {} } },
      { type: 'insert', insert: 'C', format: { em: {}, strong: {} } }
    ]
  }
  yxml.applyDelta(q)
  t.compare(yxml.toDelta(), q)
}

/**
 * @param {t.TestCase} _tc
 */
export const testElement = _tc => {
  const yxmlel = new Y.Doc().get()
  const text1 = new Y.Node('text1')
  const text2 = new Y.Node('text2')
  yxmlel.insert(0, [text1, text2])
  t.compareArrays(yxmlel.toArray(), [text1, text2])
}

/**
 * @param {t.TestCase} _tc
 */
export const testToString = _tc => {
  const root = new Y.Doc().get('root', 'div')
  const p = new Y.Node('p')
  root.push([p, 'tail'])
  p.insert(0, 'hello')
  p.setAttr('class', 'x')
  root.setAttr('id', 1)
  t.compare(root.toString(), '<div id=1><p class="x">hello</p>tail</div>')
  t.compare(p.toString(), '<p class="x">hello</p>')
  t.compare(new Y.Doc().get().toString({ forceTag: true }), '< />')
  t.compare(root.toJSON(), { name: 'div', children: [{ name: 'p', children: ['hello'], attrs: { class: 'x' } }, 'tail'], attrs: { id: 1 } })
}
