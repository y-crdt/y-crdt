use crate::convert::*;
use crate::report::Report;
use std::collections::HashMap;
use wasm_bindgen::prelude::*;
use yrs::lib0::{Decode, Encode, Encoder};
use yrs::{
    Assoc, DefaultFormatter, DeltaOptions, Doc, NodeID, Snapshot, StateVector, StickyIndex,
    Transaction, TransactionMut, Update, Uuid,
};

pub const ERR_NO_TXN: &str = "no open transaction";
pub const ERR_TXN_OPEN: &str = "transaction is already open";
pub const ERR_NO_SUBDOC: &str = "subdocument no longer exists in its parent document";
pub const ERR_ATTACHED: &str = "document is already a subdocument";
pub const ERR_DECODE: &str = "can't decode the update";
pub const ERR_APPLY: &str = "update can't be applied";
pub const ERR_SNAPSHOT: &str = "document state at this snapshot was garbage collected";

/// Where the document of a [DocHandle] lives.
enum DocContainer {
    Own(Box<Doc>),
    /// Subdocument found by guid in the document of the parent handle.
    Sub {
        parent: *const DocHandle,
        guid: Uuid,
    },
    /// Destroyed subdocument.
    Detached,
}

/// A document with a slot for its open read-write transaction.
#[wasm_bindgen(skip_typescript)]
pub struct DocHandle {
    txn: Option<TransactionMut<'static>>,
    doc: DocContainer,
    /// Nodes with JS listeners mapped onto `OBSERVE`/`DEEP` flags.
    observed_nodes: HashMap<NodeID, u8>,
}

impl Drop for DocHandle {
    fn drop(&mut self) {
        if let Some(txn) = self.txn.take() {
            match self.doc {
                // dropped transaction commits itself
                DocContainer::Own(_) => drop(txn),
                // the parent may be gone already: never touch it
                _ => std::mem::forget(txn),
            }
        }
    }
}

impl DocHandle {
    fn with_doc(doc: Doc) -> Self {
        DocHandle {
            txn: None,
            doc: DocContainer::Own(Box::new(doc)),
            observed_nodes: HashMap::new(),
        }
    }

    pub(crate) fn swap(&mut self, parent: *const DocHandle) -> Option<Box<Doc>> {
        match std::mem::replace(&mut self.doc, DocContainer::Detached) {
            DocContainer::Own(doc) => {
                self.doc = DocContainer::Sub {
                    parent,
                    guid: doc.guid().clone(),
                };
                Some(doc)
            }
            sub @ DocContainer::Sub { .. } => {
                self.doc = sub; // revert
                None
            }
            DocContainer::Detached => None, // already detached
        }
    }

    pub(crate) fn doc_ptr(&self) -> Result<*mut Doc> {
        self.doc.ptr()
    }

    pub(crate) fn doc(&self) -> Result<&Doc> {
        // SAFETY: `doc_ptr` resolves a live document; its writes happen only through `self`.
        Ok(unsafe { &*self.doc_ptr()? })
    }

    /// The open transaction, re-pointed onto the current address of the document.
    pub(crate) fn txn_mut(&mut self) -> Result<&mut TransactionMut<'static>> {
        let doc = self.doc_ptr()?;
        let txn = self.txn.as_mut().ok_or_else(|| err(ERR_NO_TXN))?;
        // SAFETY: Transaction is repr(C) with `doc: &mut Doc` as its first field.
        unsafe { *(txn as *mut TransactionMut<'static> as *mut *mut Doc) = doc };
        Ok(txn)
    }

    /// Runs `f` over the open transaction or a temporary read-only one.
    pub(crate) fn read<R>(&mut self, f: impl FnOnce(&Transaction<&Doc>) -> R) -> Result<R> {
        if self.txn.is_some() {
            Ok(f(self.txn_mut()?.as_readonly()))
        } else {
            Ok(f(&self.doc()?.transact()))
        }
    }

    fn read_node<R>(
        &mut self,
        id: JsValue,
        f: impl FnOnce(yrs::NodeRef<&Transaction<&Doc>>) -> R,
    ) -> Result<Option<R>> {
        let id = node_id_from_js(&id)?;
        self.read(|txn| txn.node(id).map(f))
    }
}

fn update(bytes: &[u8], v2: bool) -> Result<Update> {
    let update = if v2 {
        Update::decode_v2(bytes)
    } else {
        Update::decode_v1(bytes)
    };
    update.map_err(|_| err(ERR_DECODE))
}

#[wasm_bindgen]
impl DocHandle {
    #[wasm_bindgen(constructor)]
    pub fn new(options: JsValue) -> Result<DocHandle> {
        Ok(Self::with_doc(Doc::with_options(options_from_js(&options))))
    }

