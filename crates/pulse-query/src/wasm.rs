use wasm_bindgen::prelude::*;

use crate::autocomplete::{autocomplete_query_native, SchemaContext};
use crate::analyze_query_native;

#[wasm_bindgen]
pub fn analyze_query(input: &str) -> JsValue {
    let start_ms = js_sys::Date::now();
    let mut output = analyze_query_native(input);
    let elapsed_us = ((js_sys::Date::now() - start_ms).max(0.0) * 1000.0) as u64;
    output.parse_time_us = elapsed_us;
    serde_wasm_bindgen::to_value(&output).unwrap_or(JsValue::NULL)
}

#[wasm_bindgen]
pub fn autocomplete_query(input: &str, cursor_utf16: usize, schema_json: &str) -> JsValue {
    let schema: SchemaContext = serde_json::from_str(schema_json).unwrap_or_default();
    let suggestions = autocomplete_query_native(input, cursor_utf16, &schema);
    serde_wasm_bindgen::to_value(&suggestions).unwrap_or(JsValue::NULL)
}
