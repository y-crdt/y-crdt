import * as Y from 'ywasm'
import * as t from 'lib0/testing'
import * as prng from 'lib0/prng'
import { init, compare, applyRandomTests } from './testHelper.js'

/**
 * @param {t.TestCase} _tc
 */
export const testIterators = _tc => {
  const ymap = new Y.Doc().get()
  ymap.setAttr('a', 1)
  ymap.setAttr('b', 2)
  t.compare(Array.from(ymap.attrValues()).sort(), [1, 2])
  t.compare(Array.from(ymap.attrEntries()).sort(), [['a', 1], ['b', 2]])
  t.compare(Array.from(ymap.attrKeys()).sort(), ['a', 'b'])
}

/**
 * @param {t.TestCase} _tc
 */
export const testNestedMapEvent = _tc => {
  const ymap = new Y.Doc().get()
  const ymapNested = ymap.setAttr('nested', new Y.Node())
  let called = 0
  ymap.observeDeep(event => {
    called++
    t.compare(event.deltaDeep, { attrs: { nested: { type: 'modify', value: { attrs: { k: { type: 'insert', value: 'v' } } } } } })
  })
  ymapNested.setAttr('k', 'v')
  t.assert(called === 1)
}

/**
 * @param {t.TestCase} _tc
 */
export const testNestedMapEvent2 = _tc => {
  const yarr = new Y.Doc().get()
  const ymapNested = new Y.Node()
  yarr.insert(0, [ymapNested])
  let called = 0
  yarr.observeDeep(event => {
    called++
    t.compare(event.deltaDeep, { children: [{ type: 'modify', value: { attrs: { k: { type: 'insert', value: 'v' } } } }] })
  })
  ymapNested.setAttr('k', 'v')
  t.assert(called === 1)
}

/**
 * @param {t.TestCase} tc
 */
export const testMapHavingIterableAsConstructorParamTests = tc => {
  const { map0 } = init(tc, { users: 1 })
  const m1 = Y.Node.from({ attrs: { number: { type: 'insert', value: 1 }, string: { type: 'insert', value: 'hello' } } })
  map0.setAttr('m1', m1)
  t.assert(m1.getAttr('number') === 1)
  t.assert(m1.getAttr('string') === 'hello')
  const m2 = Y.Node.from({ attrs: { object: { type: 'insert', value: { x: 1 } }, boolean: { type: 'insert', value: true } } })
  map0.setAttr('m2', m2)
  t.assert(m2.getAttr('object')?.x === 1)
  t.assert(m2.getAttr('boolean') === true)
  const m3 = new Y.Node()
  m3.applyDelta(m1.toDelta())
  m3.applyDelta(m2.toDelta())
  map0.setAttr('m3', m3)
  t.assert(m3.getAttr('number') === 1)
  t.assert(m3.getAttr('string') === 'hello')
  t.assert(m3.getAttr('object')?.x === 1)
  t.assert(m3.getAttr('boolean') === true)
}

/**
 * @param {t.TestCase} tc
 */
export const testBasicMapTests = tc => {
  const { testConnector, users, map0, map1, map2 } = init(tc, { users: 3 })
  users[2].disconnect()
  map0.setAttr('null', null)
  map0.setAttr('number', 1)
  map0.setAttr('string', 'hello Y')
  map0.setAttr('object', { key: { key2: 'value' } })
  map0.setAttr('y-map', new Y.Node())
  map0.setAttr('boolean1', true)
  map0.setAttr('boolean0', false)
  const map = map0.getAttr('y-map')
  map.setAttr('y-array', new Y.Node())
  const array = map.getAttr('y-array')
  array.insert(0, [0])
  array.insert(0, [-1])
  /**
   * @param {Y.Node} m
   */
  const check = m => {
    t.assert(m.getAttr('null') === null)
    t.assert(m.getAttr('number') === 1)
    t.assert(m.getAttr('string') === 'hello Y')
    t.assert(m.getAttr('boolean0') === false)
    t.assert(m.getAttr('boolean1') === true)
    t.compare(m.getAttr('object'), { key: { key2: 'value' } })
    t.assert(m.getAttr('y-map').getAttr('y-array').get(0) === -1)
    t.assert(m.attrSize === 7)
  }
  check(map0)
  users[2].connect()
  testConnector.flushAllMessages()
  check(map1)
  check(map2)
  compare(users)
}

/**
 * @param {t.TestCase} tc
 */
export const testGetAndSetOfMapProperty = tc => {
  const { testConnector, users, map0 } = init(tc, { users: 2 })
  map0.setAttr('stuff', 'stuffy')
  map0.setAttr('undefined', undefined)
  map0.setAttr('null', null)
  t.compare(map0.getAttr('stuff'), 'stuffy')
  testConnector.flushAllMessages()
  for (const user of users) {
    const u = user.get('map')
    t.compare(u.getAttr('stuff'), 'stuffy')
    t.assert(u.getAttr('undefined') === undefined, 'undefined')
    t.compare(u.getAttr('null'), null, 'null')
  }
  compare(users)
}

