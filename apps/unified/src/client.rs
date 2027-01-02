//! Isolated PhiLive Client (PLC) runtime — does not start any Studio server/bus/compositor.

pub fn launch() {
    if let Ok(raw) = zstd::stream::decode_all(crate::EMBEDDED_ASSETS_ZST) {
        prpr::embedded_assets::register_embedded_pack(raw);
    }
    philive::quad_main();
}
