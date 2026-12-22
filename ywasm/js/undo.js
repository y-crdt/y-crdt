import wasm from './wasm/ywasm.js'
import { Observable } from './observable.js'
import { Doc } from './doc.js'

/** `UndoHandle.track` result flags. */
const ADDED = 1
const UPDATED = 2
const REDO_CLEARED = 4

/**
 * An undo-/redo-able change. `meta` is kept with the item while it moves between stacks.
 */
export class StackItem {
  /**
   * @param {Map<any, any>} meta
   */
  constructor (meta) {
    this.meta = meta
  }
}

/**
 * @typedef {Object} UndoManagerOptions
 * @property {number} [captureTimeout=500] changes made within this time (ms) are merged
 * @property {function(import('./transaction.js').Transaction):boolean} [captureTransaction] filters
 * transactions to track. It's called before commit: change fields of the transaction are empty.
 * @property {Set<any>} [trackedOrigins=new Set([null])] origins (or their constructors) to track
 * @property {Doc} [doc] document of the scope
 */

/**
 * Tracks changes of nodes (or whole documents) in its scope, so that they can be undone.
 */
export class UndoManager extends Observable {
  /**
   * @param {Doc|import('./node.js').Node|Array<Doc|import('./node.js').Node>} typeScope
   * @param {UndoManagerOptions} [opts]
   */
  constructor (typeScope, {
    captureTimeout = 500,
    captureTransaction = _tr => true,
    trackedOrigins = new Set([null]),
    doc = /** @type {Doc} */ (Array.isArray(typeScope) ? typeScope[0].doc : typeScope instanceof Doc ? typeScope : typeScope.doc)
  } = {}) {
    super()
    /** @type {any} */
    this._h = new wasm.UndoHandle()
    /** @type {Array<Doc|import('./node.js').Node>} */
    this.scope = []
    /** First document of the scope. */
    this.doc = doc
    /**
     * Tracked documents by guid.
     * @type {Map<string, Doc>}
     */
    this._docs = new Map()
    trackedOrigins.add(this)
    this.trackedOrigins = trackedOrigins
    this.captureTransaction = captureTransaction
    this.undoing = false
    this.redoing = false
    /**
     * Stack item being undone/redone, while its transaction is dispatched.
     * @type {StackItem|null}
     */
    this.currStackItem = null
    this.lastChange = 0
    this.captureTimeout = captureTimeout
    /**
     * Emits stack events of a transaction tracked before its commit.
     * @param {import('./transaction.js').Transaction} tr
     */
    this.afterTransactionHandler = tr => {
      const result = tr._undo.get(this)
      if (result === undefined) return
      if (result.cleared) {
        this.emit('stack-cleared', [{ undoStackCleared: false, redoStackCleared: true }])
      }
      const stack = result.type === 'undo' ? this.undoStack : this.redoStack
      const event = { stackItem: stack[stack.length - 1], origin: tr.origin, type: result.type, changedParentTypes: tr.changedParentTypes }
      this.emit(result.added ? 'stack-item-added' : 'stack-item-updated', [event, this])
    }
    this.destroy = this.destroy.bind(this)
    this._untrackDoc = this._untrackDoc.bind(this)
    this._trackDoc(doc)
    this.addToScope(typeScope)
  }

  /**
   * Extends the scope. Nodes and documents may belong to different documents.
   *
   * @param {Doc|import('./node.js').Node|Array<Doc|import('./node.js').Node>} nodes
   */
  addToScope (nodes) {
    nodes = Array.isArray(nodes) ? nodes : [nodes]
    for (const node of nodes) {
      if (this.scope.includes(node)) continue
      const doc = /** @type {Doc} */ (node instanceof Doc ? node : node.doc)
      this._trackDoc(doc)
      this.scope.push(node)
      this._h.expandScope(doc._h, node instanceof Doc ? undefined : node._id)
    }
  }

  /**
   * @param {Doc} doc
   */
  _trackDoc (doc) {
    if (doc._undoManagers.has(this)) return
    this._docs.set(doc.guid, doc)
    doc.on('afterTransaction', this.afterTransactionHandler)
    doc.on('destroy', this._untrackDoc)
    doc._undoManagers.add(this)
  }

  /**
   * Stops tracking a destroyed document: its stack items are dropped. The manager is destroyed
   * with its last document.
   *
   * @param {Doc} doc
   */
  _untrackDoc (doc) {
    doc.off('afterTransaction', this.afterTransactionHandler)
    doc.off('destroy', this._untrackDoc)
    doc._undoManagers.delete(this)
    this._docs.delete(doc.guid)
    this._h.removeDoc(doc.guid)
    this.scope = this.scope.filter(node => node !== doc && (node instanceof Doc || node.doc !== doc))
    if (this._docs.size === 0) {
      this.destroy()
    } else if (this.doc === doc) {
      this.doc = this._docs.values().next().value
    }
  }

