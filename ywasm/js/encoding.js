import wasm from './wasm/ywasm.js'
import {Doc} from './doc.js'
import {transact} from './transaction.js'

/**
 * @param {Doc} doc
 * @param {Uint8Array} update
 * @param {boolean} v2
 * @param {any} origin
 */
const apply = (doc, update, v2, origin) => transact(doc, () => {
    doc._h.applyUpdate(update, v2)
    // like yjs, `doc.share` holds roots of remote changes
    for (const name of doc._h.rootNames()) {
        doc.get(name)
    }
}, origin, false)

/**
 * @param {Doc} doc
 * @param {Uint8Array} update
 * @param {any} [origin]
 */
export const applyUpdate = (doc, update, origin) => apply(doc, update, false, origin)

/**
 * @param {Doc} doc
 * @param {Uint8Array} update
 * @param {any} [origin]
 */
export const applyUpdateV2 = (doc, update, origin) => apply(doc, update, true, origin)

/**
 * Encodes document state missing from a state vector (all of it by default).
 *
 * @param {Doc} doc
 * @param {Uint8Array} [encodedTargetStateVector]
 * @return {Uint8Array}
 */
export const encodeStateAsUpdate = (doc, encodedTargetStateVector) => doc._h.encodeStateAsUpdate(encodedTargetStateVector, false)

/**
 * @param {Doc} doc
 * @param {Uint8Array} [encodedTargetStateVector]
 * @return {Uint8Array}
 */
export const encodeStateAsUpdateV2 = (doc, encodedTargetStateVector) => doc._h.encodeStateAsUpdate(encodedTargetStateVector, true)

/**
 * @param {Doc|Map<number,number>} doc
 * @return {Uint8Array}
 */
export const encodeStateVector = doc => doc instanceof Map ? wasm.encodeStateVectorFromPairs(Array.from(doc)) : doc._h.encodeStateVector()

/**
 * @param {Uint8Array} encodedState
 * @return {Map<number,number>}
 */
export const decodeStateVector = encodedState => new Map(wasm.decodeStateVector(encodedState))

/**
 * @param {Array<Uint8Array>} updates
 * @return {Uint8Array}
 */
export const mergeUpdates = updates => wasm.mergeUpdates(updates, false)

/**
 * @param {Array<Uint8Array>} updates
 * @return {Uint8Array}
 */
export const mergeUpdatesV2 = updates => wasm.mergeUpdates(updates, true)

/**
 * @param {Uint8Array} update
 * @param {Uint8Array} sv
 * @return {Uint8Array}
 */
export const diffUpdate = (update, sv) => wasm.diffUpdate(update, sv, false)

/**
 * @param {Uint8Array} update
 * @param {Uint8Array} sv
 * @return {Uint8Array}
 */
export const diffUpdateV2 = (update, sv) => wasm.diffUpdate(update, sv, true)

/**
 * @param {Uint8Array} update
 * @return {Uint8Array}
 */
export const encodeStateVectorFromUpdate = update => wasm.encodeStateVectorFromUpdate(update, false)

/**
 * @param {Uint8Array} update
 * @return {Uint8Array}
 */
export const encodeStateVectorFromUpdateV2 = update => wasm.encodeStateVectorFromUpdate(update, true)

/**
 * @param {Uint8Array} update
 * @return {Uint8Array}
 */
export const convertUpdateFormatV1ToV2 = update => wasm.convertUpdate(update, false)

/**
 * @param {Uint8Array} update
 * @return {Uint8Array}
 */
export const convertUpdateFormatV2ToV1 = update => wasm.convertUpdate(update, true)

/**
 * @param {Uint8Array} update
 * @param {import('./doc.js').DocOpts} [opts]
 * @return {Doc}
 */
export const createDocFromUpdate = (update, opts = {}) => {
    const doc = new Doc(opts)
    applyUpdate(doc, update)
    return doc
}

/**
 * @param {Uint8Array} update
 * @param {import('./doc.js').DocOpts} [opts]
 * @return {Doc}
 */
export const createDocFromUpdateV2 = (update, opts = {}) => {
    const doc = new Doc(opts)
    applyUpdateV2(doc, update)
    return doc
}

/**
 * @param {Doc} doc
 * @param {import('./doc.js').DocOpts} [opts]
 * @return {Doc}
 */
export const cloneDoc = (doc, opts) => {
    const clone = new Doc(opts)
    applyUpdate(clone, encodeStateAsUpdate(doc))
    return clone
}

/**
 * State of a document at some point in time (lib0 v1 encoded).
 */
export class Snapshot {
    /**
     * @param {Uint8Array} encoded
     */
    constructor(encoded) {
        this._encoded = encoded
    }

    /** @type {Map<number,number>} */
    get sv() {
        return new Map(wasm.snapshotStateVector(this._encoded))
    }
}

/**
 * @param {Doc} doc
 * @return {Snapshot}
 */
export const snapshot = doc => new Snapshot(doc._h.snapshot())

/**
 * @param {Snapshot} snapshot
 * @return {Uint8Array}
 */
export const encodeSnapshot = snapshot => snapshot._encoded

/**
 * @param {Snapshot} snapshot
 * @return {Uint8Array}
 */
export const encodeSnapshotV2 = snapshot => wasm.convertSnapshot(snapshot._encoded, false)

/**
 * @param {Uint8Array} buf
 * @return {Snapshot}
 */
export const decodeSnapshot = buf => {
    wasm.snapshotStateVector(buf) // validates
    return new Snapshot(buf)
}

/**
 * @param {Uint8Array} buf
 * @return {Snapshot}
 */
export const decodeSnapshotV2 = buf => new Snapshot(wasm.convertSnapshot(buf, true))

/**
 * @param {Snapshot} snap1
 * @param {Snapshot} snap2
 * @return {boolean}
 */
