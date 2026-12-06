import * as Y from 'ywasm'
import * as t from 'lib0/testing'

/**
 * @param {t.TestCase} _tc
 */
export const testDocOptions = _tc => {
    const doc = new Y.Doc({
        guid: 'abc',
        clientID: 42,
        collectionid: 'col',
        gc: false,
        autoLoad: true,
        shouldLoad: false
    })
    t.compare(doc.guid, 'abc')
    t.compare(doc.clientID, 42)
    t.compare(doc.collectionid, 'col')
    t.compare(doc.gc, false)
    t.compare(doc.autoLoad, true)
    t.compare(doc.shouldLoad, false)
    const defaults = new Y.Doc()
    t.assert(typeof defaults.guid === 'string' && defaults.guid.length > 0)
    t.assert(Number.isSafeInteger(defaults.clientID))
    t.compare([defaults.collectionid, defaults.gc, defaults.autoLoad, defaults.shouldLoad], [null, true, false, true])
}

/**
 * @param {t.TestCase} _tc
 */
export const testAfterTransactionRecursion = _tc => {
    const ydoc = new Y.Doc()
    const yxml = ydoc.get('')
    ydoc.on('afterTransaction', (/** @type {Y.Transaction} */ tr) => {
        if (tr.origin === 'test') {
            yxml.toJSON()
        }
    })
    ydoc.transact(_tr => {
        for (let i = 0; i < 15000; i++) {
            yxml.push([new Y.Node('a')])
        }
    }, 'test')
    t.compare(yxml.length, 15000)
}

/**
 * @param {t.TestCase} _tc
 */
export const testGetTypeEmptyId = _tc => {
    const doc1 = new Y.Doc()
    doc1.get('').insert(0, 'h')
    doc1.get().insert(1, 'i')
    const doc2 = new Y.Doc()
    Y.applyUpdate(doc2, Y.encodeStateAsUpdate(doc1))
    t.assert(doc2.get().toString() === 'hi')
    t.assert(doc2.get('').toString() === 'hi')
}

/**
 * @param {t.TestCase} _tc
 */
export const testToJSON = _tc => {
    const doc = new Y.Doc()
    t.compare(doc.toJSON(), {})
    doc.get('array').push(['test1'])
    const map = doc.get('map')
    map.setAttr('k1', 'v1')
    const map2 = new Y.Node()
    map.setAttr('k2', map2)
    map2.setAttr('m2k1', 'm2v1')
    t.compare(doc.toJSON(), {
        array: {children: ['test1']},
        map: {attrs: {k1: 'v1', k2: {attrs: {m2k1: 'm2v1'}}}}
    })
}

/**
 * @param {t.TestCase} _tc
 */
export const testRootIdentity = _tc => {
    const doc = new Y.Doc()
    const root = doc.get('root')
    t.assert(root === doc.get('root') && doc.share.get('root') === root)
    t.assert(root.doc === doc && root.parent === null)
    t.assert(doc.get() === doc.get(''))
}

/**
 * @param {t.TestCase} _tc
 */
export const testNestedTransact = _tc => {
    const doc = new Y.Doc()
    const text = doc.get('text')
    /** @type {Array<any>} */
    const origins = []
    text.observe((_e, tr) => {
        origins.push(tr.origin)
    })
    const result = doc.transact(tr => {
        text.insert(0, 'a')
        doc.transact(inner => {
            t.assert(inner === tr) // nested calls join the open transaction
            text.insert(1, 'b')
        }, 'inner')
        t.compare(text.toString(), 'ab')
        return 42
    }, 'outer')
    t.compare(result, 42)
    t.compare(origins, ['outer'])
}

/**
 * @param {t.TestCase} _tc
 */
