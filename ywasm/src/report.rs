use crate::convert::*;
use std::collections::{HashMap, HashSet};
use wasm_bindgen::JsValue;
use yrs::lib0::EncoderV1;
use yrs::{Doc, NodeID, Reporter, StateVector, Subdocs, Transaction};

/// Watch flag: node has `observeDeep` or `'delta'` listeners (`1` marks `observe` listeners).
pub const DEEP: u8 = 2;

/// Report all changed nodes, their ancestors and state vectors.
pub const FULL: u32 = 1;
/// Report lib0 v1 update.
pub const UPDATE: u32 = 2;
/// Report lib0 v2 update.
pub const UPDATE_V2: u32 = 4;

/// Commit report. Its JS shape:
/// ```text
/// {
///   events: [{id, keys, children, delta, deltaDeep}], // watched nodes modified directly
///   deep: [{id, deltaDeep?}],     // deep-watched nodes in changedParentTypes order
///   changed?: [[id, keys]],       // FULL: modified nodes (`null` key = children)
///   parents?: [[id, [ids]]],      // FULL: changed parent types with modified nodes within them
///   before?, after?: [[client, clock]], // FULL: state vectors
///   subdocs?: {added, removed, loaded},
///   update?, updateV2?: Uint8Array
/// }
/// ```
pub struct Report<'a> {
    flags: u32,
    watched: &'a HashMap<NodeID, u8>,
    subdocs: Subdocs,
    before: StateVector,
    after: StateVector,
    out: JsValue,
}

impl<'a> Report<'a> {
    pub fn new(flags: u32, watched: &'a HashMap<NodeID, u8>) -> Self {
        Report {
            flags,
            watched,
            subdocs: Subdocs::default(),
            before: StateVector::default(),
            after: StateVector::default(),
            out: object(),
        }
    }

    pub fn into_js(self) -> JsValue {
        self.out
    }

    fn full(&self) -> bool {
        self.flags & FULL != 0
    }
}

fn str_or_null(s: &Option<std::sync::Arc<str>>) -> JsValue {
    s.as_deref().map_or(JsValue::NULL, JsValue::from_str)
}

fn strings<'s>(items: impl Iterator<Item = &'s std::sync::Arc<str>>) -> JsValue {
    array(items.map(|s| JsValue::from_str(s)))
}

impl Reporter for Report<'_> {
    type Encoder = EncoderV1;

    fn before_state(&mut self) -> Option<&mut StateVector> {
        self.full().then_some(&mut self.before)
    }

    fn after_state(&mut self) -> Option<&mut StateVector> {
        self.full().then_some(&mut self.after)
    }

    fn subdocs(&mut self) -> Option<&mut Subdocs> {
        Some(&mut self.subdocs)
    }

    fn committing(&mut self, txn: &Transaction<&Doc>) {
        let mut events = Vec::new();
        let mut deep = Vec::new();
        if !self.watched.is_empty() {
            let mut direct = HashSet::new();
            for (node, keys) in txn.modified() {
                let id = node.id();
                if !self.watched.contains_key(&id) {
                    continue;
                }
                let ev = object();
                set(&ev, "id", &node_id_to_js(&id));
                set(&ev, "keys", &strings(keys.iter().flatten()));
                set(&ev, "children", &JsValue::from_bool(keys.contains(&None)));
                set(&ev, "delta", &delta_to_js(&txn.delta(id.clone(), false)));
                set(&ev, "deltaDeep", &delta_to_js(&txn.delta(id.clone(), true)));
                events.push(ev);
                direct.insert(id);
            }
            let mut seen = HashSet::new();
            for node in txn.changed_parent_types() {
                let id = node.id();
                if !seen.insert(id.clone()) || self.watched.get(&id).is_none_or(|f| f & DEEP == 0) {
                    continue;
                }
                let ev = object();
                set(&ev, "id", &node_id_to_js(&id));
                if !direct.contains(&id) {
                    set(&ev, "deltaDeep", &delta_to_js(&txn.delta(id, true)));
                }
                deep.push(ev);
            }
        }
        set(&self.out, "events", &array(events.into_iter()));
        set(&self.out, "deep", &array(deep.into_iter()));

        if self.full() {
            let mut changed = Vec::new();
            let mut parents: Vec<(NodeID, Vec<JsValue>)> = Vec::new();
            let mut index: HashMap<NodeID, usize> = HashMap::new();
            for (node, keys) in txn.modified() {
                let id = node.id();
                let js_id = node_id_to_js(&id);
                let keys = array(keys.iter().map(str_or_null));
                changed.push(js_sys::Array::of2(&js_id, &keys).into());
                // the node itself and all of its ancestors
                let mut current = Some(id);
                while let Some(id) = current {
                    current = txn.node(id.clone()).and_then(|n| n.parent());
                    let i = *index.entry(id.clone()).or_insert_with(|| {
                        parents.push((id, Vec::new()));
                        parents.len() - 1
                    });
                    parents[i].1.push(js_id.clone());
                }
            }
            let parents = parents.into_iter().map(|(id, nodes)| {
                js_sys::Array::of2(&node_id_to_js(&id), &array(nodes.into_iter())).into()
            });
            set(&self.out, "changed", &array(changed.into_iter()));
            set(&self.out, "parents", &array(parents));
        }
    }

    fn committed(&mut self, txn: &Transaction<&Doc>) {
        let out = &self.out;
        if self.flags & FULL != 0 {
            set(out, "before", &sv_to_js(&self.before));
            set(out, "after", &sv_to_js(&self.after));
        }
        if txn.has_changes() {
            if self.flags & UPDATE != 0 {
                let update = js_sys::Uint8Array::from(txn.encode_update_v1().as_slice());
                set(out, "update", &update);
            }
            if self.flags & UPDATE_V2 != 0 {
                let update = js_sys::Uint8Array::from(txn.encode_update_v2().as_slice());
                set(out, "updateV2", &update);
            }
        }
        let s = &self.subdocs;
        if !(s.added().is_empty() && s.removed().is_empty() && s.loaded().is_empty()) {
            let subdocs = object();
            set(&subdocs, "added", &strings(s.added().iter()));
            set(&subdocs, "removed", &strings(s.removed().iter()));
            set(&subdocs, "loaded", &strings(s.loaded().iter()));
            set(out, "subdocs", &subdocs);
        }
    }
}
