//! The official per-session instruction entry. No role receipt or model wake.
use super::*;

impl OpenCodeHost {
    pub(super) fn role_instruction(&self, path: &str) -> Result<Option<JsonValue>, SessionError> {
        let value = self
            .service
            .request("GET", path, None)
            .map_err(|error| unknown(format!("OpenCode GET {path} failed: {error:?}")))?;
        let rows = value["data"]
            .as_array()
            .ok_or_else(|| unknown("OpenCode instruction entries are unavailable"))?;
        let mut role = None;
        for row in rows {
            let key = text(row, "key")?;
            if key != "ait-role" {
                continue;
            }
            if role.is_some() {
                return Err(unknown("OpenCode ait-role entry is ambiguous"));
            }
            role = Some(
                row.get("value")
                    .cloned()
                    .ok_or_else(|| unknown("OpenCode ait-role value is unavailable"))?,
            );
        }
        Ok(role)
    }

    pub(crate) fn ensure_role_instructions(
        &self,
        target: &SessionIdentity,
        body: &str,
    ) -> Result<(), SessionError> {
        session_path(&target.session_id)?;
        self.inspect(target)?;
        let path = format!(
            "/api/experimental/session/{}/instructions/entries",
            target.session_id
        );
        let expected = json!(body);
        if self.role_instruction(&path)?.as_ref() == Some(&expected) {
            return Ok(());
        }
        // Validate the original placement again immediately before this write.
        self.inspect(target)?;
        let entry = format!("{path}/ait-role");
        let result = self
            .service
            .response("PUT", &entry, Some(&json!({"value":expected})))
            .and_then(|response| {
                let status = response.status();
                if status == reqwest::StatusCode::NO_CONTENT {
                    return Ok(());
                }
                let (_, value) = Service::json_response(response).map_err(|error| {
                    unknown(format!("OpenCode PUT {entry} HTTP {status}: {error:?}"))
                })?;
                if status.is_server_error() {
                    return Err(unknown(format!(
                        "OpenCode PUT {entry} HTTP {status}: {value}"
                    )));
                }
                Service::require_success(status, value)?;
                Err(unknown(format!(
                    "OpenCode PUT {entry} returned HTTP {status}, expected 204"
                )))
            });
        match result {
            Ok(()) => Ok(()),
            Err(SessionError::Rejected(detail)) => Err(SessionError::Rejected(format!(
                "OpenCode PUT {entry}: {detail}"
            ))),
            Err(error) => {
                // The original key is the reconciliation identity. Never repeat
                // an uncertain PUT or substitute a different native session.
                let observed = self
                    .inspect(target)
                    .and_then(|_| self.role_instruction(&path));
                let detail = match observed {
                    Ok(Some(value)) if value == expected => Ok(()),
                    Ok(Some(_)) => Err("original entry differs".to_string()),
                    Ok(None) => Err("original entry is absent".to_string()),
                    Err(read) => Err(format!("original entry read failed: {read:?}")),
                };
                detail.map_err(|detail| unknown(format!(
                    "OpenCode PUT {entry} was uncertain ({error:?}); {detail}. Role activation remains incomplete; no write was repeated"
                )))
            }
        }
    }
}
