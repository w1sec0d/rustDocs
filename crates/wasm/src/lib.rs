//! Browser bindings for the RustDocs CRDT. Ops, patches and versions cross the
//! boundary as JSON strings; positions count Unicode scalar values.

use rustdocs_crdt::{Doc, Op, Version};
use wasm_bindgen::prelude::*;

fn js_err(e: impl std::fmt::Display) -> JsError {
    JsError::new(&e.to_string())
}

#[wasm_bindgen]
pub struct WasmDoc {
    doc: Doc,
}

#[wasm_bindgen]
impl WasmDoc {
    /// `client` must be a unique integer below 2^53.
    #[wasm_bindgen(constructor)]
    pub fn new(client: f64) -> WasmDoc {
        WasmDoc { doc: Doc::new(client as u64) }
    }

    pub fn text(&self) -> String {
        self.doc.text()
    }

    pub fn len(&self) -> usize {
        self.doc.len()
    }

    /// Local insert; returns the new ops as JSON.
    pub fn insert(&mut self, pos: usize, text: &str) -> String {
        serde_json::to_string(&self.doc.insert(pos, text)).unwrap()
    }

    /// Local delete; returns the new ops as JSON.
    pub fn delete(&mut self, pos: usize, len: usize) -> String {
        serde_json::to_string(&self.doc.delete(pos, len)).unwrap()
    }

    /// Apply remote ops (JSON array); returns visible patches as JSON.
    pub fn apply_remote(&mut self, ops_json: &str) -> Result<String, JsError> {
        let ops: Vec<Op> = serde_json::from_str(ops_json).map_err(js_err)?;
        Ok(serde_json::to_string(&self.doc.apply_all(ops)).unwrap())
    }

    pub fn version(&self) -> String {
        serde_json::to_string(self.doc.version()).unwrap()
    }

    pub fn ops_since(&self, version_json: &str) -> Result<String, JsError> {
        let v: Version = serde_json::from_str(version_json).map_err(js_err)?;
        Ok(serde_json::to_string(&self.doc.ops_since(&v)).unwrap())
    }
}