    /// Handle of a subdocument `guid` of the `parent` document.
    pub fn subdoc(parent: &DocHandle, guid: String) -> DocHandle {
        DocHandle {
            txn: None,
            doc: DocContainer::Sub {
                parent: parent as *const DocHandle,
                guid: guid.into(),
            },
            observed_nodes: HashMap::new(),
        }
    }

    /// Invalidates the handle of a destroyed subdocument.
    pub fn detach(&mut self) {
        if let DocContainer::Sub { .. } = self.doc {
            std::mem::forget(self.txn.take());
            self.doc = DocContainer::Detached;
        }
    }

    #[wasm_bindgen(getter, js_name = clientID)]
    pub fn client_id(&self) -> Result<f64> {
        Ok(self.doc()?.client_id().get() as f64)
    }

    #[wasm_bindgen(getter)]
    pub fn guid(&self) -> Result<String> {
        Ok(self.doc()?.guid().to_string())
    }

    #[wasm_bindgen(getter)]
    pub fn collectionid(&self) -> Result<Option<String>> {
        Ok(self.doc()?.collection_id().map(|c| c.to_string()))
    }

    #[wasm_bindgen(getter)]
    pub fn gc(&self) -> Result<bool> {
        Ok(!self.doc()?.skip_gc())
    }

    #[wasm_bindgen(getter, js_name = autoLoad)]
    pub fn auto_load(&self) -> Result<bool> {
        Ok(self.doc()?.auto_load())
    }

    #[wasm_bindgen(getter, js_name = shouldLoad)]
    pub fn should_load(&self) -> Result<bool> {
        Ok(self.doc()?.should_load())
    }

    #[wasm_bindgen(js_name = openTransaction)]
    pub fn open_transaction(&mut self) -> Result<()> {
        if self.txn.is_some() {
            return Err(err(ERR_TXN_OPEN));
        }
        // SAFETY: the transaction is dropped before the document (see `Drop`, `commit`).
        let doc: &'static mut Doc = unsafe { &mut *self.doc_ptr()? };
        self.txn = Some(doc.transact_mut());
        Ok(())
    }

    /// Commits the open transaction and returns the report of its changes (see [Report]).
    pub fn commit(&mut self, flags: u32) -> Result<JsValue> {
        if self.txn.is_none() {
            return Err(err(ERR_NO_TXN));
        }
        if let Err(e) = self.txn_mut() {
            std::mem::forget(self.txn.take()); // its document is gone
            return Err(e);
        }
        let txn = self.txn.take().unwrap();
        let mut report = Report::new(flags, &self.observed_nodes);
        txn.commit(&mut report);
        Ok(report.into_js())
    }

    /// Sets listener flags (`OBSERVE`, `DEEP`) of a node. `0` stops watching it.
    pub fn watch(&mut self, id: JsValue, flags: u8) -> Result<()> {
        let id = node_id_from_js(&id)?;
        if flags == 0 {
            self.observed_nodes.remove(&id);
        } else {
            self.observed_nodes.insert(id, flags);
        }
        Ok(())
    }

    pub fn len(&mut self, id: JsValue) -> Result<u32> {
        Ok(self.read_node(id, |n| n.len())?.unwrap_or(0))
    }

    #[wasm_bindgen(js_name = attrLen)]
    pub fn attr_len(&mut self, id: JsValue) -> Result<u32> {
        Ok(self.read_node(id, |n| n.attr_len())?.unwrap_or(0))
    }

    pub fn name(&mut self, id: JsValue) -> Result<Option<String>> {
        Ok(self
            .read_node(id, |n| n.name().map(|n| n.to_string()))?
            .flatten())
    }

    /// Parent node id or `null`.
    pub fn parent(&mut self, id: JsValue) -> Result<JsValue> {
        let parent = self.read_node(id, |n| n.parent())?.flatten();
        Ok(parent.map_or(JsValue::NULL, |p| node_id_to_js(&p)))
    }

