use crate::DocHandle;
use crate::doc::ERR_ATTACHED;
use js_sys::{Array, BigInt, Object, Reflect, Uint8Array};
use std::collections::HashMap;
use std::sync::Arc;
use wasm_bindgen::__rt::WasmPtr;
use wasm_bindgen::convert::RefMutFromWasmAbi;
use wasm_bindgen::{JsCast, JsValue};
use yrs::node::Attrs;
use yrs::{
    Any, AttrOp, ClientID, Delta, ID, In, IndexScope, NodeID, Number, OffsetKind, Op, Options, Out,
    StateVector, StickyIndex,
};

pub type Result<T> = std::result::Result<T, JsValue>;

pub fn err(msg: &str) -> JsValue {
    js_sys::Error::new(msg).into()
}

/// Property of a JS object (`undefined` if missing).
pub fn get(obj: &JsValue, key: &str) -> JsValue {
    Reflect::get(obj, &JsValue::from_str(key)).unwrap_or(JsValue::UNDEFINED)
}

/// Sets a property of a JS object.
pub fn set(obj: &JsValue, key: &str, value: &JsValue) {
    Reflect::set(obj, &JsValue::from_str(key), value).ok();
}

pub fn object() -> JsValue {
    Object::new().into()
}

thread_local! {
    /// `ref` field value marking nested nodes and subdocs (written by both Rust and JS).
    static REF: JsValue = js_sys::Symbol::for_("ywasm.ref").into();
}

fn is_ref(js: &JsValue) -> bool {
    REF.with(|r| get(js, "ref") == *r)
}

fn num(n: impl Into<f64>) -> JsValue {
    JsValue::from_f64(n.into())
}

pub fn array(items: impl Iterator<Item = JsValue>) -> JsValue {
    items.collect::<Array>().into()
}

fn entries(js: &JsValue) -> impl Iterator<Item = (String, JsValue)> {
    Object::entries(js.unchecked_ref()).into_iter().map(|e| {
        let e: Array = e.unchecked_into();
        (e.get(0).as_string().unwrap_or_default(), e.get(1))
    })
}

fn is_plain_object(js: &JsValue) -> bool {
    js.is_object() && !Array::is_array(js) && !js.is_instance_of::<Uint8Array>()
}

pub fn any_from_js(js: &JsValue) -> Result<Any> {
    Ok(if let Some(s) = js.as_string() {
        Any::String(s.into())
    } else if let Some(n) = js.as_f64() {
        Any::Number(Number::try_i64(n))
    } else if let Some(b) = js.as_bool() {
        Any::Bool(b)
    } else if js.is_null() {
        Any::Null
    } else if js.is_undefined() {
        Any::Undefined
    } else if js.is_bigint() {
        let n = i64::try_from(js.clone()).map_err(|_| err("BigInt out of i64 range"))?;
        Any::Number(Number::Int(n))
    } else if let Some(buf) = js.dyn_ref::<Uint8Array>() {
        Any::Buffer(buf.to_vec().into())
    } else if Array::is_array(js) {
        let array: &Array = js.unchecked_ref();
        let items: Result<Vec<_>> = array.iter().map(|v| any_from_js(&v)).collect();
        Any::Array(items?.into())
    } else if js.is_object() {
        let mut map = HashMap::new();
        for (key, value) in entries(js) {
            map.insert(key, any_from_js(&value)?);
        }
        Any::Map(map.into())
    } else {
        return Err(err("value can't be stored in a document"));
    })
}

pub fn any_to_js(any: &Any) -> JsValue {
    match any {
        Any::Null => JsValue::NULL,
        Any::Undefined => JsValue::UNDEFINED,
        Any::Bool(b) => JsValue::from_bool(*b),
        Any::Number(Number::Float(f)) => num(*f),
        Any::Number(Number::Int(i)) if i.unsigned_abs() <= Number::I64_MAX_SAFE_INTEGER as u64 => {
            num(*i as f64)
        }
        Any::Number(Number::Int(i)) => BigInt::from(*i).into(),
        Any::String(s) => JsValue::from_str(s),
        Any::Buffer(buf) => Uint8Array::from(buf.as_ref()).into(),
        Any::Array(items) => array(items.iter().map(any_to_js)),
        Any::Map(map) => {
            let obj = object();
            for (key, value) in map.iter() {
                set(&obj, key, &any_to_js(value));
            }
            obj
        }
    }
}

