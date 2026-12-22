/**
 * Yjs v14 compatible API on top of the yrs WebAssembly core.
 * @module ywasm
 */

import wasm from './wasm/ywasm.js'

export { Observable } from './observable.js'
export { Doc } from './doc.js'
export { Node } from './node.js'
export { Transaction, YEvent, transact } from './transaction.js'
export { UndoManager, StackItem } from './undo.js'
export {
  applyUpdate,
  applyUpdateV2,
  encodeStateAsUpdate,
  encodeStateAsUpdateV2,
  encodeStateVector,
  decodeStateVector,
  mergeUpdates,
  mergeUpdatesV2,
  diffUpdate,
  diffUpdateV2,
  encodeStateVectorFromUpdate,
  encodeStateVectorFromUpdateV2,
  convertUpdateFormatV1ToV2,
  convertUpdateFormatV2ToV1,
  createDocFromUpdate,
  createDocFromUpdateV2,
  cloneDoc,
  Snapshot,
  snapshot,
  encodeSnapshot,
  encodeSnapshotV2,
  decodeSnapshot,
  decodeSnapshotV2,
  equalSnapshots,
  createDocFromSnapshot,
  RelativePosition,
  AbsolutePosition,
  createRelativePositionFromTypeIndex,
  createAbsolutePositionFromRelativePosition,
  encodeRelativePosition,
  decodeRelativePosition,
  relativePositionToJSON,
  createRelativePositionFromJSON,
  compareRelativePositions,
  createID,
  compareIDs,
  getPathTo,
  isParentOf
} from './encoding.js'

/**
 * Logs Rust panics with `console.error`.
 */
export const setPanicHook = () => wasm.setPanicHook()