    /// Child at `index` or `undefined`.
    pub fn get(&mut self, id: JsValue, index: u32) -> Result<JsValue> {
        let value = self.read_node(id, |n| n.get(index))?.flatten();
        Ok(value.map_or(JsValue::UNDEFINED, |v| out_to_js(&v)))
    }

    /// Attribute value or `undefined`.
    pub fn attr(&mut self, id: JsValue, key: String) -> Result<JsValue> {
        let value = self.read_node(id, |n| n.attr(&key))?.flatten();
        Ok(value.map_or(JsValue::UNDEFINED, |v| out_to_js(&v)))
    }

    #[wasm_bindgen(js_name = hasAttr)]
    pub fn has_attr(&mut self, id: JsValue, key: String) -> Result<bool> {
        Ok(self
            .read_node(id, |n| n.contains_attr(&key))?
            .unwrap_or(false))
    }

    /// All attributes as a plain object.
    pub fn attrs(&mut self, id: JsValue) -> Result<JsValue> {
        let obj = object();
        self.read_node(id, |n| {
            for (key, value) in n.attrs() {
                set(&obj, key, &out_to_js(&value));
            }
        })?;
        Ok(obj)
    }

    pub fn delta(&mut self, id: JsValue, deep: bool) -> Result<JsValue> {
        let delta = self.read_node(id, |n| {
            let opts = DeltaOptions {
                deep,
                ..Default::default()
            };
            n.delta(&opts)
        })?;
        Ok(delta_to_js(&delta.unwrap_or_default()))
    }

    /// Path from the document root: root name followed by keys and indexes.
    pub fn path(&mut self, id: JsValue) -> Result<JsValue> {
        let path = self.read_node(id, |n| n.path())?.unwrap_or_default();
        Ok(array(path.iter().map(|s| match s {
            yrs::node::PathSegment::Key(k) => JsValue::from_str(k),
            yrs::node::PathSegment::Index(i) => JsValue::from(*i),
        })))
    }

    /// Applies a delta, in which nodes can carry a `bind` index below `binds`. Returns ids of
    /// the inserted ones by that index (`undefined` if not inserted), unless `binds` is 0.
    #[wasm_bindgen(js_name = nodeApplyDelta)]
    pub fn node_apply_delta(&mut self, id: JsValue, delta: JsValue, binds: u32) -> Result<JsValue> {
        let id = node_id_from_js(&id)?;
        let parent = self as *const DocHandle;
        let mut ids = vec![NO_ID; binds as usize];
        let mut slots: Vec<_> = ids.iter_mut().map(Some).collect();
        let delta = delta_from_js(&delta, parent, &mut slots)?;
        // missing or deleted nodes ignore changes, like deleted types in yjs
        if let Some(mut node) = self.txn_mut()?.node_mut(id) {
            node.apply_delta(delta);
        }
        if ids.is_empty() {
            return Ok(JsValue::UNDEFINED);
        }
        let ids = ids.iter().map(|id| match *id {
            NO_ID => JsValue::UNDEFINED,
            id => id_to_js(&id),
        });
        Ok(array(ids))
    }

    #[wasm_bindgen(js_name = applyUpdate)]
    pub fn apply_update(&mut self, bytes: &[u8], v2: bool) -> Result<()> {
        let update = update(bytes, v2)?;
        self.txn_mut()?
            .apply_update(update)
            .map_err(|_| err(ERR_APPLY))
    }

    #[wasm_bindgen(js_name = encodeStateAsUpdate)]
    pub fn encode_state_as_update(&mut self, sv: Option<Vec<u8>>, v2: bool) -> Result<Vec<u8>> {
        let sv = match sv {
            Some(sv) if !sv.is_empty() => {
                StateVector::decode_v1(&sv).map_err(|_| err(ERR_DECODE))?
            }
            _ => StateVector::default(),
        };
        self.read(|txn| {
            if v2 {
                txn.encode_state_as_update_v2(&sv)
            } else {
                txn.encode_state_as_update_v1(&sv)
            }
        })
    }

    #[wasm_bindgen(js_name = encodeStateVector)]
    pub fn encode_state_vector(&mut self) -> Result<Vec<u8>> {
        self.read(|txn| txn.state_vector().encode_v1())
    }

    /// lib0 v1 encoded snapshot of the document.
    pub fn snapshot(&mut self) -> Result<Vec<u8>> {
        self.read(|txn| txn.snapshot().encode_v1())
    }

