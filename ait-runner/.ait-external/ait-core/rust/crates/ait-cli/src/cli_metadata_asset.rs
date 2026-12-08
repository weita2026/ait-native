//! The inventory is bound to each executable's existing component checksum.
use ait_core::json_support::{JsonCodec, JsonValue};
use sha2::{Digest, Sha256};

pub const METADATA_BEGIN: &[u8] = b"AIT_CLI_METADATA_V1_BEGIN\0";
pub const METADATA_END: &[u8] = b"\0AIT_CLI_METADATA_V1_END";
pub(crate) const CARGO_PKG_VERSION_PLACEHOLDER: &str = "$CARGO_PKG_VERSION";

static EMBEDDED_METADATA: &str = concat!(
    "AIT_CLI_METADATA_V1_BEGIN\0",
    include_str!("../tests/fixtures/language_cli_inventory.json"),
    "\0AIT_CLI_METADATA_V1_END",
);

pub fn embedded_metadata_bytes() -> &'static [u8] {
    &EMBEDDED_METADATA.as_bytes()
        [METADATA_BEGIN.len()..EMBEDDED_METADATA.len() - METADATA_END.len()]
}

fn validate(bytes: &[u8]) -> Result<JsonValue, String> {
    let value = JsonCodec::parse_slice_with_error_prefix(bytes, "CLI metadata")?;
    if value["schema"] != "ait.language-cli-inventory/v1"
        || value["result_contract"] != crate::cli_result::RESULT_CONTRACT
        || value["source_path"] != "rust/crates/ait-cli/src/main_app/cli_args.rs"
        || !value["commands"].is_array()
        || !value["controls"]["help"].is_object()
        || !value["controls"]["version"].is_object()
        || !value["controls"]["usage"].is_object()
        || !value["source_sha256"].as_str().is_some_and(|hash| {
            hash.len() == 64
                && hash
                    .bytes()
                    .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
        })
    {
        return Err("CLI metadata does not satisfy the native inventory contract.".into());
    }
    Ok(value)
}

pub(crate) fn resolve_version_placeholder(inventory: &mut JsonValue) {
    if let Some(version) = inventory
        .get_mut("controls")
        .and_then(|controls| controls.get_mut("version"))
        .and_then(|control| control.get_mut("result"))
        .and_then(|result| result.get_mut("data"))
        .and_then(|data| data.get_mut("version"))
    {
        if version.as_str() == Some(CARGO_PKG_VERSION_PLACEHOLDER) {
            *version = ait_core::json_support::json!(env!("CARGO_PKG_VERSION"));
        }
    }
}

pub fn packaged_inventory() -> Result<JsonValue, String> {
    packaged_inventory_ref().cloned()
}

pub(crate) fn packaged_inventory_ref() -> Result<&'static JsonValue, String> {
    static INVENTORY: std::sync::OnceLock<Result<JsonValue, String>> = std::sync::OnceLock::new();
    INVENTORY
        .get_or_init(|| {
            let mut value = validate(embedded_metadata_bytes())?;
            let expected = format!(
                "{:x}",
                Sha256::digest(include_bytes!("main_app/cli_args.rs"))
            );
            if value["source_sha256"] != expected {
                return Err(
                    "Packaged CLI metadata differs from the executable's parser source.".into(),
                );
            }
            resolve_version_placeholder(&mut value);
            Ok(value)
        })
        .as_ref()
        .map_err(Clone::clone)
}

/// Extract only valid framed inventory bytes from a receipt-verified binary.
/// Equal duplicate copies are harmless; conflicting inventories fail closed.
pub fn extract_embedded_metadata(binary: &[u8]) -> Result<&[u8], String> {
    let mut selected: Option<&[u8]> = None;
    for start in 0..binary.len().saturating_sub(METADATA_BEGIN.len()) {
        if !binary[start..].starts_with(METADATA_BEGIN) {
            continue;
        }
        let rest = &binary[start + METADATA_BEGIN.len()..];
        let Some(end) = rest
            .windows(METADATA_END.len())
            .position(|window| window == METADATA_END)
        else {
            continue;
        };
        let candidate = &rest[..end];
        if validate(candidate).is_err() {
            continue;
        }
        if selected.is_some_and(|bytes| bytes != candidate) {
            return Err("The selected executable contains conflicting CLI metadata assets.".into());
        }
        selected = Some(candidate);
    }
    selected.ok_or_else(|| {
        "The selected executable contains no valid ait-cli-metadata/v1 asset.".into()
    })
}

pub fn validate_sidecar(binary: &[u8], sidecar: &[u8]) -> Result<(), String> {
    if extract_embedded_metadata(binary)? != sidecar {
        return Err(
            "CLI metadata sidecar differs from the selected executable's embedded asset.".into(),
        );
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn receipt_bound_asset_rejects_mismatches_and_accepts_identical_copies() {
        let binary = EMBEDDED_METADATA.as_bytes();
        validate_sidecar(binary, embedded_metadata_bytes()).unwrap();
        assert!(validate_sidecar(binary, b"{}").is_err());
        let mut duplicate = binary.to_vec();
        duplicate.extend_from_slice(binary);
        assert_eq!(
            extract_embedded_metadata(&duplicate).unwrap(),
            embedded_metadata_bytes()
        );
        assert!(extract_embedded_metadata(b"old binary without metadata").is_err());
        assert!(extract_embedded_metadata(METADATA_BEGIN).is_err());
    }
}
