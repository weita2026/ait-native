//! Human Patchset descriptions. Machine history is never a description.
use serde::de::IgnoredAny;
use std::borrow::Cow;

const LEGACY_PREFIXES: [&str; 3] = [
    "ait-local-land-receipt/v1 ",
    "ait-history-promotion/v1 ",
    "ait-history-promotion-stage/v1 ",
];

/// Validate decoded description content without changing its original bytes.
pub fn validate_patchset_summary(summary: &str) -> Result<(), String> {
    if summary.trim().is_empty() || summary.len() > usize::from(u16::MAX) {
        return Err(
            "Patchset summary must contain 1..65535 UTF-8 bytes of description text".into(),
        );
    }
    if LEGACY_PREFIXES
        .iter()
        .any(|prefix| summary.trim_start().starts_with(prefix))
        || serde_json::from_str::<IgnoredAny>(summary).is_ok()
    {
        return Err(
            "Patchset summary must be human description text, not JSON or machine history".into(),
        );
    }
    Ok(())
}

/// Recover only original human text. This read projection never rewrites storage
/// or supplies workflow identity, source membership or governance authority.
pub fn patchset_summary_description(summary: &str) -> Option<Cow<'_, str>> {
    for prefix in LEGACY_PREFIXES {
        if let Some(encoded) = summary.trim_start().strip_prefix(prefix) {
            let envelope: serde_json::Value = serde_json::from_str(encoded).ok()?;
            let description = envelope.get("display_summary")?.as_str()?;
            validate_patchset_summary(description).ok()?;
            return Some(Cow::Owned(description.to_owned()));
        }
    }
    validate_patchset_summary(summary).ok()?;
    Some(Cow::Borrowed(summary))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn descriptions_preserve_utf8_bytes_and_original_whitespace() {
        for summary in [
            "  Keep the original description.\n",
            include_str!("../../tests/fixtures/unicode/description.txt"),
            "Version 1.2",
            "Review {the selected change}.",
            "true story",
            "1 task",
        ] {
            validate_patchset_summary(summary).unwrap();
            assert_eq!(
                patchset_summary_description(summary).as_deref(),
                Some(summary)
            );
        }
        validate_patchset_summary(&"x".repeat(65535)).unwrap();
        assert!(validate_patchset_summary(&"x".repeat(65536)).is_err());
        assert!(validate_patchset_summary(
            &include_str!("../../tests/fixtures/unicode/multibyte-character.txt").repeat(21846)
        )
        .is_err());
        for summary in ["", " \n\t"] {
            assert!(validate_patchset_summary(summary).is_err());
        }
    }

    #[test]
    fn complete_json_and_reserved_machine_forms_are_rejected() {
        for summary in [
            "{}",
            "[1, 2]",
            "123",
            "-1.2e3",
            "true",
            "false",
            "null",
            "\"description\"",
            " \n{\"description\":\"text\"}\t",
        ] {
            assert!(validate_patchset_summary(summary).is_err(), "{summary}");
        }
        for prefix in LEGACY_PREFIXES {
            for suffix in ["{}", "\"text\"", "invalid machine text"] {
                assert!(validate_patchset_summary(&format!("  {prefix}{suffix}")).is_err());
            }
        }
        // Ignoring values also rejects JSON nested beyond Value's normal limit.
        let nested = format!("{}0{}", "[".repeat(256), "]".repeat(256));
        assert!(validate_patchset_summary(&nested).is_err());
    }

    #[test]
    fn legacy_readback_recovers_actual_description_without_machine_fallback() {
        let description = include_str!("../../tests/fixtures/unicode/legacy-description.txt");
        let envelope =
            serde_json::json!({"display_summary":description,"entries":[{"task_id":"RT-0001"}]});
        let summary = format!("ait-history-promotion/v1 {envelope}");
        assert_eq!(
            patchset_summary_description(&summary).as_deref(),
            Some(description)
        );
        for summary in [
            "ait-local-land-receipt/v1 {\"task_id\":\"RT-0001\"}",
            "ait-history-promotion/v1 {\"display_summary\":null}",
            "ait-history-promotion/v1 {\"display_summary\":\"{}\"}",
            "ait-history-promotion-stage/v1 invalid",
            "{\"display_summary\":\"Unrecognized envelope\"}",
        ] {
            assert_eq!(patchset_summary_description(summary), None);
        }
    }
}
