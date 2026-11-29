use serde_json::Value;

// Match the ordinary Axum JSON/Bytes extractor budget. Bulk archive routes keep
// their existing, separately declared transport ceiling.
pub const CONTROL_JSON_MAX_BYTES: usize = 2 * 1024 * 1024;
const MAX_JSON_DEPTH: usize = 128;

/// Bound already-parsed control input before cloning or typed deserialization.
/// The charge is a lower bound on JSON text size (one unit per value and key,
/// plus string bytes), so every body within the existing HTTP limit still fits.
/// Traversal borrows the input and uses only a bounded recursion stack.
pub fn validate_control_json(value: &Value) -> Result<(), String> {
    fn spend(remaining: &mut usize, size: usize) -> Result<(), String> {
        *remaining = remaining
            .checked_sub(size)
            .ok_or_else(|| format!("JSON request budget exceeds {CONTROL_JSON_MAX_BYTES}"))?;
        Ok(())
    }
    fn visit(value: &Value, depth: usize, remaining: &mut usize) -> Result<(), String> {
        if depth > MAX_JSON_DEPTH {
            return Err("JSON request nesting exceeds the decoder limit".into());
        }
        spend(remaining, 1)?;
        match value {
            Value::String(text) => spend(remaining, text.len())?,
            Value::Array(values) => {
                for value in values {
                    visit(value, depth + 1, remaining)?;
                }
            }
            Value::Object(values) => {
                for (key, value) in values {
                    spend(remaining, key.len())?;
                    spend(remaining, 1)?;
                    visit(value, depth + 1, remaining)?;
                }
            }
            _ => {}
        }
        Ok(())
    }
    let mut remaining = CONTROL_JSON_MAX_BYTES;
    visit(value, 0, &mut remaining)
}
