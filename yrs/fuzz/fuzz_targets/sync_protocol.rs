#![no_main]
//! Processes a stream of y-sync protocol messages (sync steps, updates, awareness, auth)
//! the way a server or a peer would.

use libfuzzer_sys::fuzz_target;
use yrs::lib0::{Cursor, Decode, DecoderV1, Encode};
use yrs::sync::awareness::AwarenessMap;
use yrs::sync::protocol::DefaultProtocol;
use yrs::sync::{Awareness, AwarenessUpdate, MessageReader, Protocol};
use yrs::{Any, ClientID};

fuzz_target!(|data: &[u8]| {
    let doc = yrs_fuzz::load_doc(&yrs_fuzz::seeds().state_v1, false);
    let mut protocol: DefaultProtocol<Any> = DefaultProtocol::new(doc);
    let mut decoder = DecoderV1::new(Cursor::new(data));
    for msg in MessageReader::new(&mut decoder).take(32) {
        let Ok(msg) = msg else { break };
        if let Ok(Some(reply)) = protocol.handle_message(msg) {
            let _ = reply.encode_v1();
        }
        if let Ok(update) = protocol.update() {
            let _ = update.encode_v1();
        }
    }
    yrs_fuzz::exercise(protocol.as_ref());

    if let Ok(update) = AwarenessUpdate::decode_v1(data) {
        let mut awareness: AwarenessMap = AwarenessMap::new();
        let _ = awareness.apply_update(ClientID::new(100), update);
        let _ = awareness.update();
    }
});
