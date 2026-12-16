import {Node} from './node.js'
import {Doc} from './doc.js'

const REF = Symbol.for('ywasm.ref')

/**
 * Revives a value read from wasm: nested nodes become `Node`s (or plain deltas when `deep`),
 * subdocs become `Doc`s.
 *
 * @param {import('./doc.js').Doc} doc
 * @param {any} value
 * @param {boolean} deep
 * @return {any}
 */
export const valueFromWasm = (doc, value, deep) => {
    if (value === null || typeof value !== 'object' || value.ref !== REF) {
        return value
    }
    if (value.type === 'doc') {
        return doc._subdoc(value.guid)
    }
    if (!deep) {
        return doc._node(value.id)
    }
    delete value.ref
    delete value.id
    return deltaFromWasm(doc, value, true)
}

/**
 * Revives a delta read from wasm in place (see {@link valueFromWasm}).
 *
 * @param {import('./doc.js').Doc} doc
 * @param {any} d
 * @param {boolean} deep
 * @return {any}
 */
export const deltaFromWasm = (doc, d, deep) => {
    if (d.children) {
        for (const op of d.children) {
            if (op.type === 'insert' && Array.isArray(op.insert)) {
                const insert = op.insert
                for (let i = 0; i < insert.length; i++) {
                    insert[i] = valueFromWasm(doc, insert[i], deep)
                }
            } else if (op.type === 'modify') {
                deltaFromWasm(doc, op.value, deep)
            }
        }
    }
    if (d.attrs) {
        for (const key in d.attrs) {
            const op = d.attrs[key]
            if (op.type === 'insert') {
                op.value = valueFromWasm(doc, op.value, deep)
            } else if (op.type === 'modify') {
                deltaFromWasm(doc, op.value, deep)
            }
        }
    }
    return d
}

/**
 * @param {any} d
 * @return {boolean}
 */
export const isEmptyDelta = d => (d.children == null || d.children.length === 0) && (d.attrs == null || Object.keys(d.attrs).length === 0)

/**
 * Converts `Node` and `Doc` instances of a delta into wire format, collecting them in `binds`.
 *
 * @param {any} d
 * @param {Array<Node|Doc>} binds
 * @param {boolean} strict inserted `{type:'delta'}` objects are plain values, not nested nodes
 * @return {any}
 */
const deltaToWasm = (d, binds, strict) => {
    /** @type {any} */
    const out = {}
    if (d.name != null) {
        out.name = d.name
    }
    if (d.children != null) {
        out.children = d.children.map(/** @param {any} op */op => {
            if (Array.isArray(op.insert)) {
                return {...op, insert: op.insert.map(/** @param {any} v */v => valueToWasm(v, binds, strict))}
            } else if (op.type === 'modify') {
                return {...op, value: deltaToWasm(op.value, binds, strict)}
            }
            return op
        })
    }
    if (d.attrs != null) {
        out.attrs = {}
        for (const key in d.attrs) {
            const op = d.attrs[key]
            if (op.type === 'insert') {
                out.attrs[key] = {type: 'insert', value: valueToWasm(op.value, binds, strict)}
            } else if (op.type === 'modify') {
                out.attrs[key] = {type: 'modify', value: deltaToWasm(op.value, binds, strict)}
            } else {
                out.attrs[key] = op
            }
        }
    }
    return out
}

/**
 * Nodes and subdocs are sent with the `ref` marker: any other object is a plain value.
 * A `Node` is sent with its index in `binds`, under which wasm returns the id it got.
 *
 * @param {any} value
 * @param {Array<Node|Doc>} binds
 * @param {boolean} strict
 * @return {any}
 */
const valueToWasm = (value, binds, strict) => {
    if (value instanceof Node) {
        if (value.doc !== null || value._prelim === null) {
            throw new Error('node is already integrated into a document')
        }
        const bind = binds.push(value) - 1
        // the first prelim delta is inserted with the node, the rest is applied after it's bound
        const prelim = value._prelim
        value._prelim = null
        value._pending = prelim
        const [first, firstStrict] = prelim[0] ?? [{}, true]
        const d = deltaToWasm(first, binds, firstStrict)
        return {type: 'delta', ref: REF, bind, ...d, ...(value._name != null ? {name: value._name} : {})}
    }
    if (value instanceof Doc) {
        if (value._parent !== null) {
            throw new Error('document is already a subdocument')
        }
        binds.push(value)
        // the wasm side moves the document out of this handle (see `in_from_js` in `convert.rs`)
        return {type: 'doc', ref: REF, handle: value._h.__wbg_ptr}
    }
    if (!strict && value !== null && typeof value === 'object' && value.type === 'delta') {
        // nested delta of a delta passed to `applyDelta`
        return {...deltaToWasm(value, binds, false), type: 'delta', ref: REF}
    }
    return value
}

/**
 * Applies a delta to an integrated node and binds `Node`/`Doc` instances it inserted.
 * Must be called within a transaction.
 *
 * @param {Node} node
 * @param {any} d
 * @param {boolean} strict see {@link deltaToWasm}
 */
export const applyDeltaTo = (node, d, strict) => {
    const doc = /** @type {import('./doc.js').Doc} */ (node.doc)
    /** @type {Array<Node|Doc>} */
    const binds = []
    const wire = deltaToWasm(d, binds, strict)
    const ids = doc._h.nodeApplyDelta(node._id, wire, binds.length)
    for (let i = 0; i < binds.length; i++) {
        const value = binds[i]
        if (value instanceof Doc) {
            value._attach(doc)
            continue
        }
        const pending = value._pending
        value._pending = []
        if (ids[i] === undefined) {
            // not inserted (the target node is gone): stays prelim
            value._prelim = pending
            continue
        }
        value._bind(doc, ids[i])
        for (let j = 1; j < pending.length; j++) {
            applyDeltaTo(value, pending[j][0], pending[j][1])
        }
    }
}
