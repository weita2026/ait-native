use crate::json_support::JsonValue as Value;

use super::{PlanHttpClientError, PlanHttpClientResult};

pub(super) fn parse_object_payload(payload: Option<Value>) -> PlanHttpClientResult<Value> {
    match payload {
        Some(Value::Object(map)) => Ok(Value::Object(map)),
        Some(_) => Err(PlanHttpClientError::Remote(
            "Rust plan HTTP client expected an object payload.".to_string(),
        )),
        None => Err(PlanHttpClientError::Remote(
            "Rust plan HTTP client expected a non-empty object payload.".to_string(),
        )),
    }
}

pub(super) fn parse_list_payload(payload: Option<Value>) -> PlanHttpClientResult<Vec<Value>> {
    match payload {
        Some(Value::Array(rows)) => Ok(rows),
        Some(_) => Err(PlanHttpClientError::Remote(
            "Rust plan HTTP client expected a list payload.".to_string(),
        )),
        None => Err(PlanHttpClientError::Remote(
            "Rust plan HTTP client expected a non-empty list payload.".to_string(),
        )),
    }
}

pub(super) fn parse_any_payload(payload: Option<Value>) -> PlanHttpClientResult<Value> {
    Ok(payload.unwrap_or(Value::Null))
}
