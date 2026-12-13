//! Validate description text without interpreting it as workflow authority.

/// Require the original aggregate description without inventing a fallback.
pub fn require_aggregate_summary(summary: Option<&str>) -> Result<&str, String> {
    let summary = summary.ok_or("AGGREGATE_DESCRIPTION_REQUIRED: supply the original aggregate description before preparing a new publication")?;
    validate_patchset_summary(summary)?;
    Ok(summary)
}

/// Validate the original UTF-8 description without changing its bytes.
pub fn validate_patchset_summary(summary: &str) -> Result<(), String> {
    if summary.trim().is_empty() || summary.len() > usize::from(u16::MAX) {
        return Err(
            "Patchset summary must contain 1..65535 UTF-8 bytes of description text".into(),
        );
    }
    let trimmed = summary.trim();
    if [
        "ait-local-land-receipt/v1 ",
        "ait-history-promotion/v1 ",
        "ait-history-promotion-stage/v1 ",
    ]
    .iter()
    .any(|prefix| trimmed.starts_with(prefix))
        || serde_json::from_str::<serde::de::IgnoredAny>(trimmed).is_ok()
    {
        return Err("Patchset summary requires original description text; JSON values and machine receipt/aggregate summaries are not allowed".into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_complete_json_values_and_internal_receipt_envelopes() {
        for value in [
            "{}",
            "[]",
            "123",
            "-1.2e3",
            "true",
            "false",
            "null",
            "1e400",
            "\u{2003}{}\u{2003}",
            "\"description\"",
            " \n {\"source\":1}\t",
            "ait-local-land-receipt/v1 {}",
            "ait-history-promotion/v1 {}",
            " \nait-history-promotion-stage/v1 {}",
        ] {
            assert!(validate_patchset_summary(value).is_err(), "{value}");
        }
        let deep = format!("{}0{}", "[".repeat(2048), "]".repeat(2048));
        assert!(validate_patchset_summary(&deep).is_err());
    }

    #[test]
    fn preserves_prose_bytes_and_checks_utf8_byte_bounds() {
        for value in [
            " Fix source mapping.\n",
            "123 changes preserve original owners",
            "Review {owner} and [source] references",
            "{not a JSON value}",
            "\"quoted\" description",
            crate::test_text::text("patchset_summary"),
        ] {
            assert!(validate_patchset_summary(value).is_ok(), "{value}");
        }
        assert!(validate_patchset_summary("").is_err());
        assert!(validate_patchset_summary(" \n\t").is_err());
        assert!(validate_patchset_summary(&"x".repeat(65535)).is_ok());
        assert!(validate_patchset_summary(&"x".repeat(65536)).is_err());
        assert!(validate_patchset_summary(
            &crate::test_text::text("han_boundary_character").repeat(21846)
        )
        .is_err());
    }
}