fn id_from_js(js: &JsValue) -> Option<ID> {
    let client = get(js, "client").as_f64()?;
    let clock = get(js, "clock").as_f64()?;
    Some(ID::new(ClientID::new(client as u64), clock as u32))
}

pub fn id_to_js(id: &ID) -> JsValue {
    let obj = object();
    set(&obj, "client", &num(id.client.get() as f64));
    set(&obj, "clock", &num(id.clock));
    obj
}

/// Parses a node id: a root name or `{client, clock}`.
pub fn node_id_from_js(js: &JsValue) -> Result<NodeID> {
    match js.as_string() {
        Some(name) => Ok(NodeID::Root(name.into())),
        None => id_from_js(js)
            .map(NodeID::from)
            .ok_or_else(|| err("invalid node id")),
    }
}

pub fn node_id_to_js(id: &NodeID) -> JsValue {
    match id {
        NodeID::Root(name) => JsValue::from_str(name),
        NodeID::Nested(id) => id_to_js(id),
    }
}

fn reference(kind: &str) -> JsValue {
    let obj = object();
    set(&obj, "type", &JsValue::from_str(kind));
    REF.with(|r| set(&obj, "ref", r));
    obj
}

/// A value read from a document: nested nodes become `{type:'delta', id, ref, ...delta}`,
/// subdocuments `{type:'doc', guid, ref}`, where `ref` is `Symbol.for('ywasm.ref')`.
pub fn out_to_js(out: &Out) -> JsValue {
    match out {
        Out::Any(any) => any_to_js(any),
        Out::Node(node) => {
            let obj = reference("delta");
            set(&obj, "id", &node_id_to_js(&node.id));
            if let Some(delta) = &node.delta {
                write_delta(&obj, delta);
            }
            obj
        }
        Out::Doc(guid) => {
            let obj = reference("doc");
            set(&obj, "guid", &JsValue::from_str(guid));
            obj
        }
    }
}

/// Op object `{type, [field]: value}`.
fn op(kind: &str, field: &str, value: &JsValue) -> JsValue {
    let obj = object();
    set(&obj, "type", &JsValue::from_str(kind));
    if !field.is_empty() {
        set(&obj, field, value);
    }
    obj
}

fn attrs_to_js(attrs: &Attrs) -> JsValue {
    let obj = object();
    for (key, value) in attrs.iter() {
        set(&obj, key, &any_to_js(value));
    }
    obj
}

/// A delta in lib0 `Delta.toJSON()` shape (without the top-level `type`).
pub fn delta_to_js(delta: &Delta<Out>) -> JsValue {
    let obj = object();
    write_delta(&obj, delta);
    obj
}

fn write_delta(obj: &JsValue, delta: &Delta<Out>) {
    if let Some(name) = &delta.name {
        set(obj, "name", &JsValue::from_str(name));
    }
    if !delta.children.is_empty() {
        let children = delta.children.iter().map(|child| {
            let (js, format) = match child {
                Op::Retain { len, format, .. } => (op("retain", "retain", &num(*len)), format),
                Op::InsertText { text, format, .. } => {
                    (op("insert", "insert", &JsValue::from_str(text)), format)
                }
                Op::Insert { items, format, .. } => (
                    op("insert", "insert", &array(items.iter().map(out_to_js))),
                    format,
                ),
                Op::Remove { len, .. } => (op("delete", "delete", &num(*len)), &None),
                Op::Modify { delta, format, .. } => {
                    (op("modify", "value", &delta_to_js(delta)), format)
                }
            };
            if let Some(format) = format {
                set(&js, "format", &attrs_to_js(format));
            }
            js
        });
        set(obj, "children", &array(children));
    }
    if !delta.attrs.is_empty() {
        let attrs = object();
        for (key, attr) in delta.attrs.iter() {
            let js = match attr {
                AttrOp::Update { value, .. } => op("insert", "value", &out_to_js(value)),
                AttrOp::Remove { .. } => op("delete", "", &JsValue::UNDEFINED),
                AttrOp::Modify { delta, .. } => op("modify", "value", &delta_to_js(delta)),
            };
            set(&attrs, key, &js);
        }
        set(obj, "attrs", &attrs);
    }
}

