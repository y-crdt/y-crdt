use crate::convert::*;
use crate::doc::DocHandle;
use wasm_bindgen::prelude::*;
use yrs::undo::{StackItem, UndoError, UndoManager};
use yrs::NoReporter;

/// Stack item metadata: every stack item owns a JS `Map`.
pub struct Meta(js_sys::Map);

impl Default for Meta {
    fn default() -> Self {
        Meta(js_sys::Map::new())
    }
}

/// `track` result: a new stack item was added.
const ADDED: u8 = 1;
/// `track` result: the last stack item was extended.
const UPDATED: u8 = 2;
/// `track` flag: the redo stack was cleared.
const REDO_CLEARED: u8 = 4;

#[wasm_bindgen(skip_typescript)]
pub struct UndoHandle {
    mgr: UndoManager<Meta>,
}

/// Meta of a reverted stack item, or `undefined` if nothing was reverted in this document.
fn popped(res: std::result::Result<Option<StackItem<Meta>>, UndoError>) -> Result<JsValue> {
    match res {
        Ok(Some(item)) => Ok(item.meta.0.into()),
        // next stack item belongs to another document: the caller continues there
        Ok(None) | Err(UndoError::DocMismatch { .. }) => Ok(JsValue::UNDEFINED),
        Err(UndoError::DirtyTransaction) => Err(err("transaction already contains changes")),
    }
}

#[wasm_bindgen]
impl UndoHandle {
    #[wasm_bindgen(constructor)]
    pub fn new() -> Self {
        UndoHandle {
            mgr: UndoManager::new(),
        }
    }

    /// Adds a node (or the whole document if `id` is `undefined`) to the scope.
    #[wasm_bindgen(js_name = expandScope)]
    pub fn expand_scope(&mut self, doc: &mut DocHandle, id: JsValue) -> Result<()> {
        if id.is_undefined() {
            self.mgr.expand_scope(doc.doc()?);
            return Ok(());
        }
        let id = node_id_from_js(&id)?;
        match doc.txn_mut() {
            Ok(txn) => {
                if let Some(node) = txn.node_mut(id) {
                    self.mgr.expand_scope(&node);
                }
            }
            Err(_) => {
                // root nodes are created by a write transaction (without changes)
                // SAFETY: no transaction is open, so nothing else borrows the document.
                let doc = unsafe { &mut *doc.doc_ptr()? };
                let mut txn = doc.transact_mut();
                if let Some(node) = txn.node_mut(id) {
                    self.mgr.expand_scope(&node);
                }
                txn.commit(&mut NoReporter);
            }
        }
        Ok(())
    }

    /// Tracks changes of the open transaction: `ADDED`/`UPDATED` with `REDO_CLEARED` flag, or 0.
    pub fn track(&mut self, doc: &mut DocHandle) -> Result<u8> {
        let txn = doc.txn_mut()?;
        let (undo_len, redo_len) = (self.mgr.undo_stack().len(), self.mgr.redo_stack().len());
        self.mgr.track(&*txn);
        let top = self.mgr.undo_stack().last();
        let mut result = if self.mgr.undo_stack().len() > undo_len {
            ADDED
        } else if top.is_some_and(|top| {
            top.doc() == txn.doc().guid()
                && (txn.insert_set().overlaps(top.insertions())
                    || txn.delete_set().overlaps(top.deletions()))
        }) {
            UPDATED
        } else {
            0
        };
        if redo_len > self.mgr.redo_stack().len() {
            result |= REDO_CLEARED;
        }
        Ok(result)
    }

    /// Seals the last stack item, so that next changes start a new one.
    pub fn capture(&mut self) {
        self.mgr.capture();
    }

    /// Undoes the last stack item within the open transaction. Returns its meta or `undefined`.
    pub fn undo(&mut self, doc: &mut DocHandle) -> Result<JsValue> {
        popped(self.mgr.undo(doc.txn_mut()?))
    }

    /// Redoes the last stack item within the open transaction. Returns its meta or `undefined`.
    pub fn redo(&mut self, doc: &mut DocHandle) -> Result<JsValue> {
        popped(self.mgr.redo(doc.txn_mut()?))
    }

    /// Guid of the document of the last undo (or redo) stack item.
    #[wasm_bindgen(js_name = topDoc)]
    pub fn top_doc(&self, undo: bool) -> Option<String> {
        let stack = if undo {
            self.mgr.undo_stack()
        } else {
            self.mgr.redo_stack()
        };
        stack.last().map(|i| i.doc().to_string())
    }

    /// Drops stack items of a document.
    #[wasm_bindgen(js_name = removeDoc)]
    pub fn remove_doc(&mut self, guid: &str) {
        self.mgr.undo_stack_mut().retain(|i| &**i.doc() != guid);
        self.mgr.redo_stack_mut().retain(|i| &**i.doc() != guid);
    }

    /// Clears stacks within the open transaction.
    pub fn clear(&mut self, doc: &mut DocHandle, undo: bool, redo: bool) -> Result<()> {
        let txn = doc.txn_mut()?;
        if undo {
            self.mgr.clear_undo(txn);
        }
        if redo {
            self.mgr.clear_redo(txn);
        }
        Ok(())
    }

    #[wasm_bindgen(getter, js_name = undoLen)]
    pub fn undo_len(&self) -> u32 {
        self.mgr.undo_stack().len() as u32
    }

    #[wasm_bindgen(getter, js_name = redoLen)]
    pub fn redo_len(&self) -> u32 {
        self.mgr.redo_stack().len() as u32
    }

    /// Meta of an undo (or redo) stack item.
    pub fn meta(&self, undo: bool, index: u32) -> JsValue {
        let stack = if undo {
            self.mgr.undo_stack()
        } else {
            self.mgr.redo_stack()
        };
        stack
            .get(index as usize)
            .map_or(JsValue::UNDEFINED, |i| i.meta.0.clone().into())
    }
}