    #[wasm_bindgen(js_name = encodeStateFromSnapshot)]
    pub fn encode_state_from_snapshot(&mut self, snapshot: &[u8], v2: bool) -> Result<Vec<u8>> {
        let snapshot = Snapshot::decode_v1(snapshot).map_err(|_| err(ERR_DECODE))?;
        self.read(|txn| {
            let result = if v2 {
                let mut encoder = yrs::lib0::EncoderV2::new();
                txn.encode_state_from_snapshot(&snapshot, &mut encoder)
                    .map(|_| encoder.to_vec())
            } else {
                let mut encoder = yrs::lib0::EncoderV1::new();
                txn.encode_state_from_snapshot(&snapshot, &mut encoder)
                    .map(|_| encoder.to_vec())
            };
            result.map_err(|_| err(ERR_SNAPSHOT))
        })?
    }

    #[wasm_bindgen(js_name = rootNames)]
    pub fn root_names(&mut self) -> Result<Vec<String>> {
        self.read(|txn| txn.root_refs().map(|(name, _)| name.to_string()).collect())
    }

    /// Requests this subdocument to be loaded within the `parent` transaction.
    pub fn load(&mut self, parent: &mut DocHandle) -> Result<()> {
        let doc = self.doc_ptr()?;
        let txn = parent.txn_mut()?;
        // SAFETY: `load` only flags the subdoc, it doesn't touch the parent's subdocs map.
        unsafe { (*doc).load(txn) };
        Ok(())
    }

    /// Destroys this subdocument within the `parent` transaction and detaches the handle.
    #[wasm_bindgen(js_name = destroySubdoc)]
    pub fn destroy_subdoc(&mut self, parent: &mut DocHandle) -> Result<()> {
        let doc = self.doc_ptr()?;
        let txn = parent.txn_mut()?;
        // SAFETY: `destroy` replaces (drops) the subdoc in the parent's map as its last access to it.
        unsafe { (*doc).destroy(Some(txn)) };
        self.detach();
        Ok(())
    }

    /// Relative position JSON (`{item|type|tname, assoc}`) of an `index` within a node.
    #[wasm_bindgen(js_name = stickyIndex)]
    pub fn sticky_index(&mut self, id: JsValue, index: u32, assoc: i32) -> Result<JsValue> {
        let assoc = if assoc < 0 {
            Assoc::Before
        } else {
            Assoc::After
        };
        let node = node_id_from_js(&id)?;
        let pos = self.read(|txn| match txn.node(node.clone()) {
            // like yjs, positions past the content stick to the node (yrs returns `None`)
            Some(n) => n
                .sticky_index(index, assoc)
                .or_else(|| Some(StickyIndex::from_type(node, assoc))),
            // root which was never written to is empty
            None if matches!(node, NodeID::Root(_)) => Some(StickyIndex::from_type(node, assoc)),
            None => None,
        })?;
        Ok(pos.map_or(JsValue::UNDEFINED, |p| sticky_to_js(&p)))
    }

    /// Resolves relative position JSON into `{id, index, assoc}` or `undefined`.
    #[wasm_bindgen(js_name = stickyOffset)]
    pub fn sticky_offset(&mut self, pos: JsValue, follow: bool) -> Result<JsValue> {
        let pos = sticky_from_js(&pos)?;
        let offset = self.read(|txn| {
            let offset = pos.get_offset_fmt(txn, follow, &DefaultFormatter)?;
            let obj = object();
            set(&obj, "id", &node_id_to_js(&offset.branch.id()));
            set(&obj, "index", &JsValue::from(offset.index));
            set(&obj, "assoc", &JsValue::from(offset.assoc as i8));
            Some(obj)
        })?;
        Ok(offset.unwrap_or(JsValue::UNDEFINED))
    }
}

impl DocContainer {
    /// Resolves the current address of the document (subdocs move when their parent rehashes).
    fn ptr(&self) -> Result<*mut Doc> {
        match self {
            DocContainer::Own(doc) => Ok(&**doc as *const Doc as *mut Doc),
            DocContainer::Sub { parent, guid } => {
                // SAFETY: JS keeps a parent handle alive as long as its subdocuments.
                let parent = unsafe { &mut *(**parent).doc_ptr()? };
                let doc = parent.subdocs_mut().find(|d| d.guid() == guid);
                doc.map(|d| d as *mut Doc).ok_or_else(|| err(ERR_NO_SUBDOC))
            }
            DocContainer::Detached => Err(err(ERR_NO_SUBDOC)),
        }
    }
}
