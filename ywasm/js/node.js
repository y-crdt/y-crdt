import {Observable} from './observable.js'
import {applyDeltaTo, isEmptyDelta, deltaFromWasm, valueFromWasm} from './delta.js'

const OBSERVE = 1
const DEEP = 2

/**
 * @param {any} id root name or `{client, clock}`
 * @return {string}
 */
export const idKey = id => typeof id === 'string' ? 'r' + id : id.client + ':' + id.clock

/**
 * @param {Array<any>} ops
 * @param {number} index
 * @return {{ children: Array<any> }}
 */
const at = (index, ...ops) => ({children: index > 0 ? [{type: 'retain', retain: index}, ...ops] : ops})

/**
 * A shared type: text, array, map and XML element in one. A pure JS object addressing its
 * document content by id.
 */
export class Node extends Observable {
    /**
     * @param {string|null} [name] element name
     */
    constructor(name = null) {
        super()
        /** @type {import('./doc.js').Doc|null} */
        this.doc = null
        /** @type {any} root name or `{client, clock}` */
        this._id = null
        /** @type {string|null|undefined} `undefined` = not read yet */
        this._name = name
        /** @type {Array<[any, boolean]>|null} `[delta, strict]` applied before integration, `null` once inserted */
        this._prelim = []
        /** @type {Array<[any, boolean]>} prelim deltas of a node being inserted: all but the first are applied once it's bound */
        this._pending = []
        /** @type {Array<Function>} observe listeners */
        this._eH = []
        /** @type {Array<Function>} observeDeep listeners */
        this._dEH = []
    }

    /**
     * Creates a prelim node with the content of a delta.
     *
     * @param {any} d
     * @return {Node}
     */
    static from(d) {
        const node = new Node(d.name ?? null)
        node.applyDelta(d)
        return node
    }

    /**
     * @param {import('./doc.js').Doc} doc
     * @param {any} id
     */
    _bind(doc, id) {
        this.doc = doc
        this._id = id
        this._prelim = null
        if (typeof id !== 'string') {
            doc._register(this)
        }
        // prelim nodes can have listeners already
        if (this._eH.length > 0 || this._dEH.length > 0 || this._observers.has('delta')) {
            this._watch()
        }
    }

    _watch() {
        const doc = this.doc
        if (doc === null) return
        const flags = (this._eH.length > 0 ? OBSERVE : 0) | (this._dEH.length > 0 || this._observers.has('delta') ? DEEP : 0)
        doc._h.watch(this._id, flags)
        if (flags === 0) {
            doc._watched.delete(idKey(this._id))
        } else {
            doc._watched.set(idKey(this._id), this)
        }
    }

    /** @type {string|null} */
    get name() {
        if (this._name === undefined) {
            this._name = /** @type {import('./doc.js').Doc} */ (this.doc)._h.name(this._id) ?? null
        }
        return this._name
    }

    /** @type {number} */
    get length() {
        return this.doc === null ? 0 : this.doc._h.len(this._id)
    }

    /** @type {number} */
    get attrSize() {
        return this.doc === null ? 0 : this.doc._h.attrLen(this._id)
    }

    /** @type {Node|null} */
    get parent() {
        if (this.doc === null) return null
        const id = this.doc._h.parent(this._id)
        return id === null ? null : this.doc._node(id)
    }

    /**
     * @template {Function} F
     * @param {string} name
     * @param {F} f
     * @return {F}
     */
    on(name, f) {
        super.on(name, f)
        if (name === 'delta') this._watch()
        return f
    }

    /**
     * @param {string} name
     * @param {Function} f
     */
    off(name, f) {
        super.off(name, f)
        if (name === 'delta') this._watch()
    }

    /**
     * Emits `'destroy'` and removes `'delta'`/`'destroy'` listeners. Content and `observe` /
     * `observeDeep` listeners are kept.
     */
    destroy() {
        this.emit('destroy', [this])
        super.destroy()
        this._watch()
    }

    /**
     * @template {(event: import('./transaction.js').YEvent, tr: import('./transaction.js').Transaction) => void} F
     * @param {F} f
     * @return {F}
     */
    observe(f) {
        this._eH.push(f)
        this._watch()
        return f
    }

    /**
     * Observes changes of this node and nodes nested in it. Called with one event of this node.
     *
     * @template {(event: import('./transaction.js').YEvent, tr: import('./transaction.js').Transaction) => void} F
     * @param {F} f
     * @return {F}
     */
    observeDeep(f) {
        this._dEH.push(f)
        this._watch()
        return f
    }