fn format_from_js(js: &JsValue) -> Result<Option<Box<Attrs>>> {
    let format = get(js, "format");
    if format.is_null() || format.is_undefined() {
        return Ok(None);
    }
    let mut attrs = Attrs::new();
    for (key, value) in entries(&format) {
        attrs.insert(key.into(), any_from_js(&value)?);
    }
    Ok(Some(Box::new(attrs)))
}

fn len_from_js(js: &JsValue) -> Result<u32> {
    match js.as_f64() {
        Some(n) if n >= 0.0 => Ok(n as u32),
        _ => Err(err("invalid delta: length must be a non-negative number")),
    }
}

/// Value of an id slot that was not written.
pub const NO_ID: ID = ID {
    client: ClientID::new(0),
    clock: u32::MAX,
};

/// A value to insert: objects marked with `ref` are nested nodes (`{type:'delta'}`) or
/// subdocuments (`{type:'doc'}`), any other object is a plain value. A node with a `bind` index
/// reports its id into that slot.
fn in_from_js<'a>(
    js: &JsValue,
    parent: *const DocHandle,
    slots: &mut [Option<&'a mut ID>],
) -> Result<In<'a>> {
    if is_plain_object(js) && is_ref(js) {
        return Ok(if get(js, "type").as_string().as_deref() == Some("doc") {
            let ptr = get(js, "handle")
                .as_f64()
                .ok_or_else(|| err("invalid subdocument"))? as usize;
            let mut handle = unsafe { DocHandle::ref_mut_from_abi(WasmPtr::from_usize(ptr)) };
            let doc = match handle.swap(parent) {
                Some(doc) => doc,
                None => return Err(err(ERR_ATTACHED)),
            };
            In::Doc(doc)
        } else {
            let slot = match get(js, "bind").as_f64() {
                Some(i) => Some(
                    (slots.get_mut(i as usize).and_then(Option::take))
                        .ok_or_else(|| err("invalid delta: unknown node slot"))?,
                ),
                None => None,
            };
            In::Node(Box::new(delta_from_js(js, parent, slots)?), slot)
        });
    }
    Ok(In::Any(any_from_js(js)?))
}

