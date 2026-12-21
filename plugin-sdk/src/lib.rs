//! Ferris Forge Wasm ABI v2. Guests have no imports, files or process handles.
//! Each call borrows the input written by the host. Output lives until the next call.
use serde::{Deserialize, Serialize};
use std::cell::RefCell;
use std::collections::BTreeMap;

pub const KEYWORD: u32 = 1;
pub const STRING: u32 = 2;
pub const NUMBER: u32 = 3;
pub const COMMENT: u32 = 4;
pub const FUNCTION: u32 = 5;
pub const DECORATOR: u32 = 6;
pub const SYMBOL: u32 = 7;
pub const BRACKET: u32 = 8; // 8..=13

#[derive(Default, Deserialize, Serialize, Clone)]
#[serde(default)]
pub struct Manifest {
    pub name: String,
    /// File extensions without the dot, or "*" for any document.
    pub extensions: Vec<String>,
    pub language: String,
    pub server: Vec<String>,
    pub workspace: String,
    pub navigation: Vec<[String; 2]>,
    pub server_env: BTreeMap<String, String>,
    pub options: serde_json::Value,
    pub server_paths: BTreeMap<String, String>,
    pub symbols: Vec<String>,
    pub commands: Vec<Vec<String>>,
    /// Each pair is an editor menu label and a stable, plugin-local action ID.
    pub actions: Vec<[String; 2]>,
    pub git: bool,
}

#[derive(Serialize, Deserialize)]
pub struct Document {
    pub id: String,
    pub extension: String,
    pub text: String,
    /// Cursor position in Unicode scalar values, like egui's CCursor.
    pub cursor: usize,
}

#[derive(Serialize, Deserialize, Debug, PartialEq)]
pub enum Action {
    Message(String),
    /// UTF-8 byte offsets and labels in the current document.
    Locations(Vec<(u32, String)>),
    /// The editor previews the proposed text before applying it.
    Replace(String),
}

thread_local! {
    static INPUT: RefCell<Vec<u8>> = const { RefCell::new(Vec::new()) };
    static OUTPUT: RefCell<Vec<u8>> = const { RefCell::new(Vec::new()) };
}

#[doc(hidden)]
pub fn reserve(len: u32) -> u32 {
    INPUT.with_borrow_mut(|buf| {
        buf.resize(len as usize, 0);
        buf.as_mut_ptr() as u32
    })
}

#[doc(hidden)]
pub fn pack(bytes: &[u8]) -> u64 {
    ((bytes.len() as u64) << 32) | (bytes.as_ptr() as u32 as u64)
}

fn respond(write: impl FnOnce(&[u8], &mut Vec<u8>)) -> u64 {
    INPUT.with_borrow(|input| {
        OUTPUT.with_borrow_mut(|out| {
            out.clear();
            write(input, out);
            pack(out)
        })
    })
}

pub type Highlighter = fn(&str, &str, &mut dyn FnMut(usize, usize, u32));

#[doc(hidden)]
pub fn highlight(ext_len: u32, handler: Highlighter) -> u64 {
    respond(|input, out| {
        let text = std::str::from_utf8(input).expect("UTF-8 input");
        let (ext, source) = text.split_at(ext_len as usize);
        handler(ext, source, &mut |start, end, color| {
            for word in [start as u32, end as u32, color] {
                out.extend_from_slice(&word.to_le_bytes());
            }
        });
    })
}

#[doc(hidden)]
pub fn json<I: serde::de::DeserializeOwned, O: Serialize>(handler: fn(I) -> O) -> u64 {
    respond(|input, out| {
        let request = serde_json::from_slice(input).expect("request");
        serde_json::to_writer(out, &handler(request)).expect("response");
    })
}

/// Declare a manifest, optionally followed by a syntax highlighter.
#[macro_export]
macro_rules! export {
    ($json:literal $(, $highlight:path)? $(,)?) => {
        #[no_mangle]
        pub extern "C" fn forge_manifest_v2() -> u64 {
            $crate::pack($json.as_bytes())
        }
        #[no_mangle]
        pub extern "C" fn forge_reserve_v2(len: u32) -> u32 {
            $crate::reserve(len)
        }
        $(
        #[no_mangle]
        pub extern "C" fn forge_highlight_v2(ext_len: u32) -> u64 {
            $crate::highlight(ext_len, $highlight)
        }
        )?
    };
}

/// Export a typed, request/response service for a host-supported extension point.
#[macro_export]
macro_rules! service {
    ($name:ident, $handler:path) => {
        #[no_mangle]
        pub extern "C" fn $name() -> u64 {
            $crate::json($handler)
        }
    };
}

/// Handle the editor actions declared in the manifest.
#[macro_export]
macro_rules! actions {
    ($handler:path) => {
        const _: fn($crate::Document) -> $crate::Action = $handler;
        $crate::service!(forge_action_v2, $handler);
    };
}
