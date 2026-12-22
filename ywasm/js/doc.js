import wasm from './wasm/ywasm.js'
import {Observable} from './observable.js'
import {Node, idKey} from './node.js'
import {transact} from './transaction.js'

/**
 * Removes nested node cache entries of garbage collected nodes.
 */
const nodeRegistry = new FinalizationRegistry(/** @param {{ doc: Doc, key: string }} held */({doc, key}) => {
    if (doc._nodes.get(key)?.deref() === undefined) {
        doc._nodes.delete(key)
    }
})

/** @type {any} handle for the next constructed `Doc` (a subdocument reference) */
let nextHandle = null

/**
 * @typedef {Object} DocOpts
 * @property {string} [guid] globally unique identifier of this document
 * @property {string|null} [collectionid] associates this document with a collection
 * @property {boolean} [gc=true] garbage collect deleted content
 * @property {boolean} [autoLoad=false] if a subdocument, load it automatically
 * @property {boolean} [shouldLoad=true] whether the document should be synced by the provider now
 * @property {boolean} [isSuggestionDoc=false] don't clean up formatting of remote changes
 * @property {number} [clientID] client id (random by default)
 */

/**
 * A document holding shared types.
 */
export class Doc extends Observable {
    /**
     * @param {DocOpts} [opts]
     */
    constructor({
                    guid,
                    collectionid = null,
                    gc = true,
                    autoLoad = false,
                    shouldLoad = true,
                    isSuggestionDoc = false,
                    clientID
                } = {}) {
        super()
        /** @type {any} */
        this._h = nextHandle ?? new wasm.DocHandle({
            guid,
            collectionid,
            gc,
            autoLoad,
            shouldLoad,
            isSuggestionDoc,
            clientID
        })
        nextHandle = null
        this.isSuggestionDoc = isSuggestionDoc
        /**
         * Root nodes by key.
         * @type {Map<string, Node>}
         */
        this.share = new Map()
        /** @type {Set<Doc>} */
        this.subdocs = new Set()
        /** @type {Map<string, Doc>} subdoc instances by guid */
        this._subdocMap = new Map()
        /** @type {Map<string, WeakRef<Node>>} nested nodes by id */
        this._nodes = new Map()
        /** @type {Map<string, Node>} nodes with listeners */
        this._watched = new Map()
        /** @type {import('./transaction.js').Transaction|null} */
        this._transaction = null
        /** @type {Array<import('./transaction.js').Transaction>} */
        this._transactionCleanups = []
        /** @type {Set<import('./undo.js').UndoManager>} */
        this._undoManagers = new Set()
        /** @type {Doc|null} parent document of a subdocument */
        this._parent = null
        /** set by `load` of a root document */
        this._loaded = false
        /** @type {any} last known options of a subdocument */
        this._opts = null
        /** @type {any} options of a subdocument no longer held by its parent */
        this._detached = null
        this.isLoaded = false
        this.isSynced = false
        this.isDestroyed = false
        this.whenLoaded = new Promise(resolve => {
            this.on('load', () => {
                this.isLoaded = true
                resolve(this)
            })
        })
        const provideSyncedPromise = () => new Promise(resolve => {
            /**
             * @param {boolean} isSynced
             */
            const eventHandler = isSynced => {
                if (isSynced === undefined || isSynced === true) {
                    this.off('sync', eventHandler)
                    resolve(undefined)
                }
            }
            this.on('sync', eventHandler)
        })
        this.on('sync', /** @param {boolean} isSynced */isSynced => {
            if (isSynced === false && this.isSynced) {
                this.whenSynced = provideSyncedPromise()
            }
            this.isSynced = isSynced === undefined || isSynced === true
            if (this.isSynced && !this.isLoaded) {
                this.emit('load', [this])
            }
        })
        this.whenSynced = provideSyncedPromise()
    }

    /** @type {number} */
    get clientID() {
        return (this._detached ?? this._h).clientID
    }

    /** @type {string} */
    get guid() {
        return (this._detached ?? this._h).guid
    }

    /** @type {string|null} */
    get collectionid() {
        return (this._detached ?? this._h).collectionid ?? null
    }

    /** @type {boolean} */
    get gc() {
        return (this._detached ?? this._h).gc
    }

    /** @type {boolean} */
    get autoLoad() {
        return (this._detached ?? this._h).autoLoad
    }

