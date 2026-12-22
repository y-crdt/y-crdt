import * as Y from 'ywasm'
import * as t from 'lib0/testing'
import * as prng from 'lib0/prng'

/**
 * A document connected to other documents through a {@link TestConnector}. Port of the yjs test
 * helper, with sync step 1/2 and update messages passed as plain objects.
 */
export class TestYInstance extends Y.Doc {
  /**
   * @param {TestConnector} tc
   * @param {number} clientID
   * @param {any} [opts]
   */
  constructor (tc, clientID, opts = {}) {
    super({ ...opts, clientID })
    this.tc = tc
    /** @type {Map<TestYInstance, Array<any>>} */
    this.receiving = new Map()
    /** @type {Array<Uint8Array>} */
    this.updates = []
    tc.allConns.add(this)
    this.on('update', (/** @type {Uint8Array} */ update, /** @type {any} */ origin) => {
      if (origin !== tc) {
        this.broadcast({ update })
      }
      this.updates.push(update)
    })
    this.connect()
  }

  /**
   * @param {any} m
   */
  broadcast (m) {
    if (this.tc.onlineConns.has(this)) {
      this.tc.onlineConns.forEach(remote => {
        if (remote !== this) remote.receive(m, this)
      })
    }
  }

  disconnect () {
    this.receiving = new Map()
    this.tc.onlineConns.delete(this)
  }

  connect () {
    if (!this.tc.onlineConns.has(this)) {
      this.tc.onlineConns.add(this)
      this.broadcast({ sv: Y.encodeStateVector(this) })
      this.tc.onlineConns.forEach(remote => {
        if (remote !== this) this.receive({ sv: Y.encodeStateVector(remote) }, remote)
      })
    }
  }

  /**
   * @param {any} m
   * @param {TestYInstance} sender
   */
  receive (m, sender) {
    let messages = this.receiving.get(sender)
    if (messages === undefined) {
      messages = []
      this.receiving.set(sender, messages)
    }
    messages.push(m)
  }
}

export class TestConnector {
  /**
   * @param {prng.PRNG} gen
   */
  constructor (gen) {
    /** @type {Set<TestYInstance>} */
    this.allConns = new Set()
    /** @type {Set<TestYInstance>} */
    this.onlineConns = new Set()
    this.prng = gen
  }

  /**
   * @return {boolean}
   */
  flushRandomMessage () {
    const conns = Array.from(this.onlineConns).filter(conn => conn.receiving.size > 0)
    if (conns.length === 0) return false
    const receiver = prng.oneOf(this.prng, conns)
    const [sender, messages] = prng.oneOf(this.prng, Array.from(receiver.receiving))
    const m = messages.shift()
    if (messages.length === 0) {
      receiver.receiving.delete(sender)
    }
    if (m.sv !== undefined) {
      sender.receive({ update: Y.encodeStateAsUpdate(receiver, m.sv) }, receiver)
    } else {
      Y.applyUpdate(receiver, m.update, this)
    }
    return true
  }

  flushAllMessages () {
    let didSomething = false
    while (this.flushRandomMessage()) {
      didSomething = true
    }
    return didSomething
  }

  reconnectAll () {
    this.allConns.forEach(conn => conn.connect())
  }

  disconnectAll () {
    this.allConns.forEach(conn => conn.disconnect())
  }

  syncAll () {
    this.reconnectAll()
    this.flushAllMessages()
  }

  disconnectRandom () {
    if (this.onlineConns.size === 0) return false
    prng.oneOf(this.prng, Array.from(this.onlineConns)).disconnect()
    return true
  }

  reconnectRandom () {
    const reconnectable = Array.from(this.allConns).filter(conn => !this.onlineConns.has(conn))
    if (reconnectable.length === 0) return false
    prng.oneOf(this.prng, reconnectable).connect()
    return true
  }
}

/**
 * @param {t.TestCase} tc
 * @param {{ users?: number, docOpts?: any }} [opts]
 * @return {any}
 */
export const init = (tc, { users = 5, docOpts = {} } = {}) => {
  /** @type {any} */
  const result = { users: [] }
  const testConnector = new TestConnector(tc.prng)
  result.testConnector = testConnector
  for (let i = 0; i < users; i++) {
    const y = new TestYInstance(testConnector, i, docOpts)
    result.users.push(y)
    result['array' + i] = y.get('array')
    result['map' + i] = y.get('map')
    result['xml' + i] = y.get('xml')
    result['text' + i] = y.get('text')
  }
  testConnector.syncAll()
  return result
}

/**
 * Syncs all users and checks that they (and docs created from their merged updates) converged.
 *
 * @param {Array<TestYInstance>} users
 */
export const compare = users => {
  users.forEach(u => u.connect())
  while (users[0].tc.flushAllMessages()) {} // eslint-disable-line
  /** @type {Array<Y.Doc>} */
  const docs = [...users, ...users.map(u => Y.createDocFromUpdate(Y.mergeUpdates(u.updates), { isSuggestionDoc: u.isSuggestionDoc }))]
  const arrays = docs.map(u => u.get('array').toJSON().children ?? [])
  const maps = docs.map(u => u.get('map').toJSON().attrs ?? {})
  const xmls = docs.map(u => u.get('xml').toString())
  const texts = docs.map(u => u.get('text').toDeltaDeep())
  const keys = Array.from(docs[0].get('map').attrKeys())
  t.compare(keys.sort(), Object.keys(maps[0]).sort())
  for (let i = 0; i < docs.length - 1; i++) {
    t.compare(arrays[i].length, docs[i].get('array').length)
    t.compare(arrays[i], arrays[i + 1])
    t.compare(maps[i], maps[i + 1])
    t.compare(xmls[i], xmls[i + 1])
    t.compare(texts[i], texts[i + 1])
    t.compare(Y.decodeStateVector(Y.encodeStateVector(docs[i])), Y.decodeStateVector(Y.encodeStateVector(docs[i + 1])))
    t.assert(Y.equalSnapshots(Y.snapshot(docs[i]), Y.snapshot(docs[i + 1])))
  }
  users.forEach(u => u.destroy())
}

/**
 * Applies random changes to random users, randomly syncing them, then compares them.
 *
 * @param {t.TestCase} tc
 * @param {Array<function(Y.Doc, prng.PRNG): void>} mods
 * @param {number} iterations
 * @param {any} [docOpts]
 */
export const applyRandomTests = (tc, mods, iterations, docOpts = {}) => {
  const gen = tc.prng
  const result = init(tc, { users: 5, docOpts })
  const { testConnector, users } = result
  for (let i = 0; i < iterations; i++) {
    if (prng.int32(gen, 0, 100) <= 2) {
      if (prng.bool(gen)) {
        testConnector.disconnectRandom()
      } else {
        testConnector.reconnectRandom()
      }
    } else if (prng.int32(gen, 0, 100) <= 1) {
      testConnector.flushAllMessages()
    } else if (prng.int32(gen, 0, 100) <= 50) {
      testConnector.flushRandomMessage()
    }
    const user = prng.int32(gen, 0, users.length - 1)
    prng.oneOf(gen, mods)(users[user], gen)
  }
  compare(users)
  return result
}

/**
 * Replaces `Node` instances with their JSON, so that deltas can be compared.
 *
 * @param {any} d
 * @return {any}
 */
export const plain = d => JSON.parse(JSON.stringify(d, (_k, v) => v instanceof Y.Node ? { node: v.toJSON() } : v))