/**
 * @param {t.TestCase} tc
 */
export const testYmapSetsYmap = tc => {
  const { users, map0 } = init(tc, { users: 2 })
  const map = map0.setAttr('Map', new Y.Node())
  t.assert(map0.getAttr('Map') === map)
  map.setAttr('one', 1)
  t.compare(map.getAttr('one'), 1)
  compare(users)
}

/**
 * @param {t.TestCase} tc
 */
export const testYmapSetsYarray = tc => {
  const { users, map0 } = init(tc, { users: 2 })
  const array = map0.setAttr('Array', new Y.Node())
  t.assert(array === map0.getAttr('Array'))
  array.insert(0, [1, 2, 3])
  t.compare(map0.toJSON().attrs, { Array: { children: [1, 2, 3] } })
  compare(users)
}

/**
 * @param {t.TestCase} tc
 */
export const testGetAndSetOfMapPropertyWithConflict = tc => {
  const { testConnector, users, map0, map1 } = init(tc, { users: 3 })
  map0.setAttr('stuff', 'c0')
  map1.setAttr('stuff', 'c1')
  testConnector.flushAllMessages()
  for (const user of users) {
    t.compare(user.get('map').getAttr('stuff'), 'c1')
  }
  compare(users)
}

/**
 * @param {t.TestCase} tc
 */
export const testSizeAndDeleteOfMapProperty = tc => {
  const { map0 } = init(tc, { users: 1 })
  map0.setAttr('stuff', 'c0')
  map0.setAttr('otherstuff', 'c1')
  t.assert(map0.attrSize === 2)
  map0.deleteAttr('stuff')
  t.assert(map0.attrSize === 1)
  map0.deleteAttr('otherstuff')
  t.assert(map0.attrSize === 0)
}

/**
 * @param {t.TestCase} tc
 */
export const testGetAndSetAndDeleteOfMapProperty = tc => {
  const { testConnector, users, map0, map1 } = init(tc, { users: 3 })
  map0.setAttr('stuff', 'c0')
  map1.setAttr('stuff', 'c1')
  map1.deleteAttr('stuff')
  testConnector.flushAllMessages()
  for (const user of users) {
    t.assert(user.get('map').getAttr('stuff') === undefined)
  }
  compare(users)
}

/**
 * @param {t.TestCase} tc
 */
export const testSetAndClearOfMapPropertiesWithConflicts = tc => {
  const { testConnector, users, map0, map1, map2, map3 } = init(tc, { users: 4 })
  map0.setAttr('stuff', 'c0')
  map1.setAttr('stuff', 'c1')
  map1.setAttr('stuff', 'c2')
  map2.setAttr('stuff', 'c3')
  testConnector.flushAllMessages()
  map0.setAttr('otherstuff', 'c0')
  map1.setAttr('otherstuff', 'c1')
  map2.setAttr('otherstuff', 'c2')
  map3.setAttr('otherstuff', 'c3')
  map3.clearAttrs()
  testConnector.flushAllMessages()
  for (const user of users) {
    const u = user.get('map')
    t.assert(u.getAttr('stuff') === undefined)
    t.assert(u.getAttr('otherstuff') === undefined)
    t.assert(u.attrSize === 0)
  }
  compare(users)
}

/**
 * @param {t.TestCase} tc
 */
export const testGetAndSetAndDeleteOfMapPropertyWithThreeConflicts = tc => {
  const { testConnector, users, map0, map1, map2, map3 } = init(tc, { users: 4 })
  map0.setAttr('stuff', 'c0')
  map1.setAttr('stuff', 'c1')
  map1.setAttr('stuff', 'c2')
  map2.setAttr('stuff', 'c3')
  testConnector.flushAllMessages()
  for (const user of users) {
    t.compare(user.get('map').getAttr('stuff'), 'c3')
  }
  map0.setAttr('stuff', 'deleteme')
  map1.setAttr('stuff', 'c1')
  map2.setAttr('stuff', 'c2')
  map3.setAttr('stuff', 'c3')
  map3.deleteAttr('stuff')
  testConnector.flushAllMessages()
  for (const user of users) {
    t.assert(user.get('map').getAttr('stuff') === undefined)
  }
  compare(users)
}

/**
 * @param {t.TestCase} tc
 */
export const testThrowsAddAndUpdateAndDeleteEvents = tc => {
  const { users, map0 } = init(tc, { users: 2 })
  /** @type {any} */
  let event = null
  map0.observe(e => { event = e })
  map0.setAttr('stuff', 4)
  t.assert(event.target === map0)
  t.compare(event.keysChanged, new Set(['stuff']))
  map0.setAttr('stuff', new Y.Node())
  t.compare(event.keysChanged, new Set(['stuff']))
  map0.setAttr('stuff', 5)
  map0.deleteAttr('stuff')
  t.compare(event.keysChanged, new Set(['stuff']))
  t.compare(event.delta, { attrs: { stuff: { type: 'delete' } } })
  compare(users)
}

