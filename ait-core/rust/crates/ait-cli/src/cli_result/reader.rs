//! Historical readers require the producer contract from the artifact context.
//! Reading a result supplies no operation execution or acceptance authority.
use super::{CliCommandId, CONTRACT_V2};
use ait_core::json_support::JsonValue;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CliResultVersion {
    PreEnvelope,
    V1,
    V2,
}

pub fn read_public_result(
    version: CliResultVersion,
    operation: CliCommandId,
    value: &JsonValue,
) -> Result<&JsonValue, String> {
    if version == CliResultVersion::PreEnvelope {
        if value["contract"]
            .as_str()
            .is_some_and(|contract| contract.starts_with("ait-cli-result/"))
        {
            return Err("An enveloped CLI result cannot be read as a pre-envelope artifact".into());
        }
        return Ok(value);
    }
    let contract = if version == CliResultVersion::V1 {
        "ait-cli-result/v1"
    } else {
        CONTRACT_V2
    };
    if value["contract"].as_str() != Some(contract) {
        return Err(format!(
            "CLI result contract differs from the required {contract}"
        ));
    }
    let canonical = operation.as_str();
    let expected = if version == CliResultVersion::V1 {
        canonical
            .strip_prefix("commit.")
            .map(|suffix| format!("snapshot.{suffix}"))
            .or_else(|| {
                canonical
                    .strip_prefix("branch.")
                    .map(|suffix| format!("line.{suffix}"))
            })
            .unwrap_or_else(|| canonical.into())
    } else {
        canonical.into()
    };
    if value["command"].as_str() != Some(expected.as_str()) {
        return Err("CLI result operation differs from the recorded producer operation".into());
    }
    if !matches!(
        value["outcome"].as_str(),
        Some("ok" | "blocked" | "partial" | "error")
    ) {
        return Err("CLI result has an unsupported outcome".into());
    }
    let data = value
        .get("data")
        .filter(|data| data.is_object())
        .ok_or("CLI result data must be an object")?;
    Ok(data)
}

#[cfg(test)]
mod tests {
    use super::*;
    use ait_core::json_support::json;
    #[test]
    fn legacy_and_versioned_readers_keep_their_original_field_meanings() {
        let legacy =
            json!([{"snapshot_id":"SNP-UNCHANGED","line_id":0,"message":"line and snapshot"}]);
        assert_eq!(
            read_public_result(
                CliResultVersion::PreEnvelope,
                CliCommandId::CommitList,
                &legacy
            )
            .unwrap(),
            &legacy
        );
        let v1 = json!({"contract":"ait-cli-result/v1","command":"snapshot.show","outcome":"ok","data":{"snapshot_id":"SNP-UNCHANGED","line_id":0}});
        let v2 = json!({"contract":CONTRACT_V2,"command":"commit.show","outcome":"ok","data":{"commit_id":"SNP-UNCHANGED","branch_id":0}});
        let old = read_public_result(CliResultVersion::V1, CliCommandId::CommitShow, &v1).unwrap();
        assert_eq!(old["snapshot_id"], "SNP-UNCHANGED");
        assert!(old.get("commit_id").is_none());
        let current =
            read_public_result(CliResultVersion::V2, CliCommandId::CommitShow, &v2).unwrap();
        assert_eq!(current["branch_id"], 0);
        assert!(current.get("snapshot_id").is_none());
        for wrong in [
            &v1,
            &json!({"contract":"ait-cli-result/v99","command":"commit.show","outcome":"ok","data":{}}),
        ] {
            assert!(
                read_public_result(CliResultVersion::V2, CliCommandId::CommitShow, wrong).is_err()
            );
        }
        assert!(
            read_public_result(CliResultVersion::PreEnvelope, CliCommandId::CommitShow, &v2)
                .is_err()
        );
        assert!(read_public_result(CliResultVersion::V2, CliCommandId::CommitCreate, &v2).is_err());
    }
}
