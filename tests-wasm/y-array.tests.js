import * as Y from 'ywasm'
import * as t from 'lib0/testing'
import * as prng from 'lib0/prng'
import * as math from 'lib0/math'
import { init, compare, applyRandomTests } from './testHelper.js'

/**
 * @param {t.TestCase} _tc
 */
export const testBasicUpdate = _tc => {
  const doc1 = new Y.Doc()
  const doc2 = new Y.Doc()
  doc1.get('array').insert(0, ['hi'])
  Y.applyUpdate(doc2, Y.encodeStateAsUpdate(doc1))
  t.compare(doc2.get('array').toArray(), ['hi'])
}

/**
 * @param {t.TestCase} _tc
 */
export const testSlice = _tc => {
  const arr = new Y.Doc().get('array')
  arr.insert(0, [1, 2, 3])
  t.compareArrays(arr.slice(0), [1, 2, 3])
  t.compareArrays(arr.slice(1), [2, 3])
  t.compareArrays(arr.slice(0, -1), [1, 2])
  arr.insert(0, [0])
  t.compareArrays(arr.slice(0), [0, 1, 2, 3])
  t.compareArrays(arr.slice(0, 2), [0, 1])
}

/**
 * @param {t.TestCase} _tc
 */
export const testArrayFrom = _tc => {
  const db1 = new Y.Doc().get('root')
  const nestedArray1 = Y.Node.from({ children: [{ type: 'insert', insert: [0, 1, 2] }] })
  db1.setAttr('array', nestedArray1)
  t.compare(nestedArray1.toArray(), [0, 1, 2])
}

/**
 * Debugging yjs#297 - a critical bug connected to the search-marker approach
 *
 * @param {t.TestCase} _tc
 */
export const testLengthIssue = _tc => {
  const doc1 = new Y.Doc()
  const arr = doc1.get('array')
  arr.push([0, 1, 2, 3])
  arr.delete(0)
  arr.insert(0, [0])
  t.assert(arr.length === arr.toArray().length)
  doc1.transact(() => {
    arr.delete(1)
    t.assert(arr.length === arr.toArray().length)
    arr.insert(1, [1])
    t.assert(arr.length === arr.toArray().length)
    arr.delete(2)
    t.assert(arr.length === arr.toArray().length)
    arr.insert(2, [2])
    t.assert(arr.length === arr.toArray().length)
  })
  t.assert(arr.length === arr.toArray().length)
  arr.delete(1)
  t.assert(arr.length === arr.toArray().length)
  arr.insert(1, [1])
  t.assert(arr.length === arr.toArray().length)
}

/**
 * Debugging yjs#314 (without the out-of-range insert)
 *
 * @param {t.TestCase} _tc
 */
export const testLengthIssue2 = _tc => {
  const doc = new Y.Doc()
  const next = doc.get()
  doc.transact(() => { next.insert(0, ['group2']) })
  doc.transact(() => { next.insert(1, ['rectangle3']) })
  doc.transact(() => {
    next.delete(0)
    next.insert(0, ['rectangle3'])
  })
  next.delete(1)
  doc.transact(() => { next.insert(1, ['ellipse4']) })
  doc.transact(() => { next.insert(2, ['ellipse3']) })
  doc.transact(() => { next.insert(3, ['ellipse2']) })
  doc.transact(() => {
    doc.transact(() => { next.insert(4, ['rectangle2']) })
    doc.transact(() => { next.delete(4) })
  })
  t.compare(next.toArray(), ['rectangle3', 'ellipse4', 'ellipse3', 'ellipse2'])
}

/**
 * @param {t.TestCase} tc
 */
export const testDeleteInsert = tc => {
  const { users, array0 } = init(tc, { users: 2 })
  array0.delete(0, 0)
  array0.insert(0, ['A'])
  array0.delete(1, 0)
  compare(users)
}

/**
 * @param {t.TestCase} tc
 */
export const testInsertThreeElementsTryRegetProperty = tc => {
  const { testConnector, users, array0, array1 } = init(tc, { users: 2 })
  array0.insert(0, [1, true, false])
  t.compare(array0.toDelta(), { children: [{ type: 'insert', insert: [1, true, false] }] })
  testConnector.flushAllMessages()
  t.compare(array1.toDelta(), { children: [{ type: 'insert', insert: [1, true, false] }] })
  compare(users)
}

/**
 * @param {t.TestCase} tc
 */
export const testConcurrentInsertWithThreeConflicts = tc => {
  const { users, array0, array1, array2 } = init(tc, { users: 3 })
  array0.insert(0, [0])
  array1.insert(0, [1])
  array2.insert(0, [2])
  compare(users)
}

/**
 * @param {t.TestCase} tc
 */
export const testConcurrentInsertDeleteWithThreeConflicts = tc => {
  const { testConnector, users, array0, array1, array2 } = init(tc, { users: 3 })
  array0.insert(0, ['x', 'y', 'z'])
  testConnector.flushAllMessages()
  array0.insert(1, [0])
  array1.delete(0)
  array1.delete(1, 1)
  array2.insert(1, [2])
  compare(users)
}