/// Parses a delta in lib0 `Delta.toJSON()` shape.
pub fn delta_from_js<'a>(
    js: &JsValue,
    parent: *const DocHandle,
    slots: &mut [Option<&'a mut ID>],
) -> Result<Delta<In<'a>>> {
    if !js.is_object() {
        return Err(err("invalid delta: expected an object"));
    }
    let mut delta = Delta::<In>::default();
    delta.name = get(js, "name").as_string().map(Arc::from);
    let children = get(js, "children");
    if Array::is_array(&children) {
        for child in children.unchecked_ref::<Array>().iter() {
            // lib0 writes deletes without `type`, so ops are told apart by their fields
            let insert = get(&child, "insert");
            let retain = get(&child, "retain");
            let remove = get(&child, "delete");
            let op = if let Some(text) = insert.as_string() {
                Op::InsertText {
                    text,
                    format: format_from_js(&child)?,
                    attribution: None,
                }
            } else if Array::is_array(&insert) {
                let items: Result<Vec<_>> = (insert.unchecked_ref::<Array>().iter())
                    .map(|v| in_from_js(&v, parent, slots))
                    .collect();
                Op::Insert {
                    items: items?,
                    format: format_from_js(&child)?,
                    attribution: None,
                }
            } else if !retain.is_undefined() {
                Op::Retain {
                    len: len_from_js(&retain)?,
                    format: format_from_js(&child)?,
                    attribution: None,
                }
            } else if !remove.is_undefined() {
                Op::Remove {
                    len: len_from_js(&remove)?,
                    prev: None,
                }
            } else if get(&child, "type").as_string().as_deref() == Some("modify") {
                Op::Modify {
                    delta: Box::new(delta_from_js(&get(&child, "value"), parent, slots)?),
                    format: format_from_js(&child)?,
                    attribution: None,
                }
            } else {
                return Err(err("invalid delta: unknown child operation"));
            };
            delta.children.push(op);
        }
    }
    let attrs = get(js, "attrs");
    if attrs.is_object() {
        for (key, op) in entries(&attrs) {
            let attr = match get(&op, "type").as_string().as_deref() {
                Some("insert") => {
                    AttrOp::update(in_from_js(&get(&op, "value"), parent, slots)?, None)
                }
                Some("delete") => AttrOp::remove(None),
                Some("modify") => {
                    AttrOp::modify(delta_from_js(&get(&op, "value"), parent, slots)?)
                }
                _ => return Err(err("invalid delta: unknown attribute operation")),
            };
            delta.attrs.insert(key.into(), attr);
        }
    }
    Ok(delta)
}

/// Parses `Doc` constructor options (yjs names).
pub fn options_from_js(js: &JsValue) -> Options {
    let mut options = Options::default();
    options.offset_kind = OffsetKind::Utf16;
    if let Some(guid) = get(js, "guid").as_string() {
        options.guid = guid.into();
    }
    options.collection_id = get(js, "collectionid").as_string().map(Arc::from);
    options.skip_gc = get(js, "gc").as_bool() == Some(false);
    options.auto_load = get(js, "autoLoad").as_bool() == Some(true);
    options.should_load = get(js, "shouldLoad").as_bool() != Some(false);
    options.cleanup_formatting = get(js, "isSuggestionDoc").as_bool() != Some(true);
    if let Some(client) = get(js, "clientID").as_f64() {
        options.client_id = ClientID::new(client as u64);
    }
    options
}

/// State vector as `[client, clock]` pairs (a `Map` in JS).
pub fn sv_to_js(sv: &StateVector) -> JsValue {
    array(
        sv.iter()
            .map(|(client, clock)| Array::of2(&num(client.get() as f64), &num(*clock)).into()),
    )
}

/// Relative position JSON: `{item|type|tname, assoc}`.
pub fn sticky_to_js(pos: &StickyIndex) -> JsValue {
    let obj = object();
    match pos.scope() {
        IndexScope::Relative(id) => set(&obj, "item", &id_to_js(id)),
        IndexScope::Absolute(NodeID::Nested(id)) => set(&obj, "type", &id_to_js(id)),
        IndexScope::Absolute(NodeID::Root(name)) => set(&obj, "tname", &JsValue::from_str(name)),
    }
    set(&obj, "assoc", &num(pos.assoc as i8));
    obj
}

/// Parses relative position JSON (`item` takes precedence over `tname` and `type`).
pub fn sticky_from_js(js: &JsValue) -> Result<StickyIndex> {
    let assoc = match get(js, "assoc").as_f64() {
        Some(a) if a < 0.0 => yrs::Assoc::Before,
        _ => yrs::Assoc::After,
    };
    let scope = if let Some(id) = id_from_js(&get(js, "item")) {
        IndexScope::Relative(id)
    } else if let Some(name) = get(js, "tname").as_string() {
        IndexScope::Absolute(NodeID::Root(name.into()))
    } else if let Some(id) = id_from_js(&get(js, "type")) {
        IndexScope::Absolute(NodeID::Nested(id))
    } else {
        return Err(err("invalid relative position"));
    };
    Ok(StickyIndex::new(scope, assoc))
}