export const testTransactRethrowsAndCommits = _tc => {
    const doc = new Y.Doc()
    const text = doc.get('text')
    let updates = 0
    doc.on('update', () => {
        updates++
    })
    t.fails(() => {
        doc.transact(() => {
            text.insert(0, 'abc')
            throw new Error('boom')
        })
    })
    t.compare(text.toString(), 'abc')
    t.compare(updates, 1)
    text.insert(3, 'd')
    t.compare(text.toString(), 'abcd')
}

/**
 * Observers can read and write the document. Their transactions are dispatched after the current one.
 *
 * @param {t.TestCase} _tc
 */
export const testTransactInObserver = _tc => {
    const doc = new Y.Doc()
    const a = doc.get('a')
    const b = doc.get('b')
    /** @type {Array<string>} */
    const log = []
    a.observe((_e, tr) => {
        log.push('a:' + a.toString())
        doc.transact(() => b.insert(0, 'x'), 'nested')
        log.push('a:done')
    })
    b.observe((_e, tr) => {
        log.push('b:' + tr.origin)
    })
    doc.on('afterTransaction', (/** @type {Y.Transaction} */ tr) => {
        log.push('after:' + tr.origin)
    })
    doc.on('afterAllTransactions', (/** @type {Y.Doc} */ _doc, /** @type {Array<Y.Transaction>} */ trs) => {
        log.push('all:' + trs.length)
    })
    a.insert(0, 'y')
    t.compare(log, ['a:y', 'a:done', 'after:null', 'b:nested', 'after:nested', 'all:2'])
    t.compare(b.toString(), 'x')
}

/**
 * @param {t.TestCase} _tc
 */
export const testTransactionEventsOrder = _tc => {
    const doc = new Y.Doc()
    const text = doc.get('text')
    /** @type {Array<string>} */
    const log = []
    for (const name of ['beforeAllTransactions', 'beforeTransaction', 'beforeObserverCalls', 'afterTransaction', 'afterTransactionCleanup', 'update', 'updateV2', 'afterAllTransactions']) {
        doc.on(name, () => log.push(name))
    }
    text.observe(() => log.push('observe'))
    text.observeDeep(() => log.push('observeDeep'))
    text.on('delta', () => log.push('delta'))
    text.insert(0, 'a')
    t.compare(log, ['beforeAllTransactions', 'beforeTransaction', 'beforeObserverCalls', 'observe', 'observeDeep', 'delta', 'afterTransaction', 'afterTransactionCleanup', 'update', 'updateV2', 'afterAllTransactions'])
}

/**
 * @param {t.TestCase} _tc
 */
export const testTransactionFields = _tc => {
    const doc = new Y.Doc({clientID: 1})
    const map = doc.get('map')
    const nested = map.setAttr('nested', new Y.Node())
    /** @type {any} */
    let tr = null
    doc.on('afterTransaction', (/** @type {Y.Transaction} */ t) => {
        tr = t
    })
    const origin = {}
    doc.transact(tr => {
        tr.meta.set('k', 'v')
        nested.insert(0, 'abc')
    }, origin)
    t.assert(tr.origin === origin && tr.local && tr.meta.get('k') === 'v')
    t.compare(tr.changed, new Map([[nested, new Set([null])]]))
    t.compare(Array.from(tr.changedParentTypes.keys()), [nested, map])
    t.assert(tr.changedParentTypes.get(map)[0].target === nested)
    t.compare(tr.beforeState, new Map([[1, 1]]))
    t.compare(tr.afterState, new Map([[1, 4]]))
    const remote = new Y.Doc()
    remote.on('afterTransaction', (/** @type {Y.Transaction} */ t) => {
        tr = t
    })
    Y.applyUpdate(remote, Y.encodeStateAsUpdate(doc), 'remote')
    t.assert(tr.origin === 'remote' && !tr.local)
}

/**
 * @param {t.TestCase} _tc
 */
