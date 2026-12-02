//! Optional role models from the original native project's agent configuration.
use super::*;
use ait_core::json_support::JsonCodec;
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub(crate) struct RoleModel {
    #[serde(rename = "providerID")]
    provider_id: String,
    id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    variant: Option<String>,
}

impl RoleModel {
    fn validate(&self) -> Result<(), SessionError> {
        for value in [&self.provider_id, &self.id]
            .into_iter()
            .chain(self.variant.as_ref())
        {
            if value.is_empty() || value.trim() != value || value.chars().any(char::is_control) {
                return Err(unknown("Configured OpenCode role model is incomplete"));
            }
        }
        Ok(())
    }

    fn matches(&self, info: &JsonValue) -> bool {
        JsonCodec::from_value_deserializable::<Self>(info["model"].clone())
            .ok()
            .as_ref()
            == Some(self)
    }
}

fn scoped(path: &str, root: &Path) -> Result<String, SessionError> {
    let root = root.to_str().ok_or(SessionError::InvalidTarget)?;
    let mut url =
        reqwest::Url::parse("http://native.invalid").map_err(|_| SessionError::InvalidTarget)?;
    url.set_path(path);
    url.query_pairs_mut()
        .append_pair("location[directory]", root);
    Ok(format!(
        "{}?{}",
        url.path(),
        url.query().unwrap_or_default()
    ))
}

fn verify_location(value: &JsonValue, root: &Path) -> Result<(), SessionError> {
    let directory = text(&value["location"], "directory")?;
    let expected = fs::canonicalize(root).map_err(|_| SessionError::IdentityMismatch)?;
    if fs::canonicalize(directory).ok().as_ref() != Some(&expected) {
        return Err(SessionError::IdentityMismatch);
    }
    Ok(())
}

impl OpenCodeHost {
    /// An absent opt-in agent leaves existing provider defaults untouched.
    /// Only its model is used; the session's execution agent is preserved.
    pub(crate) fn configured_role_model(
        &self,
        root: &Path,
        role: u32,
    ) -> Result<Option<RoleModel>, SessionError> {
        let agent = format!("ait-role-{role}");
        let path = scoped(&format!("/api/agent/{agent}"), root)?;
        let (status, response) =
            Service::json_response(self.service.response("GET", &path, None)?)?;
        if status == reqwest::StatusCode::NOT_FOUND {
            return Ok(None);
        }
        let response = Service::require_success(status, response)?;
        verify_location(&response, root)?;
        if response["data"]["id"] != agent {
            return Err(SessionError::IdentityMismatch);
        }
        let Some(value) = response["data"]
            .get("model")
            .filter(|value| !value.is_null())
        else {
            return Ok(None);
        };
        let model: RoleModel = JsonCodec::from_value_deserializable(value.clone())
            .map_err(|_| unknown("Native OpenCode role model has an incompatible shape"))?;
        model.validate()?;

        // A configured agent may otherwise fall back to the native default
        // when its model is unavailable. Pin only an available native Ref.
        let catalog = self
            .service
            .request("GET", &scoped("/api/model", root)?, None)?;
        verify_location(&catalog, root)?;
        let rows = catalog["data"]
            .as_array()
            .ok_or_else(|| unknown("Native OpenCode model catalog is unavailable"))?;
        let mut matching = rows
            .iter()
            .filter(|row| row["providerID"] == model.provider_id && row["id"] == model.id);
        let selected = matching.next().ok_or_else(|| {
            SessionError::Rejected("Configured OpenCode role model is unavailable".into())
        })?;
        if matching.next().is_some() || selected["enabled"] != true {
            return Err(SessionError::Rejected(
                "Configured OpenCode role model is unavailable or ambiguous".into(),
            ));
        }
        if let Some(variant) = &model.variant {
            let count = selected["variants"]
                .as_array()
                .into_iter()
                .flatten()
                .filter(|row| row["id"] == *variant)
                .count();
            if count != 1 {
                return Err(SessionError::Rejected(
                    "Configured OpenCode role model variant is unavailable or ambiguous".into(),
                ));
            }
        }
        Ok(Some(model))
    }

    pub(crate) fn verify_role_model(
        &self,
        id: &str,
        root: &Path,
        model: Option<&RoleModel>,
    ) -> Result<(), SessionError> {
        let Some(model) = model else { return Ok(()) };
        let info = self.session(id, root)?.ok_or(SessionError::InvalidTarget)?;
        if !model.matches(&info) {
            return Err(SessionError::Rejected(
                "Native OpenCode session model differs from its configured role; run the existing role ensure before delivery".into(),
            ));
        }
        Ok(())
    }

    /// Call under the existing role lease after original-session validation.
    pub(crate) fn ensure_role_model(
        &self,
        id: &str,
        root: &Path,
        model: Option<&RoleModel>,
        may_change: bool,
    ) -> Result<(), SessionError> {
        let Some(model) = model else { return Ok(()) };
        let info = self.session(id, root)?.ok_or(SessionError::InvalidTarget)?;
        if model.matches(&info) {
            return Ok(());
        }
        if !may_change {
            return Err(SessionError::Rejected(
                "Original OpenCode role input is pending under another model; preserve its message and session".into(),
            ));
        }
        let target = SessionIdentity {
            host: self.identity(),
            session_id: id.into(),
            cwd: root.to_path_buf(),
        };
        if self.inspect(&target)?.state != SessionState::Idle {
            return Err(SessionError::Rejected(
                "Wait for the original OpenCode session to be idle before selecting its role model"
                    .into(),
            ));
        }
        let result = self.service.request(
            "POST",
            &format!("{}/model", session_path(id)?),
            Some(&json!({"model":model})),
        );
        // An uncertain native update is reconciled on the original session.
        // Never repeat it blindly, create another session or queue the role.
        let observed = self.session(id, root)?.ok_or(SessionError::InvalidTarget)?;
        if model.matches(&observed) {
            return Ok(());
        }
        result?;
        Err(unknown(
            "Native OpenCode role model update is unconfirmed; no role prompt was sent",
        ))
    }
}

#[cfg(test)]
mod tests;
