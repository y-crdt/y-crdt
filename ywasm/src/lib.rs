mod convert;
mod doc;
mod report;
mod undo;

use crate::convert::*;
use crate::doc::ERR_DECODE;
use js_sys::Uint8Array;
use wasm_bindgen::prelude::*;
use yrs::lib0::{Decode, Encode};
use yrs::{ClientID, Snapshot, StateVector, StickyIndex, Update};

pub use doc::DocHandle;
pub use undo::UndoHandle;

fn lib0_err(_: yrs::lib0::Error) -> JsValue {
    err(ERR_DECODE)
}

fn decode_update(update: &[u8], v2: bool) -> Result<Update> {
    if v2 {
        Update::decode_v2(update).map_err(lib0_err)
    } else {
        Update::decode_v1(update).map_err(lib0_err)
    }
}

/// Logs Rust panics with `console.error`.
#[wasm_bindgen(js_name = setPanicHook, skip_typescript)]
pub fn set_panic_hook() {
    #[cfg(feature = "console_error_panic_hook")]
    console_error_panic_hook::set_once();
}

#[wasm_bindgen(js_name = mergeUpdates, skip_typescript)]
pub fn merge_updates(updates: Vec<Uint8Array>, v2: bool) -> Result<Vec<u8>> {
    let updates: Vec<Vec<u8>> = updates.iter().map(Uint8Array::to_vec).collect();
    let merged = if v2 {
        yrs::merge_updates_v2(updates)
    } else {
        yrs::merge_updates_v1(updates)
    };
    merged.map_err(lib0_err)
}

#[wasm_bindgen(js_name = diffUpdate, skip_typescript)]
pub fn diff_update(update: &[u8], sv: &[u8], v2: bool) -> Result<Vec<u8>> {
    if v2 {
        // yrs reads v2 state vectors here, yjs always passes v1 ones
        let sv = StateVector::decode_v1(sv).map_err(lib0_err)?.encode_v2();
        yrs::diff_updates_v2(update, &sv).map_err(lib0_err)
    } else {
        yrs::diff_updates_v1(update, sv).map_err(lib0_err)
    }
}

#[wasm_bindgen(js_name = encodeStateVectorFromUpdate, skip_typescript)]
pub fn encode_state_vector_from_update(update: &[u8], v2: bool) -> Result<Vec<u8>> {
    Ok(decode_update(update, v2)?.state_vector().encode_v1())
}

/// Converts an update between lib0 v1 and v2 encodings.
#[wasm_bindgen(js_name = convertUpdate, skip_typescript)]
pub fn convert_update(update: &[u8], from_v2: bool) -> Result<Vec<u8>> {
    let update = decode_update(update, from_v2)?;
    Ok(if from_v2 {
        update.encode_v1()
    } else {
        update.encode_v2()
    })
}

/// Decodes a state vector into `[client, clock]` pairs.
#[wasm_bindgen(js_name = decodeStateVector, skip_typescript)]
pub fn decode_state_vector(sv: &[u8]) -> Result<JsValue> {
    Ok(sv_to_js(&StateVector::decode_v1(sv).map_err(lib0_err)?))
}

/// Encodes a state vector given as `[client, clock]` pairs.
#[wasm_bindgen(js_name = encodeStateVectorFromPairs, skip_typescript)]
pub fn encode_state_vector_from_pairs(sv: js_sys::Array) -> Vec<u8> {
    let mut state_vector = StateVector::default();
    for pair in sv.iter() {
        let pair: js_sys::Array = pair.unchecked_into();
        let (client, clock) = (pair.get(0).as_f64(), pair.get(1).as_f64());
        state_vector.set_max(
            ClientID::new(client.unwrap_or_default() as u64),
            clock.unwrap_or_default() as u32,
        );
    }
    state_vector.encode_v1()
}

/// Converts a snapshot between lib0 v1 and v2 encodings.
#[wasm_bindgen(js_name = convertSnapshot, skip_typescript)]
pub fn convert_snapshot(snapshot: &[u8], from_v2: bool) -> Result<Vec<u8>> {
    Ok(if from_v2 {
        Snapshot::decode_v2(snapshot).map_err(lib0_err)?.encode_v1()
    } else {
        Snapshot::decode_v1(snapshot).map_err(lib0_err)?.encode_v2()
    })
}

#[wasm_bindgen(js_name = equalSnapshots, skip_typescript)]
pub fn equal_snapshots(a: &[u8], b: &[u8]) -> Result<bool> {
    let a = Snapshot::decode_v1(a).map_err(lib0_err)?;
    let b = Snapshot::decode_v1(b).map_err(lib0_err)?;
    Ok(a == b)
}

/// State vector of a lib0 v1 encoded snapshot as `[client, clock]` pairs.
#[wasm_bindgen(js_name = snapshotStateVector, skip_typescript)]
pub fn snapshot_state_vector(snapshot: &[u8]) -> Result<JsValue> {
    let snapshot = Snapshot::decode_v1(snapshot).map_err(lib0_err)?;
    Ok(sv_to_js(&snapshot.state_map))
}

#[wasm_bindgen(js_name = encodeStickyIndex, skip_typescript)]
pub fn encode_sticky_index(pos: JsValue) -> Result<Vec<u8>> {
    Ok(sticky_from_js(&pos)?.encode_v1())
}

#[wasm_bindgen(js_name = decodeStickyIndex, skip_typescript)]
pub fn decode_sticky_index(bytes: &[u8]) -> Result<JsValue> {
    Ok(sticky_to_js(
        &StickyIndex::decode_v1(bytes).map_err(lib0_err)?,
    ))
}
