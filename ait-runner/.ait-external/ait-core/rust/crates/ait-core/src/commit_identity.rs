//! Public commit spellings adapt to one unchanged stored/native identity.
use std::borrow::Cow;

fn exact_suffix<'a>(value: &'a str, prefix: &str) -> Option<&'a str> {
    value
        .strip_prefix(prefix)
        .filter(|suffix| suffix.len() == 12 && suffix.bytes().all(|byte| byte.is_ascii_hexdigit()))
}
pub fn native_commit_id(value: &str) -> Result<String, String> {
    if value.starts_with("CMT-") {
        return exact_suffix(value, "CMT-")
            .map(|suffix| format!("SNP-{suffix}"))
            .ok_or_else(|| {
                "Invalid commit ID: CMT- requires exactly 12 hexadecimal digits".into()
            });
    }
    Ok(value.into())
}
pub fn public_commit_id(value: &str) -> Cow<'_, str> {
    exact_suffix(value, "SNP-")
        .map(|suffix| Cow::Owned(format!("CMT-{suffix}")))
        .unwrap_or(Cow::Borrowed(value))
}

pub(crate) fn deserialize_native_commit_id<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> Result<String, D::Error> {
    use serde::Deserialize;
    let value = String::deserialize(deserializer)?;
    native_commit_id(&value).map_err(serde::de::Error::custom)
}
pub(crate) fn serialize_native_commit_id<S: serde::Serializer>(
    value: &str,
    serializer: S,
) -> Result<S::Ok, S::Error> {
    let value = native_commit_id(value).map_err(serde::ser::Error::custom)?;
    serializer.serialize_str(&value)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn public_prefix_is_one_exact_native_identity() {
        let old = "SNP-01ab23CD45ef";
        let current = "CMT-01ab23CD45ef";
        assert_eq!(native_commit_id(current).unwrap(), old);
        assert_eq!(native_commit_id(old).unwrap(), old);
        assert_eq!(public_commit_id(old), current);
        assert_eq!(public_commit_id(current), current);
        for invalid in [
            "CMT-",
            "CMT-01234567890",
            "CMT-0123456789012",
            "CMT-01234567890Z",
        ] {
            assert!(native_commit_id(invalid).is_err());
        }
        assert_eq!(
            public_commit_id("snapshot/CMT-012345678901"),
            "snapshot/CMT-012345678901"
        );
    }
    #[test]
    fn existing_external_lock_is_readable_and_shared_writers_keep_native_spelling() {
        use crate::external::lockfile::{ExternalLockCodec, TomlExternalLockCodec};
        use crate::external::manifest::{ExternalManifestCodec, TomlExternalManifestCodec};
        let prior = include_str!("external/tests/fixtures/direct/ait-external.lock")
            .replace("SNP-DB-DIRECT", "SNP-0123456789AB");
        let current = prior.replace("SNP-0123456789AB", "CMT-0123456789AB");
        let codec = TomlExternalLockCodec;
        let old = codec.parse_lockfile(prior.as_bytes()).unwrap();
        let mut new = codec.parse_lockfile(current.as_bytes()).unwrap();
        assert_eq!(old, new);
        new.nodes[0].snapshot = "CMT-0123456789AB".into();
        let rendered = String::from_utf8(codec.render_lockfile(&new).unwrap()).unwrap();
        assert!(rendered.contains("SNP-0123456789AB"));
        assert!(!rendered.contains("CMT-"));
        assert!(codec
            .parse_lockfile(
                current
                    .replace("CMT-0123456789AB", "CMT-invalid")
                    .as_bytes()
            )
            .is_err());
        let manifest = include_str!("external/tests/fixtures/direct/ait-external.toml")
            .replace("SNP-DB-DIRECT", "CMT-0123456789AB");
        let manifest = TomlExternalManifestCodec
            .parse_manifest(manifest.as_bytes())
            .unwrap();
        assert_eq!(manifest.externals[0].snapshot, "SNP-0123456789AB");
        assert!(String::from_utf8(
            TomlExternalManifestCodec
                .render_manifest(&manifest)
                .unwrap()
        )
        .unwrap()
        .contains("SNP-0123456789AB"));
    }
}
