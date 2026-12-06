import {isEmptyDelta, deltaFromWasm} from './delta.js'

// Report flag: report all changed nodes, their ancestors and state vectors.
const FULL = 1
// Report flag: report lib0 v1 update.
const UPDATE = 2
// Report flag: report lib0 v2 update.
const UPDATE_V2 = 4

/** Doc events which need the full report. */
const TRANSACTION_EVENTS = ['beforeObserverCalls', 'afterTransaction', 'afterTransactionCleanup', 'afterAllTransactions']

/**
 * Calls all functions, even if some of them throw. Rethrows the first error.
 *
 * @param {Array<Function>} fs
 * @param {Array<any>} args
 * @param {number} [i]
 */
export const callAll = (fs, args, i = 0) => {
    try {
        for (; i < fs.length; i++) {
            fs[i](...args)
        }
    } finally {
        if (i < fs.length) {
            callAll(fs, args, i + 1)
        }
    }
}

/**
 * A set of changes made to a document within a single `transact` call.
 */
export class Transaction {
    /**
     * @param {import('./doc.js').Doc} doc
     * @param {any} origin
     * @param {boolean} local
     */
    constructor(doc, origin, local) {
        this.doc = doc
        /** @type {any} */
        this.origin = origin
        this.local = local
        /**
         * Stores meta information on the transaction.
         * @type {Map<any,any>}
         */
        this.meta = new Map()
        /**
         * Directly modified nodes mapped onto changed attribute keys (`null` = children changed).
         * @type {Map<import('./node.js').Node,Set<string|null>>}
         */
        this.changed = new Map()
        /**
         * Modified nodes and their ancestors mapped onto events of the modified nodes within them.
         * @type {Map<import('./node.js').Node,Array<YEvent>>}
         */
        this.changedParentTypes = new Map()
        /** @type {Map<number,number>} */
        this.beforeState = new Map()
        /** @type {Map<number,number>} */
        this.afterState = new Map()
        /** @type {Set<import('./doc.js').Doc>} */
        this.subdocsAdded = new Set()
        /** @type {Set<import('./doc.js').Doc>} */
        this.subdocsRemoved = new Set()
        /** @type {Set<import('./doc.js').Doc>} */
        this.subdocsLoaded = new Set()
        /** @type {Array<YEvent>} events of watched nodes */
        this._events = []
        /** @type {Array<YEvent>} events of deep watched nodes */
        this._deep = []
        /** @type {Map<any,any>} UndoManager track results */
        this._undo = new Map()
        /** @type {Uint8Array|undefined} */
        this._update = undefined
        /** @type {Uint8Array|undefined} */
        this._updateV2 = undefined
    }
}

/**
 * An event describing changes of a node within a transaction.
 */
export class YEvent {
    /**
     * @param {import('./node.js').Node} target
     * @param {Transaction} transaction
     * @param {Array<string>} keys
     * @param {boolean} children
     * @param {any} [delta] raw shallow delta, if rendered
     * @param {any} [deltaDeep] raw deep delta, if rendered
     */
    constructor(target, transaction, keys, children, delta, deltaDeep) {
        this.target = target
        this.currentTarget = target
        this.transaction = transaction
        this.childListChanged = children
        this.keysChanged = new Set(keys)
        this._raw = delta
        this._rawDeep = deltaDeep
        this._delta = null
        this._deltaDeep = null
    }

    /**
     * Changes of the target node: nested nodes as `Node` instances (shallow) or deltas (deep).
     * `null` if the change wasn't rendered (the node had no listeners at commit).
     *
     * @param {{ deep?: boolean }} [opts]
     * @return {any}
     */
    getDelta({deep = false} = {}) {
        const doc = this.transaction.doc
        if (deep) {
            if (this._deltaDeep === null && this._rawDeep !== undefined) {
                this._deltaDeep = deltaFromWasm(doc, this._rawDeep, true)
            }
            return this._deltaDeep
        }
        if (this._delta === null && this._raw !== undefined) {
            this._delta = deltaFromWasm(doc, this._raw, false)
        }
        return this._delta
    }

    get delta() {
        return this.getDelta()
    }

    get deltaDeep() {
        return this.getDelta({deep: true})
    }
}

/**
 * Commits the wasm transaction of `tr` and stores its report on `tr`.
 *
 * @param {Transaction} tr
 */
const commit = tr => {
    const doc = tr.doc
    let flags = 0
    if (doc._undoManagers.size > 0 || TRANSACTION_EVENTS.some(name => doc._observers.has(name))) {
        flags |= FULL
    }
    if (doc._observers.has('update')) {
        flags |= UPDATE
    }
    if (doc._observers.has('updateV2')) {
        flags |= UPDATE_V2
    }
    let report
    try {
        // undo managers keep deleted content from GC, so they track before commit
        callAll(Array.from(doc._undoManagers, um => () => um._track(tr)), [])
    } finally {
        report = doc._h.commit(flags)
    }
    readReport(tr, report)
}

/**
 * @param {Transaction} tr
 * @param {any} report
 */
