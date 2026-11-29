//! Shared metadata and retirement contract for the language frontends.
use ait_core::json_support::{json, JsonValue};

pub const LANGUAGE_BINDING_CONTRACT: &str = "ait.language.binding.v1";
pub const CHAT_INTEGRATIONS_RETIRED_MESSAGE: &str = "Chat integrations are retired in AIT 1.2.0";

pub fn language_binding_info_json() -> JsonValue {
    json!({
        "contract": LANGUAGE_BINDING_CONTRACT,
        "version": env!("CARGO_PKG_VERSION"),
        "runtime_authority": "rust",
        "python_binding": "pyo3",
        "node_binding": "napi",
        "process_transport_allowed": false,
        "supported_surfaces": ["ait-core"],
    })
}