    /** @type {boolean} */
    get shouldLoad() {
        return this._loaded || (this._detached ?? this._h).shouldLoad
    }

    /**
     * Requests the parent document to load this subdocument. Safe to call multiple times.
     */
    load() {
        const parent = this._parent
        if (parent !== null && !this.shouldLoad) {
            parent.transact(() => this._h.load(parent._h), null, true)
        }
        this._loaded = true
    }

    /**
     * @return {Set<Doc>}
     */
    getSubdocs() {
        return this.subdocs
    }

    /**
     * @return {Set<string>}
     */
    getSubdocGuids() {
        return new Set(Array.from(this.subdocs, doc => doc.guid))
    }

    /**
     * Runs `f` within a transaction (see {@link transact}).
     *
     * @template T
     * @param {function(import('./transaction.js').Transaction):T} f
     * @param {any} [origin]
     * @param {boolean} [local]
     * @return {T}
     */
    transact(f, origin = null, local = true) {
        return transact(this, f, origin, local)
    }

    /**
     * Returns a root node. `doc.get(key) === doc.get(key)`.
     *
     * @param {string} [key]
     * @param {string|null} [name] element name of the root node
     * @return {Node}
     */
    get(key = '', name = null) {
        let node = this.share.get(key)
        if (node === undefined) {
            node = new Node(name)
            node._bind(this, key)
            this.share.set(key, node)
        }
        return node
    }

    /**
     * Node instance of an id.
     *
     * @param {any} id
     * @return {Node}
     */
    _node(id) {
        if (typeof id === 'string') {
            return this.get(id)
        }
        const key = idKey(id)
        let node = this._nodes.get(key)?.deref()
        if (node === undefined) {
            node = new Node()
            node._name = undefined
            node._bind(this, id)
        }
        return node
    }

    /**
     * Adds a nested node to the identity cache.
     *
     * @param {Node} node
     */
    _register(node) {
        const key = idKey(node._id)
        this._nodes.set(key, new WeakRef(node))
        nodeRegistry.register(node, {doc: this, key})
    }

    /**
     * Subdocument instance of a guid.
     *
     * @param {string} guid
     * @return {Doc}
     */
    _subdoc(guid) {
        let subdoc = this._subdocMap.get(guid)
        if (subdoc === undefined) {
            nextHandle = wasm.DocHandle.subdoc(this._h, guid)
            subdoc = new Doc()
            subdoc._parent = this
            this._subdocMap.set(guid, subdoc)
        }
        return subdoc
    }

    /**
     * Binds this document to `parent`, which has just inserted it.
     *
     * @param {Doc} parent
     */
    _attach(parent) {
        this._parent = parent
        parent._subdocMap.set(this.guid, this)
        this._cacheOpts()
    }

    /**
     * Invalidates this subdocument, which its parent no longer holds (or is about to replace).
     */
    _detach() {
        if (this._parent === null) return
        this._detached = this._opts
        this._parent = null
        this._h.detach()
    }

    /**
     * Remembers options of a subdocument, which are read once its parent no longer holds it.
     */
    _cacheOpts() {
        const {clientID, guid, collectionid, gc, autoLoad, shouldLoad} = this._h
        this._opts = {clientID, guid, collectionid, gc, autoLoad, shouldLoad}
    }

    /**
     * @deprecated call `toJSON` on the shared types instead
     * @return {{ [key: string]: any }}
     */
    toJSON() {
        /** @type {{ [key: string]: any }} */
        const doc = {}
        this.share.forEach((value, key) => {
            doc[key] = value.toJSON()
        })
        return doc
    }

    /**
     * Emits `destroy` and unregisters all event handlers. A subdocument is replaced in its parent
     * with an unloaded copy.
     */
    destroy() {
        this.isDestroyed = true
        this.share.forEach(node => node.destroy())
        Array.from(this.subdocs).forEach(subdoc => subdoc.destroy())
        const parent = this._parent
        if (parent !== null) {
            parent._subdocMap.delete(this.guid)
            parent.transact(tr => {
                this._cacheOpts()
                this._h.destroySubdoc(parent._h)
                this._detach()
                tr.subdocsRemoved.add(this)
            }, null, true)
        }
        this.emit('destroy', [this])
        super.destroy()
    }
}