export const equalSnapshots = (snap1, snap2) => wasm.equalSnapshots(snap1._encoded, snap2._encoded)

/**
 * Creates a document with the state of `originDoc` at the time of a snapshot.
 *
 * @param {Doc} originDoc document created with `gc: false`
 * @param {Snapshot} snapshot
 * @param {Doc} [newDoc]
 * @return {Doc}
 */
export const createDocFromSnapshot = (originDoc, snapshot, newDoc = new Doc()) => {
    if (originDoc.gc) {
        throw new Error('Garbage-collection must be disabled in `originDoc`!')
    }
    applyUpdate(newDoc, originDoc._h.encodeStateFromSnapshot(snapshot._encoded, false))
    return newDoc
}

/**
 * @typedef {{ client: number, clock: number }} ID
 */

/**
 * @param {number} client
 * @param {number} clock
 * @return {ID}
 */
export const createID = (client, clock) => ({client, clock})

/**
 * @param {ID|null} a
 * @param {ID|null} b
 * @return {boolean}
 */
export const compareIDs = (a, b) => a === b || (a !== null && b !== null && a.client === b.client && a.clock === b.clock)

/**
 * A position which keeps pointing at the same place in face of concurrent changes.
 */
export class RelativePosition {
    /**
     * @param {ID|null} type
     * @param {string|null} tname
     * @param {ID|null} item
     * @param {number} [assoc]
     */
    constructor(type, tname, item, assoc = 0) {
        this.type = type
        this.tname = tname
        this.item = item
        this.assoc = assoc
    }
}

/**
 * @param {any} json
 * @return {RelativePosition}
 */
export const createRelativePositionFromJSON = json => new RelativePosition(json.type == null ? null : createID(json.type.client, json.type.clock), json.tname ?? null, json.item == null ? null : createID(json.item.client, json.item.clock), json.assoc == null ? 0 : json.assoc)

/**
 * @param {RelativePosition} rpos
 * @return {any}
 */
export const relativePositionToJSON = rpos => {
    /** @type {any} */
    const json = {}
    if (rpos.type) {
        json.type = rpos.type
    }
    if (rpos.tname) {
        json.tname = rpos.tname
    }
    if (rpos.item) {
        json.item = rpos.item
    }
    if (rpos.assoc != null) {
        json.assoc = rpos.assoc
    }
    return json
}

/**
 * Wire shape of a relative position (`relativePositionToJSON` skips an empty root name).
 *
 * @param {RelativePosition} rpos
 * @return {any}
 */
const toWire = ({type, tname, item, assoc}) => ({type, tname, item, assoc})

/**
 * Absolute index within a node, resolved from a {@link RelativePosition}.
 */
export class AbsolutePosition {
    /**
     * @param {import('./node.js').Node} type
     * @param {number} index
     * @param {number} [assoc]
     */
    constructor(type, index, assoc = 0) {
        this.type = type
        this.index = index
        this.assoc = assoc
    }
}

/**
 * @param {import('./node.js').Node} type
 * @param {number} index
 * @param {number} [assoc] `>= 0` sticks to the right element, `< 0` to the left one
 * @return {RelativePosition}
 */
export const createRelativePositionFromTypeIndex = (type, index, assoc = 0) => {
    const json = /** @type {Doc} */ (type.doc)._h.stickyIndex(type._id, index, assoc)
    if (json === undefined) {
        throw new Error('index out of bounds')
    }
    // yrs keeps only the sign of `assoc`
    return createRelativePositionFromJSON({...json, assoc})
}

/**
 * @param {RelativePosition} rpos
 * @param {Doc} doc
 * @param {boolean} [followUndoneDeletions] follow content recreated by undo
 * @return {AbsolutePosition|null}
 */
export const createAbsolutePositionFromRelativePosition = (rpos, doc, followUndoneDeletions = true) => {
    const res = doc._h.stickyOffset(toWire(rpos), followUndoneDeletions)
    return res === undefined ? null : new AbsolutePosition(doc._node(res.id), res.index, rpos.assoc)
}

/**
 * @param {RelativePosition} rpos
 * @return {Uint8Array}
 */
export const encodeRelativePosition = rpos => wasm.encodeStickyIndex(toWire(rpos))

/**
 * @param {Uint8Array} uint8Array
 * @return {RelativePosition}
 */
export const decodeRelativePosition = uint8Array => createRelativePositionFromJSON(wasm.decodeStickyIndex(uint8Array))

/**
 * @param {RelativePosition|null} a
 * @param {RelativePosition|null} b
 * @return {boolean}
 */
export const compareRelativePositions = (a, b) => a === b || (
    a !== null && b !== null && a.tname === b.tname && compareIDs(a.item, b.item) && compareIDs(a.type, b.type) && a.assoc === b.assoc
)

/**
 * Path of keys and indexes from `parent` down to `child`.
 *
 * @param {import('./node.js').Node} parent
 * @param {import('./node.js').Node} child
 * @return {Array<string|number>}
 */
export const getPathTo = (parent, child) => {
    const doc = /** @type {Doc} */ (child.doc)
    const path = doc._h.path(child._id)
    const prefix = doc._h.path(parent._id)
    const isPrefix = prefix.length <= path.length && prefix.every((s, i) => s === path[i])
    // a root name is not a part of the path
    return path.slice(isPrefix ? prefix.length : 1)
}

/**
 * Checks if `parent` is an ancestor of `child`.
 *
 * @param {import('./node.js').Node} parent
 * @param {import('./node.js').Node|null} child
 * @return {boolean}
 */
export const isParentOf = (parent, child) => {
    let node = child?.parent ?? null
    while (node !== null) {
        if (node === parent) return true
        node = node.parent
    }
    return false
}