/**
 * @param {t.TestCase} tc
 */
export const testThrowsDeleteEventsOnClear = tc => {
  const { users, map0 } = init(tc, { users: 2 })
  /** @type {any} */
  let event = null
  map0.observe(e => { event = e })
  map0.setAttr('stuff', 4)
  map0.setAttr('otherstuff', new Y.Node())
  map0.clearAttrs()
  t.assert(event.target === map0)
  t.compare(event.keysChanged, new Set(['stuff', 'otherstuff']))
  compare(users)
}

/**
 * @param {t.TestCase} tc
 */
export const testChangeEvent = tc => {
  const { map0, users } = init(tc, { users: 2 })
  /** @type {any} */
  let changes = null
  map0.observe(e => { changes = e.delta })
  map0.setAttr('a', 1)
  t.compare(changes.attrs.a, { type: 'insert', value: 1 })
  map0.setAttr('a', 2)
  t.compare(changes.attrs.a, { type: 'insert', value: 2 })
  users[0].transact(() => {
    map0.setAttr('a', 3)
    map0.setAttr('a', 4)
  })
  t.compare(changes.attrs.a, { type: 'insert', value: 4 })
  users[0].transact(() => {
    map0.setAttr('b', 1)
    map0.setAttr('b', 2)
  })
  t.compare(changes.attrs.b, { type: 'insert', value: 2 })
  users[0].transact(() => {
    map0.setAttr('c', 1)
    map0.deleteAttr('c')
  })
  t.assert(changes.attrs === undefined)
  users[0].transact(() => {
    map0.setAttr('d', 1)
    map0.setAttr('d', 2)
  })
  t.compare(changes.attrs.d, { type: 'insert', value: 2 })
  compare(users)
}

/**
 * @param {t.TestCase} _tc
 */
export const testYmapEventExceptionsShouldCompleteTransaction = _tc => {
  const doc = new Y.Doc()
  const map = doc.get('map')
  let updateCalled = false
  let throwingObserverCalled = false
  let throwingDeepObserverCalled = false
  doc.on('update', () => { updateCalled = true })
  map.observe(() => {
    throwingObserverCalled = true
    throw new Error('Failure')
  })
  map.observeDeep(() => {
    throwingDeepObserverCalled = true
    throw new Error('Failure')
  })
  t.fails(() => map.setAttr('y', '2'))
  t.assert(updateCalled && throwingObserverCalled && throwingDeepObserverCalled)
  updateCalled = false
  throwingObserverCalled = false
  throwingDeepObserverCalled = false
  t.fails(() => map.setAttr('z', '3'))
  t.assert(updateCalled && throwingObserverCalled && throwingDeepObserverCalled)
  t.assert(map.getAttr('z') === '3')
}

/**
 * @param {t.TestCase} tc
 */
export const testYmapEventHasCorrectValueWhenSettingAPrimitiveFromOtherUser = tc => {
  const { users, map0, map1, testConnector } = init(tc, { users: 3 })
  /** @type {any} */
  let event = null
  map0.observe(e => { event = e })
  map1.setAttr('stuff', 2)
  testConnector.flushAllMessages()
  t.compare(event.delta.attrs.stuff.value, event.target.getAttr('stuff'))
  t.assert(!event.transaction.local)
  compare(users)
}

/**
 * @type {Array<function(Y.Doc,prng.PRNG):void>}
 */
const mapTransactions = [
  function set (user, gen) {
    const key = prng.oneOf(gen, ['one', 'two'])
    user.get('map').setAttr(key, prng.utf16String(gen))
  },
  function setType (user, gen) {
    const key = prng.oneOf(gen, ['one', 'two'])
    const type = new Y.Node()
    user.get('map').setAttr(key, type)
    if (prng.bool(gen)) {
      type.insert(0, [1, 2, 3, 4])
    } else {
      type.setAttr('deepkey', 'deepvalue')
    }
  },
  function _delete (user, gen) {
    user.get('map').deleteAttr(prng.oneOf(gen, ['one', 'two']))
  }
]

/**
 * @param {t.TestCase} tc
 */
export const testRepeatGeneratingYmapTests10 = tc => {
  applyRandomTests(tc, mapTransactions, 10)
}

/**
 * @param {t.TestCase} tc
 */
export const testRepeatGeneratingYmapTests40 = tc => {
  applyRandomTests(tc, mapTransactions, 40)
}

/**
 * @param {t.TestCase} tc
 */
export const testRepeatGeneratingYmapTests300 = tc => {
  applyRandomTests(tc, mapTransactions, 300)
}

/**
 * @param {t.TestCase} tc
 */
export const testRepeatGeneratingYmapTests1000 = tc => {
  applyRandomTests(tc, mapTransactions, 1000)
}