export const testUpdateEvents = _tc => {
    const d1 = new Y.Doc({clientID: 1})
    const d2 = new Y.Doc({clientID: 2})
    /** @type {Array<any>} */
    const received = []
    d1.on('update', (/** @type {Uint8Array} */ update, /** @type {any} */ origin, /** @type {Y.Doc} */ doc, /** @type {Y.Transaction} */ tr) => {
        t.assert(doc === d1 && tr.doc === d1)
        received.push(origin)
        Y.applyUpdate(d2, update)
    })
    d1.on('updateV2', (/** @type {Uint8Array} */ update) => {
        const d3 = new Y.Doc()
        Y.applyUpdateV2(d3, update)
        t.compare(d3.get('text').toString(), 'hello')
    })
    d1.get('text').insert(0, 'hello', null)
    d1.transact(() => {
    }, 'empty') // no changes, no update
    t.compare(received, [null])
    t.compare(d2.get('text').toString(), 'hello')
}

/**
 * @param {t.TestCase} _tc
 */
export const testOnceAndOff = _tc => {
    const doc = new Y.Doc()
    let calls = 0
    doc.once('update', () => {
        calls++
    })
    const f = doc.on('afterTransaction', () => {
        calls += 10
    })
    doc.get('a').insert(0, 'a')
    doc.off('afterTransaction', f)
    doc.get('a').insert(0, 'b')
    t.compare(calls, 11)
}

/**
 * @param {t.TestCase} _tc
 */
export const testDestroy = _tc => {
    const doc = new Y.Doc()
    const root = doc.get('root')
    /** @type {Array<string>} */
    const log = []
    doc.on('destroy', () => log.push('doc'))
    root.on('destroy', () => log.push('root'))
    doc.destroy()
    t.compare(log, ['root', 'doc'])
    t.assert(doc.isDestroyed)
}

/**
 * @param {t.TestCase} _tc
 */
export const testLoadDocsEvent = async _tc => {
    const ydoc = new Y.Doc()
    t.assert(ydoc.isLoaded === false)
    let loadedEvent = false
    ydoc.on('load', () => {
        loadedEvent = true
    })
    ydoc.emit('load', [ydoc])
    await ydoc.whenLoaded
    t.assert(loadedEvent)
    t.assert(ydoc.isLoaded)
}

/**
 * @param {t.TestCase} _tc
 */
export const testSyncDocsEvent = async _tc => {
    const ydoc = new Y.Doc()
    t.assert(ydoc.isLoaded === false && ydoc.isSynced === false)
    let loadedEvent = false
    ydoc.once('load', () => {
        loadedEvent = true
    })
    let syncedEvent = false
    ydoc.once('sync', (/** @type {boolean} */ isSynced) => {
        syncedEvent = true
        t.assert(isSynced)
    })
    ydoc.emit('sync', [true, ydoc])
    await ydoc.whenLoaded
    const oldWhenSynced = ydoc.whenSynced
    await ydoc.whenSynced
    t.assert(loadedEvent && syncedEvent && ydoc.isLoaded && ydoc.isSynced)
    let loadedEvent2 = false
    ydoc.on('load', () => {
        loadedEvent2 = true
    })
    let syncedEvent2 = false
    ydoc.on('sync', (/** @type {boolean} */ isSynced) => {
        syncedEvent2 = true
        t.assert(isSynced === false)
    })
    ydoc.emit('sync', [false, ydoc])
    t.assert(!loadedEvent2 && syncedEvent2 && ydoc.isLoaded && !ydoc.isSynced)
    t.assert(ydoc.whenSynced !== oldWhenSynced)
}

/**
 * @param {Y.Doc} doc
 * @return {{ event: any }}
 */
const subdocEvents = doc => {
    const res = {event: /** @type {any} */ (null)}
    doc.on('subdocs', (/** @type {any} */ subdocs) => {
        res.event = [Array.from(subdocs.added, (/** @type {Y.Doc} */ x) => x.guid), Array.from(subdocs.removed, (/** @type {Y.Doc} */ x) => x.guid), Array.from(subdocs.loaded, (/** @type {Y.Doc} */ x) => x.guid)]
    })
    return res
}