  /**
   * @param {any} origin
   */
  addTrackedOrigin (origin) {
    this.trackedOrigins.add(origin)
  }

  /**
   * @param {any} origin
   */
  removeTrackedOrigin (origin) {
    this.trackedOrigins.delete(origin)
  }

  /**
   * Tracks changes of a transaction about to be committed.
   *
   * @param {import('./transaction.js').Transaction} tr
   */
  _track (tr) {
    // undo/redo record their own stack items
    if (this.undoing || this.redoing) return
    if (!this.captureTransaction(tr) || (!this.trackedOrigins.has(tr.origin) && (!tr.origin || !this.trackedOrigins.has(tr.origin.constructor)))) {
      return
    }
    const now = Date.now()
    if (!(this.lastChange > 0 && now - this.lastChange < this.captureTimeout)) {
      this._h.capture()
    }
    const result = this._h.track(tr.doc._h)
    if ((result & (ADDED | UPDATED)) !== 0) {
      this.lastChange = now
      tr._undo.set(this, { added: (result & ADDED) !== 0, cleared: (result & REDO_CLEARED) !== 0, type: 'undo' })
    }
  }

  /** @type {Array<StackItem>} */
  get undoStack () {
    return Array.from({ length: this._h.undoLen }, (_, i) => new StackItem(this._h.meta(true, i)))
  }

  /** @type {Array<StackItem>} */
  get redoStack () {
    return Array.from({ length: this._h.redoLen }, (_, i) => new StackItem(this._h.meta(false, i)))
  }

  /**
   * @param {boolean} [clearUndoStack]
   * @param {boolean} [clearRedoStack]
   */
  clear (clearUndoStack = true, clearRedoStack = true) {
    if ((clearUndoStack && this.canUndo()) || (clearRedoStack && this.canRedo())) {
      const docs = Array.from(this._docs.values())
      docs.forEach((doc, i) => doc.transact(() => {
        this._h.clear(doc._h, clearUndoStack, clearRedoStack)
        if (i === docs.length - 1) {
          this.emit('stack-cleared', [{ undoStackCleared: clearUndoStack, redoStackCleared: clearRedoStack }])
        }
      }))
    }
  }

  /**
   * The next change won't be merged with the last stack item.
   */
  stopCapturing () {
    this.lastChange = 0
  }

  /**
   * @param {boolean} undo
   * @return {StackItem|null}
   */
  _pop (undo) {
    /** @type {StackItem|null} */
    let res = null
    /** @type {any} */
    let tr = null
    /** @type {string|undefined} */
    let guid
    // a stack item is reverted in its own document: pop until a change is performed
    while (res === null && (guid = this._h.topDoc(undo)) !== undefined) {
      const doc = /** @type {Doc} */ (this._docs.get(guid))
      doc.transact(t => {
        tr = t
        const meta = undo ? this._h.undo(doc._h) : this._h.redo(doc._h)
        if (meta !== undefined) {
          res = this.currStackItem = new StackItem(meta)
          // the reverting change is pushed onto the other stack
          t._undo.set(this, { added: true, cleared: false, type: undo ? 'redo' : 'undo' })
        }
      }, this)
    }
    if (res !== null) {
      this.emit('stack-item-popped', [{ stackItem: res, type: undo ? 'undo' : 'redo', changedParentTypes: tr.changedParentTypes, origin: this }, this])
      this.currStackItem = null
    }
    return res
  }

  /**
   * Undoes the last stack item.
   *
   * @return {StackItem|null}
   */
  undo () {
    this.undoing = true
    try {
      return this._pop(true)
    } finally {
      this.undoing = false
    }
  }

  /**
   * Redoes the last undone stack item.
   *
   * @return {StackItem|null}
   */
  redo () {
    this.redoing = true
    try {
      return this._pop(false)
    } finally {
      this.redoing = false
    }
  }

  /**
   * @return {boolean}
   */
  canUndo () {
    return this._h.undoLen > 0
  }

  /**
   * @return {boolean}
   */
  canRedo () {
    return this._h.redoLen > 0
  }

  destroy () {
    this.trackedOrigins.delete(this)
    for (const doc of this._docs.values()) {
      doc.off('afterTransaction', this.afterTransactionHandler)
      doc.off('destroy', this._untrackDoc)
      doc._undoManagers.delete(this)
    }
    this._docs.clear()
    super.destroy()
  }
}