    /**
     * @param {Function} f
     */
    unobserve(f) {
        this._eH = removeHandler(this._eH, f)
        this._watch()
    }

    /**
     * @param {Function} f
     */
    unobserveDeep(f) {
        this._dEH = removeHandler(this._dEH, f)
        this._watch()
    }

    /**
     * Current content as a delta. Nested nodes are `Node` instances, or deltas if `deep` is set.
     *
     * @param {{ deep?: boolean }} [opts]
     * @return {any}
     */
    toDelta({deep = false} = {}) {
        const doc = this.doc
        const d = doc === null ? {} : deltaFromWasm(doc, doc._h.delta(this._id, deep), deep)
        if (typeof this._id === 'string' || doc === null) {
            // root names are document keys, not element names
            delete d.name
            if (this._name != null) d.name = this._name
        }
        return d
    }

    /**
     * @return {any}
     */
    toDeltaDeep() {
        return this.toDelta({deep: true})
    }

    /**
     * Applies a delta (a plain object or anything with `toJSON()`, like lib0 deltas). Inserted
     * `{type:'delta'}` objects are nested nodes.
     *
     * @param {any} d
     * @param {any} [origin]
     * @return {null}
     */
    applyDelta(d, origin = null) {
        if (typeof d.toJSON === 'function') {
            d = d.toJSON()
        }
        return this._apply(d, origin, false)
    }

    /**
     * @param {any} d
     * @param {any} origin
     * @param {boolean} strict inserted objects are plain values, unless they're `Node`s or `Doc`s
     * @return {null}
     */
    _apply(d, origin, strict) {
        if (isEmptyDelta(d)) return null
        const doc = this.doc
        if (doc === null) {
            if (this._prelim === null) {
                throw new Error('node is already integrated into a document')
            }
            this._prelim.push([d, strict])
            return null
        }
        doc.transact(() => applyDeltaTo(this, d, strict), origin)
        return null
    }

    /**
     * @return {Node}
     */
    clone() {
        const copy = new Node(this.name)
        copy.applyDelta(this.toDeltaDeep())
        return copy
    }

    /**
     * Inserts content (a string or an array of values) at an index.
     *
     * @param {number} index
     * @param {string|Array<any>} content
     * @param {{ [key: string]: any }} [format]
     */
    insert(index, content, format) {
        if (content.length === 0) return
        this._apply(at(index, format == null ? {type: 'insert', insert: content} : {
            type: 'insert',
            insert: content,
            format
        }), null, true)
    }

    /**
     * @param {number} index
     * @param {number} length
     * @param {{ [key: string]: any }} formats
     */
    format(index, length, formats) {
        if (length === 0) return
        this.applyDelta(at(index, {type: 'retain', retain: length, format: formats}))
    }

    /**
     * @param {string|Array<any>} content
     */
    push(content) {
        this.insert(this.length, content)
    }

    /**
     * @param {string|Array<any>} content
     */
    unshift(content) {
        this.insert(0, content)
    }

    /**
     * @param {number} index
     * @param {number} [length]
     */
    delete(index, length = 1) {
        if (length === 0) return
        this.applyDelta(at(index, {type: 'delete', delete: length}))
    }

    /**
     * Returns the child at an index (a character of text).
     *
     * @param {number} index
     * @return {any}
     */
    get(index) {
        const doc = this.doc
        return doc === null ? undefined : valueFromWasm(doc, doc._h.get(this._id, index), false)
    }

    /**
     * Children within `[start, end)`: text is split into characters.
     *
     * @param {number} [start]
     * @param {number} [end]
     * @return {Array<any>}
     */
    slice(start = 0, end = this.length) {
        /** @type {Array<any>} */
        const children = []
        for (const op of this.toDelta().children ?? []) {
            if (op.type === 'insert') {
                if (typeof op.insert === 'string') {
                    children.push(...op.insert.split(''))
                } else {
                    children.push(...op.insert)
                }
            }
        }
        return children.slice(start, end)
    }

    /**
     * Children as an array: text chunks are strings.
     *
     * @return {Array<any>}
     */
    toArray() {
        /** @type {Array<any>} */
        const children = []
        for (const op of this.toDelta().children ?? []) {
            if (op.type === 'insert') {
                if (typeof op.insert === 'string') {
                    children.push(op.insert)
                } else {
                    for (const child of op.insert) children.push(child)
                }
            }
        }
        return children
    }