/**
 * @param {t.TestCase} tc
 */
export const testInsertionsInLateSync = tc => {
  const { testConnector, users, array0, array1, array2 } = init(tc, { users: 3 })
  array0.insert(0, ['x', 'y'])
  testConnector.flushAllMessages()
  users[1].disconnect()
  users[2].disconnect()
  array0.insert(1, ['user0'])
  array1.insert(1, ['user1'])
  array2.insert(1, ['user2'])
  users[1].connect()
  users[2].connect()
  testConnector.flushAllMessages()
  compare(users)
}

/**
 * @param {t.TestCase} tc
 */
export const testDisconnectReallyPreventsSendingMessages = tc => {
  const { testConnector, users, array0, array1 } = init(tc, { users: 3 })
  array0.insert(0, ['x', 'y'])
  testConnector.flushAllMessages()
  users[1].disconnect()
  users[2].disconnect()
  array0.insert(1, ['user0'])
  array1.insert(1, ['user1'])
  t.compare(array0.toJSON().children, ['x', 'user0', 'y'])
  t.compare(array1.toJSON().children, ['x', 'user1', 'y'])
  users[1].connect()
  users[2].connect()
  compare(users)
}

/**
 * @param {t.TestCase} tc
 */
export const testDeletionsInLateSync = tc => {
  const { testConnector, users, array0, array1 } = init(tc, { users: 2 })
  array0.insert(0, ['x', 'y'])
  testConnector.flushAllMessages()
  users[1].disconnect()
  array1.delete(1, 1)
  array0.delete(0, 2)
  users[1].connect()
  compare(users)
}

/**
 * @param {t.TestCase} tc
 */
export const testInsertThenMergeDeleteOnSync = tc => {
  const { testConnector, users, array0, array1 } = init(tc, { users: 2 })
  array0.insert(0, ['x', 'y', 'z'])
  testConnector.flushAllMessages()
  users[0].disconnect()
  array1.delete(0, 3)
  users[0].connect()
  compare(users)
}

/**
 * @param {t.TestCase} tc
 */
export const testInsertAndDeleteEvents = tc => {
  const { array0, users } = init(tc, { users: 2 })
  /** @type {any} */
  let event = null
  array0.observe(e => { event = e })
  array0.insert(0, [0, 1, 2])
  t.assert(event !== null)
  event = null
  array0.delete(0)
  t.assert(event !== null)
  event = null
  array0.delete(0, 2)
  t.assert(event !== null)
  compare(users)
}

/**
 * @param {t.TestCase} tc
 */
export const testNestedObserverEvents = tc => {
  const { array0, users } = init(tc, { users: 2 })
  /** @type {Array<number>} */
  const vals = []
  array0.observe(() => {
    if (array0.length === 1) {
      // inserting, will call this observer again after this one finished
      array0.insert(1, [1])
      vals.push(0)
    } else {
      vals.push(1)
    }
  })
  array0.insert(0, [0])
  t.compareArrays(vals, [0, 1])
  t.compareArrays(array0.toArray(), [0, 1])
  compare(users)
}

/**
 * @param {t.TestCase} tc
 */
export const testInsertAndDeleteEventsForTypes = tc => {
  const { array0, users } = init(tc, { users: 2 })
  /** @type {any} */
  let event = null
  array0.observe(e => { event = e })
  array0.insert(0, [new Y.Node()])
  t.assert(event !== null)
  event = null
  array0.delete(0)
  t.assert(event !== null)
  compare(users)
}

/**
 * @param {t.TestCase} tc
 */
export const testChangeEvent = tc => {
  const { array0, users } = init(tc, { users: 2 })
  /** @type {any} */
  let d = null
  array0.observe(e => { d = e.delta })
  const newArr = new Y.Node()
  array0.insert(0, [newArr, 4, 'dtrn'])
  t.assert(d.children.length === 1 && d.children[0].insert[0] === newArr)
  t.compare(d.children[0].insert.slice(1), [4, 'dtrn'])
  array0.delete(0, 2)
  t.compare(d, { children: [{ type: 'delete', delete: 2 }] })
  array0.insert(1, [0.1])
  t.compare(d, { children: [{ type: 'retain', retain: 1 }, { type: 'insert', insert: [0.1] }] })
  compare(users)
}

/**
 * @param {t.TestCase} tc
 */
export const testInsertAndDeleteEventsForTypes2 = tc => {
  const { array0, users } = init(tc, { users: 2 })
  /** @type {Array<any>} */
  const events = []
  array0.observe(e => { events.push(e) })
  array0.insert(0, ['hi', new Y.Node()])
  t.assert(events.length === 1)
  array0.delete(1)
  t.assert(events.length === 2)
  compare(users)
}

/**
 * yjs#155: observers of a node created in a transaction don't fire in that transaction.
 *
 * @param {t.TestCase} tc
 */