/**
 * Port of yjs `testSubdoc`. yrs keeps one subdocument per guid, so `b` (guid `a`) replaces `a`.
 *
 * @param {t.TestCase} _tc
 */
export const testSubdoc = _tc => {
    const doc = new Y.Doc()
    doc.load() // doesn't do anything
    const res = subdocEvents(doc)
    const subdocs = doc.get('mysubdocs')
    const docA = new Y.Doc({guid: 'a'})
    docA.load()
    subdocs.setAttr('a', docA)
    t.compare(res.event, [['a'], [], ['a']])
    t.assert(subdocs.getAttr('a') === docA)
    res.event = null
    subdocs.getAttr('a').load()
    t.assert(res.event === null)
    subdocs.getAttr('a').destroy()
    t.compare(res.event, [['a'], ['a'], []])
    t.assert(subdocs.getAttr('a') !== docA)
    subdocs.getAttr('a').load()
    t.compare(res.event, [[], [], ['a']])
    subdocs.setAttr('b', new Y.Doc({guid: 'a', shouldLoad: false}))
    t.compare(res.event, [['a'], [], []])
    subdocs.getAttr('b').load()
    t.compare(res.event, [[], [], ['a']])
    const docC = new Y.Doc({guid: 'c'})
    docC.load()
    subdocs.setAttr('c', docC)
    t.compare(res.event, [['c'], [], ['c']])
    t.compare(Array.from(doc.getSubdocGuids()).sort(), ['a', 'c'])

    const doc2 = new Y.Doc()
    t.compare(Array.from(doc2.getSubdocs()), [])
    const res2 = subdocEvents(doc2)
    Y.applyUpdate(doc2, Y.encodeStateAsUpdate(doc))
    t.compare(res2.event[0].sort(), ['a', 'c'])
    doc2.get('mysubdocs').getAttr('a').load()
    t.compare(res2.event, [[], [], ['a']])
    t.compare(Array.from(doc2.getSubdocGuids()).sort(), ['a', 'c'])
    doc2.get('mysubdocs').deleteAttr('a')
    t.compare(res2.event, [[], ['a'], []])
}

/**
 * @param {t.TestCase} _tc
 */
export const testSubdocLoadEdgeCases = _tc => {
    const ydoc = new Y.Doc()
    const yarray = ydoc.get()
    const subdoc1 = new Y.Doc()
    /** @type {any} */
    let lastEvent = null
    ydoc.on('subdocs', (/** @type {any} */ event) => {
        lastEvent = event
    })
    yarray.insert(0, [subdoc1])
    t.assert(subdoc1.shouldLoad && subdoc1.autoLoad === false)
    t.assert(lastEvent.loaded.has(subdoc1) && lastEvent.added.has(subdoc1))
    // destroy and check whether lastEvent adds it again to added (it shouldn't)
    subdoc1.destroy()
    const subdoc2 = yarray.get(0)
    t.assert(subdoc1 !== subdoc2)
    t.assert(lastEvent.added.has(subdoc2) && !lastEvent.loaded.has(subdoc2))
    subdoc2.load()
    t.assert(!lastEvent.added.has(subdoc2) && lastEvent.loaded.has(subdoc2))
    // apply from remote
    const ydoc2 = new Y.Doc()
    ydoc2.on('subdocs', (/** @type {any} */ event) => {
        lastEvent = event
    })
    Y.applyUpdate(ydoc2, Y.encodeStateAsUpdate(ydoc))
    const subdoc3 = ydoc2.get().get(0)
    t.assert(subdoc3.shouldLoad === false && subdoc3.autoLoad === false)
    t.assert(lastEvent.added.has(subdoc3) && !lastEvent.loaded.has(subdoc3))
    subdoc3.load()
    t.assert(subdoc3.shouldLoad)
    t.assert(!lastEvent.added.has(subdoc3) && lastEvent.loaded.has(subdoc3))
}