    /**
     * @template M
     * @param {(child: any, index: number) => M} f
     * @return {Array<M>}
     */
    map(f) {
        return this.toArray().map(f)
    }

    /**
     * @param {(child: any, index: number) => any} f
     */
    forEach(f) {
        return this.toArray().forEach(f)
    }

    /**
     * @template V
     * @param {string} key
     * @param {V} value
     * @return {V}
     */
    setAttr(key, value) {
        this._apply({attrs: {[key]: {type: 'insert', value}}}, null, true)
        return value
    }

    /**
     * @param {string} key
     * @return {any}
     */
    getAttr(key) {
        const doc = this.doc
        return doc === null ? undefined : valueFromWasm(doc, doc._h.attr(this._id, key), false)
    }

    /**
     * @param {string} key
     * @return {boolean}
     */
    hasAttr(key) {
        return this.doc !== null && this.doc._h.hasAttr(this._id, key)
    }

    /**
     * @param {string} key
     */
    deleteAttr(key) {
        this.applyDelta({attrs: {[key]: {type: 'delete'}}})
    }

    clearAttrs() {
        /** @type {{ [key: string]: any }} */
        const attrs = {}
        this.forEachAttr((_, key) => {
            attrs[key] = {type: 'delete'}
        })
        this.applyDelta({attrs})
    }

    /**
     * All attributes as an object.
     *
     * @return {{ [key: string]: any }}
     */
    getAttrs() {
        const doc = this.doc
        if (doc === null) return {}
        const attrs = doc._h.attrs(this._id)
        for (const key in attrs) {
            attrs[key] = valueFromWasm(doc, attrs[key], false)
        }
        return attrs
    }

    /**
     * @return {IterableIterator<string>}
     */
    attrKeys() {
        return Object.keys(this.getAttrs()).values()
    }

    /**
     * @return {IterableIterator<any>}
     */
    attrValues() {
        return Object.values(this.getAttrs()).values()
    }

    /**
     * @return {IterableIterator<[string, any]>}
     */
    attrEntries() {
        return Object.entries(this.getAttrs()).values()
    }

    /**
     * @param {(value: any, key: string, node: this) => any} f
     */
    forEachAttr(f) {
        for (const [key, value] of Object.entries(this.getAttrs())) {
            f(value, key, this)
        }
    }

    /**
     * @return {{ name?: string, attrs?: { [key: string]: any }, children?: Array<any> }}
     */
    toJSON() {
        const attrs = this.getAttrs()
        for (const k in attrs) {
            const attr = attrs[k]
            attrs[k] = attr instanceof Node ? attr.toJSON() : attr
        }
        const children = this.toArray().map(child => child instanceof Node ? child.toJSON() : child)
        /** @type {any} */
        const res = {}
        if (this.name != null) {
            res.name = this.name
        }
        if (this.length > 0) {
            res.children = children
        }
        if (this.attrSize > 0) {
            res.attrs = attrs
        }
        return res
    }

    /**
     * @param {{ forceTag?: boolean }} [opts] `forceTag` encloses unnamed nodes in a `<>` tag
     * @return {string}
     */
    toString({forceTag = false} = {}) {
        /** @type {Array<[string, string]>} */
        const attrs = []
        this.forEachAttr((attr, key) => {
            attrs.push([key, attr instanceof Node ? attr.toString({forceTag: true}) : JSON.stringify(attr)])
        })
        const attrsString = (attrs.length > 0 ? ' ' : '') + attrs.sort((a, b) => a[0].toString() < b[0].toString() ? -1 : 1).map(attr => attr[0] + '=' + attr[1]).join(' ')
        const children = this.toArray().map(c => typeof c === 'string' ? c : (c instanceof Node ? c.toString({forceTag: true}) : JSON.stringify(c))).join('')
        if (this.name == null && !forceTag && attrs.length === 0) {
            return children
        }
        if (this.length === 0) {
            return `<${this.name ?? ''}${attrsString} />`
        }
        return `<${this.name ?? ''}${attrsString}>${children}</${this.name ?? ''}>`
    }
}

/**
 * @param {Array<Function>} handlers
 * @param {Function} f
 * @return {Array<Function>}
 */
const removeHandler = (handlers, f) => {
    const filtered = handlers.filter(g => g !== f)
    if (handlers.length === filtered.length) {
        console.error('[yjs] Tried to remove event handler that doesn\'t exist.')
    }
    return filtered
}