const readReport = (tr, report) => {
    const doc = tr.doc
    /** @type {Map<import('./node.js').Node, YEvent>} */
    const events = new Map()
    // transactions without changes are not reported
    if (report.events) {
        for (const e of report.events) {
            const node = doc._node(e.id)
            const event = new YEvent(node, tr, e.keys, e.children, e.delta, e.deltaDeep)
            events.set(node, event)
            tr._events.push(event)
        }
    }
    if (report.deep) {
        for (const e of report.deep ?? []) {
            const node = doc._node(e.id)
            tr._deep.push(events.get(node) ?? new YEvent(node, tr, [], false, {}, e.deltaDeep))
        }
    }
    if (report.changed !== undefined) {
        for (const [id, keys] of report.changed) {
            const node = doc._node(id)
            tr.changed.set(node, new Set(keys))
            if (!events.has(node)) {
                events.set(node, new YEvent(node, tr, keys.filter(/** @param {any} k */k => k !== null), keys.includes(null)))
            }
        }
        for (const [id, ids] of report.parents) {
            tr.changedParentTypes.set(doc._node(id), ids.map(/** @param {any} i */i => events.get(doc._node(i))))
        }
        tr.beforeState = new Map(report.before)
        tr.afterState = new Map(report.after)
    } else {
        for (const event of tr._events) {
            const keys = new Set(event.keysChanged)
            if (event.childListChanged) keys.add(null)
            tr.changed.set(event.target, keys)
        }
    }
    tr._update = report.update
    tr._updateV2 = report.updateV2
    if (report.subdocs !== undefined) {
        const {added, removed, loaded} = report.subdocs
        for (const guid of removed) {
            const subdoc = doc._subdocMap.get(guid)
            if (subdoc !== undefined) {
                doc._subdocMap.delete(guid)
                subdoc._detach() // yrs no longer holds it
                tr.subdocsRemoved.add(subdoc)
            }
        }
        for (const guid of added) {
            const subdoc = doc._subdoc(guid)
            subdoc._cacheOpts()
            tr.subdocsAdded.add(subdoc)
        }
        for (const guid of loaded) {
            const subdoc = doc._subdoc(guid)
            subdoc._cacheOpts()
            tr.subdocsLoaded.add(subdoc)
        }
    }
}

/**
 * Dispatches events of committed transactions, one after another.
 *
 * @param {Array<Transaction>} cleanups
 * @param {number} i
 */
const cleanupTransactions = (cleanups, i) => {
    if (i < cleanups.length) {
        const tr = cleanups[i]
        const doc = tr.doc
        try {
            doc.emit('beforeObserverCalls', [tr, doc])
            /** @type {Array<Function>} */
            const fs = []
            for (const event of tr._events) {
                const node = event.target
                if (node._eH.length > 0) {
                    fs.push(() => callAll(node._eH, [event, tr]))
                }
            }
            fs.push(() => {
                for (const event of tr._deep) {
                    const node = event.target
                    if (node._dEH.length > 0) {
                        callAll(node._dEH, [event, tr])
                    }
                    if (node._observers.has('delta')) {
                        const change = event.deltaDeep
                        if (change !== null && !isEmptyDelta(change)) {
                            node.emit('delta', [change, tr.origin])
                        }
                    }
                }
            })
            fs.push(() => doc.emit('afterTransaction', [tr, doc]))
            callAll(fs, [])
        } finally {
            try {
                doc.emit('afterTransactionCleanup', [tr, doc])
                if (tr._update !== undefined && doc._observers.has('update')) {
                    doc.emit('update', [tr._update, tr.origin, doc, tr])
                }
                if (tr._updateV2 !== undefined && doc._observers.has('updateV2')) {
                    doc.emit('updateV2', [tr._updateV2, tr.origin, doc, tr])
                }
                const {subdocsAdded, subdocsLoaded, subdocsRemoved} = tr
                if (subdocsAdded.size > 0 || subdocsRemoved.size > 0 || subdocsLoaded.size > 0) {
                    subdocsAdded.forEach(subdoc => doc.subdocs.add(subdoc))
                    subdocsRemoved.forEach(subdoc => doc.subdocs.delete(subdoc))
                    doc.emit('subdocs', [{
                        loaded: subdocsLoaded,
                        added: subdocsAdded,
                        removed: subdocsRemoved
                    }, doc, tr])
                    subdocsRemoved.forEach(subdoc => subdoc.destroy())
                }
            } finally {
                if (cleanups.length <= i + 1) {
                    doc._transactionCleanups = []
                    doc.emit('afterAllTransactions', [doc, cleanups])
                } else {
                    cleanupTransactions(cleanups, i + 1)
                }
            }
        }
    }
}

/**
 * Runs `f` within a transaction. Nested calls join the open transaction. Events are dispatched
 * once the outermost call ends; transactions created by event listeners are dispatched after.
 *
 * @template T
 * @param {import('./doc.js').Doc} doc
 * @param {function(Transaction):T} f
 * @param {any} [origin]
 * @param {boolean} [local]
 * @return {T}
 */
export const transact = (doc, f, origin = null, local = true) => {
    const cleanups = doc._transactionCleanups
    let initialCall = false
    /** @type {any} */
    let result = null
    if (doc._transaction === null) {
        initialCall = true
        doc._h.openTransaction()
        doc._transaction = new Transaction(doc, origin, local)
        cleanups.push(doc._transaction)
        if (cleanups.length === 1) {
            doc.emit('beforeAllTransactions', [doc])
        }
        doc.emit('beforeTransaction', [doc._transaction, doc])
    }
    try {
        result = f(doc._transaction)
    } finally {
        if (initialCall) {
            const tr = /** @type {Transaction} */ (doc._transaction)
            const finishCleanup = tr === cleanups[0]
            try {
                commit(tr)
            } finally {
                doc._transaction = null
                if (finishCleanup) {
                    cleanupTransactions(cleanups, 0)
                }
            }
        }
    }
    return result
}