export const testNewChildDoesNotEmitEventInTransaction = tc => {
  const { array0, users } = init(tc, { users: 2 })
  let fired = false
  users[0].transact(() => {
    const newMap = new Y.Node()
    newMap.observe(() => { fired = true })
    array0.insert(0, [newMap])
    newMap.setAttr('tst', 42)
  })
  t.assert(!fired)
}

/**
 * @param {t.TestCase} tc
 */
export const testGarbageCollector = tc => {
  const { testConnector, users, array0 } = init(tc, { users: 3 })
  array0.insert(0, ['x', 'y', 'z'])
  testConnector.flushAllMessages()
  users[0].disconnect()
  array0.delete(0, 3)
  users[0].connect()
  testConnector.flushAllMessages()
  compare(users)
}

/**
 * @param {t.TestCase} tc
 */
export const testEventTargetIsSetCorrectlyOnLocal = tc => {
  const { array0, users } = init(tc, { users: 3 })
  /** @type {any} */
  let event
  array0.observe(e => { event = e })
  array0.insert(0, ['stuff'])
  t.assert(event.target === array0)
  compare(users)
}

/**
 * @param {t.TestCase} tc
 */
export const testEventTargetIsSetCorrectlyOnRemote = tc => {
  const { testConnector, array0, array1, users } = init(tc, { users: 3 })
  /** @type {any} */
  let event
  array0.observe(e => { event = e })
  array1.insert(0, ['stuff'])
  testConnector.flushAllMessages()
  t.assert(event.target === array0)
  compare(users)
}

/**
 * @param {t.TestCase} _tc
 */
export const testIteratingArrayContainingTypes = _tc => {
  const y = new Y.Doc()
  const arr = y.get('arr')
  for (let i = 0; i < 10; i++) {
    const map = new Y.Node()
    map.setAttr('value', i)
    arr.push([map])
  }
  let cnt = 0
  for (const item of arr.toArray()) {
    t.assert(item.getAttr('value') === cnt++)
  }
  y.destroy()
}

let _uniqueNumber = 0
const getUniqueNumber = () => _uniqueNumber++

/**
 * @type {Array<function(Y.Doc,prng.PRNG):void>}
 */
const arrayTransactions = [
  function insert (user, gen) {
    const yarray = user.get('array')
    const uniqueNumber = getUniqueNumber()
    const content = []
    const len = prng.int32(gen, 1, 4)
    for (let i = 0; i < len; i++) {
      content.push(uniqueNumber)
    }
    const pos = prng.int32(gen, 0, yarray.length)
    const oldContent = yarray.toArray()
    yarray.insert(pos, content)
    oldContent.splice(pos, 0, ...content)
    t.compareArrays(yarray.toArray(), oldContent)
  },
  function insertTypeArray (user, gen) {
    const yarray = user.get('array')
    const pos = prng.int32(gen, 0, yarray.length)
    yarray.insert(pos, [new Y.Node()])
    yarray.get(pos).insert(0, [1, 2, 3, 4])
  },
  function insertTypeMap (user, gen) {
    const yarray = user.get('array')
    const pos = prng.int32(gen, 0, yarray.length)
    yarray.insert(pos, [new Y.Node()])
    const map = yarray.get(pos)
    map.setAttr('someprop', 42)
    map.setAttr('someprop', 43)
    map.setAttr('someprop', 44)
  },
  function insertTypeNull (user, gen) {
    const yarray = user.get('array')
    yarray.insert(prng.int32(gen, 0, yarray.length), [null])
  },
  function _delete (user, gen) {
    const yarray = user.get('array')
    const length = yarray.length
    if (length > 0) {
      let somePos = prng.int32(gen, 0, length - 1)
      let delLength = prng.int32(gen, 1, math.min(2, length - somePos))
      if (prng.bool(gen)) {
        const type = yarray.get(somePos)
        if (type instanceof Y.Node && type.length > 0) {
          somePos = prng.int32(gen, 0, type.length - 1)
          delLength = prng.int32(gen, 0, math.min(2, type.length - somePos))
          type.delete(somePos, delLength)
        }
      } else {
        const oldContent = yarray.toArray()
        yarray.delete(somePos, delLength)
        oldContent.splice(somePos, delLength)
        t.compareArrays(yarray.toArray(), oldContent)
      }
    }
  }
]

/**
 * @param {t.TestCase} tc
 */
export const testRepeatGeneratingYarrayTests6 = tc => {
  applyRandomTests(tc, arrayTransactions, 6)
}

/**
 * @param {t.TestCase} tc
 */
export const testRepeatGeneratingYarrayTests40 = tc => {
  applyRandomTests(tc, arrayTransactions, 40)
}

/**
 * @param {t.TestCase} tc
 */
export const testRepeatGeneratingYarrayTests300 = tc => {
  applyRandomTests(tc, arrayTransactions, 300)
}

/**
 * @param {t.TestCase} tc
 */
export const testRepeatGeneratingYarrayTests1000 = tc => {
  applyRandomTests(tc, arrayTransactions, 1000)
}
