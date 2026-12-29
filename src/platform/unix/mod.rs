//! What Linux and macOS have in common.

pub mod ico;
pub mod instance;
pub mod launch;
pub mod library;
pub mod script;

/// Apex's own icon: the PNG of 48 pixels in `apex.ico`.
pub static APP_ICON: [u8; 4073] = *include_bytes!("../../../assets/apex.ico")
    .split_at(4569)
    .1
    .first_chunk()
    .unwrap();