/**
 * @param {t.TestCase} _tc
 */
export const testSubdocLoadEdgeCasesAutoload = _tc => {
    const ydoc = new Y.Doc()
    const yarray = ydoc.get()
    const subdoc1 = new Y.Doc({autoLoad: true})
    /** @type {any} */
    let lastEvent = null
    ydoc.on('subdocs', (/** @type {any} */ event) => {
        lastEvent = event
    })
    yarray.insert(0, [subdoc1])
    t.assert(subdoc1.shouldLoad && subdoc1.autoLoad)
    t.assert(lastEvent.loaded.has(subdoc1) && lastEvent.added.has(subdoc1))
    subdoc1.destroy()
    const subdoc2 = yarray.get(0)
    t.assert(subdoc1 !== subdoc2)
    t.assert(lastEvent.added.has(subdoc2) && !lastEvent.loaded.has(subdoc2))
    subdoc2.load()
    t.assert(!lastEvent.added.has(subdoc2) && lastEvent.loaded.has(subdoc2))
    const ydoc2 = new Y.Doc()
    ydoc2.on('subdocs', (/** @type {any} */ event) => {
        lastEvent = event
    })
    Y.applyUpdate(ydoc2, Y.encodeStateAsUpdate(ydoc))
    const subdoc3 = ydoc2.get().get(0)
    t.assert(lastEvent.added.has(subdoc3) && lastEvent.loaded.has(subdoc3))
}

/**
 * @param {t.TestCase} _tc
 */
export const testSubdocsUndo = _tc => {
    const elems = new Y.Doc().get()
    const undoManager = new Y.UndoManager(elems)
    elems.insert(0, [new Y.Doc()])
    undoManager.undo()
    undoManager.redo()
    t.assert(elems.length === 1)
}

/**
 * A subdocument keeps its content and listeners when inserted, and is a document of its own.
 *
 * @param {t.TestCase} _tc
 */
export const testSubdocContent = _tc => {
    const doc = new Y.Doc({clientID: 1})
    const sub = new Y.Doc({guid: 'sub'})
    const text = sub.get('text')
    text.insert(0, 'hello')
    /** @type {Array<string>} */
    const seen = []
    text.observe(() => seen.push(text.toString()))
    doc.get('docs').push([sub])
    t.assert(doc.get('docs').get(0) === sub)
    t.compare(text.toString(), 'hello')
    t.compare(sub.clientID, 1)
    doc.transact(() => {
        text.insert(5, ' world') // a separate transaction of the subdocument
        doc.get('other').insert(0, 'x')
    })
    t.compare(seen, ['hello world'])
    t.compare(Y.createDocFromUpdate(Y.encodeStateAsUpdate(sub)).get('text').toString(), 'hello world')
    t.compare(doc.get('other').toString(), 'x')
    // the parent can be modified while a subdocument transaction is open
    sub.transact(() => {
        doc.get('docs').push([new Y.Doc(), new Y.Doc(), new Y.Doc()])
        text.insert(0, '>')
    })
    t.compare(text.toString(), '>hello world')
    t.fails(() => doc.get('docs').push([sub]))
}

/**
 * @param {t.TestCase} _tc
 */
export const testNestedSubdocs = _tc => {
    const root = new Y.Doc()
    const middle = new Y.Doc({guid: 'middle'})
    const leaf = new Y.Doc({guid: 'leaf'})
    middle.get('docs').push([leaf])
    leaf.get('text').insert(0, 'leaf')
    root.get('docs').push([middle])
    t.assert(middle.get('docs').get(0) === leaf)
    t.compare(leaf.get('text').toString(), 'leaf')
    leaf.get('text').insert(4, '!')
    t.compare(leaf.get('text').toString(), 'leaf!')
    t.compare(Array.from(middle.getSubdocs()), [leaf])
}
