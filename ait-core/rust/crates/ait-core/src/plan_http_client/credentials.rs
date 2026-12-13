//! Project credentials stay outside repository configuration and request specs.
use std::cell::RefCell;
use std::collections::BTreeMap;
use std::fmt;
use std::sync::Arc;

use reqwest::header::HeaderValue;
use reqwest::Url;
use zeroize::Zeroizing;

use super::{PlanHttpClientConfig, PlanHttpClientError, PlanHttpClientResult};
use crate::json_support::JsonValue;

mod host;
pub(super) use host::HostCredentialProvider;

pub(super) const CREDENTIAL_SERVICE: &str = "org.ait.project-credential.v1";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProjectScope {
    base: Url,
}

impl ProjectScope {
    pub(super) fn from_base(value: &str, https_only: bool) -> Option<Self> {
        let mut base = Url::parse(value).ok()?;
        let loopback = base.host_str().is_some_and(|host| {
            host.eq_ignore_ascii_case("localhost")
                || host
                    .trim_matches(['[', ']'])
                    .parse::<std::net::IpAddr>()
                    .is_ok_and(|address| address.is_loopback())
        });
        if base.host_str().is_none()
            || !(base.scheme() == "https" || (!https_only && base.scheme() == "http" && loopback))
            || !base.username().is_empty()
            || base.password().is_some()
            || base.query().is_some()
            || base.fragment().is_some()
            || ambiguous_path(base.path())
        {
            return None;
        }
        if !base.path().ends_with('/') {
            base.set_path(&format!("{}/", base.path()));
        }
        Some(Self { base })
    }

    pub fn selector(&self) -> &str {
        self.base.as_str()
    }

    pub(super) fn allows(&self, target: &str) -> bool {
        let Ok(target) = Url::parse(target) else {
            return false;
        };
        target.origin() == self.base.origin()
            && target.username().is_empty()
            && target.password().is_none()
            && target.fragment().is_none()
            && !ambiguous_path(target.path())
            && (target.path() == self.base.path().trim_end_matches('/')
                || target.path().starts_with(self.base.path()))
    }
}

fn ambiguous_path(path: &str) -> bool {
    let lower = path.to_ascii_lowercase();
    lower.contains("%2f") || lower.contains("%5c") || path.contains('\\')
}

pub type ProjectCredentialValue = Zeroizing<String>;
pub type ProjectCredentialTrustAnchor = reqwest::Certificate;

pub trait ProjectCredentialProvider: Send + Sync {
    fn lookup(&self, scope: &ProjectScope) -> PlanHttpClientResult<Option<ProjectCredentialValue>>;

    /// Additional trust anchors owned by a native host embedding, scoped to this endpoint.
    /// Verification and the project redirect boundary remain enabled.
    fn trusted_root_certificates(
        &self,
        _scope: &ProjectScope,
    ) -> Vec<ProjectCredentialTrustAnchor> {
        Vec::new()
    }
}

thread_local! {
    static HOST_PROVIDER: RefCell<Option<Arc<dyn ProjectCredentialProvider>>> = const { RefCell::new(None) };
}

/// Use an application-owned host facility for clients created by this synchronous
/// operation. This does not change CLI/configuration syntax or process environment.
pub fn with_project_credential_provider<T>(
    provider: Arc<dyn ProjectCredentialProvider>,
    operation: impl FnOnce() -> T,
) -> T {
    struct Restore(Option<Arc<dyn ProjectCredentialProvider>>);
    impl Drop for Restore {
        fn drop(&mut self) {
            HOST_PROVIDER.with_borrow_mut(|value| *value = self.0.take());
        }
    }
    let _restore = Restore(HOST_PROVIDER.with_borrow_mut(|value| value.replace(provider)));
    operation()
}

pub(super) fn current_provider() -> Arc<dyn ProjectCredentialProvider> {
    HOST_PROVIDER
        .with_borrow(|value| value.clone())
        .unwrap_or_else(|| Arc::new(HostCredentialProvider))
}

#[derive(Clone, Default)]
pub(super) struct ProjectCredential {
    scope: Option<ProjectScope>,
    token: Option<Arc<Zeroizing<String>>>,
    explicit: bool,
}

impl fmt::Debug for ProjectCredential {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ProjectCredential")
            .field("scope", &self.scope)
            .field("present", &(self.token.is_some() || self.explicit))
            .finish()
    }
}

impl ProjectCredential {
    pub(super) fn resolve(
        config: &PlanHttpClientConfig,
        provider: &dyn ProjectCredentialProvider,
    ) -> PlanHttpClientResult<Self> {
        let explicit = authorization(&config.headers)?.is_some();
        if explicit {
            return Ok(Self {
                scope: Some(
                    ProjectScope::from_base(&config.base_url, false).ok_or_else(|| {
                        PlanHttpClientError::Invalid(
                            "Authorization requires an unambiguous remote base URL.".into(),
                        )
                    })?,
                ),
                token: None,
                explicit: true,
            });
        }
        let Some(scope) = ProjectScope::from_base(&config.base_url, true) else {
            // Existing unauthenticated private/loopback clients remain usable.
            return Ok(Self::default());
        };
        let Some(token) = provider.lookup(&scope).map_err(|_| {
            PlanHttpClientError::Invalid(
                "The host project credential could not be resolved.".into(),
            )
        })?
        else {
            return Ok(Self::default());
        };
        if token.is_empty()
            || token.len() > 16_384
            || !token.bytes().all(|byte| {
                byte.is_ascii_alphanumeric()
                    || matches!(byte, b'-' | b'.' | b'_' | b'~' | b'+' | b'/' | b'=')
            })
        {
            return Err(PlanHttpClientError::Invalid(
                "The host project credential is not a valid Bearer credential.".into(),
            ));
        }
        Ok(Self {
            scope: Some(scope),
            token: Some(Arc::new(token)),
            explicit: false,
        })
    }

    pub(super) fn scope(&self) -> Option<&ProjectScope> {
        self.scope.as_ref()
    }

    pub(super) fn bind_trust_scope(&mut self, scope: ProjectScope) {
        self.scope = Some(scope);
    }

    pub(super) fn request_scope(
        &self,
        base_url: &str,
        target: &str,
        headers: &BTreeMap<String, String>,
    ) -> PlanHttpClientResult<Option<ProjectScope>> {
        let explicit = authorization(headers)?.is_some();
        let scope = self.scope.clone().or_else(|| {
            explicit
                .then(|| ProjectScope::from_base(base_url, false))
                .flatten()
        });
        if (explicit || self.scope.is_some())
            && scope.as_ref().is_none_or(|scope| !scope.allows(target))
        {
            return Err(PlanHttpClientError::Invalid(
                "Refusing a request outside its selected origin and project.".into(),
            ));
        }
        if scope.is_some() {
            require_matching_host(target, headers)?;
        }
        Ok(scope)
    }

    pub(super) fn validate_json_response(
        &self,
        value: &JsonValue,
        headers: &BTreeMap<String, String>,
    ) -> PlanHttpClientResult<()> {
        if self.token.is_none() && authorization(headers)?.is_none() {
            return Ok(());
        }
        if json_contains(value, &|text| {
            self.contains_credential(text.as_bytes(), headers)
        }) {
            return Err(credential_response_error());
        }
        Ok(())
    }

    pub(super) fn validate_bytes_response(
        &self,
        bytes: &[u8],
        headers: &BTreeMap<String, String>,
    ) -> PlanHttpClientResult<()> {
        if self.contains_credential(bytes, headers) {
            return Err(credential_response_error());
        }
        Ok(())
    }

    fn contains_credential(&self, bytes: &[u8], headers: &BTreeMap<String, String>) -> bool {
        let contains = |secret: &str| {
            !secret.is_empty()
                && bytes
                    .windows(secret.len())
                    .any(|part| part == secret.as_bytes())
        };
        self.token.as_ref().is_some_and(|token| contains(token))
            || headers.iter().any(|(name, value)| {
                name.eq_ignore_ascii_case("authorization")
                    && (contains(value)
                        || value
                            .split_once(' ')
                            .is_some_and(|(_, secret)| contains(secret)))
            })
    }

    pub(super) fn header(
        &self,
        headers: &BTreeMap<String, String>,
    ) -> PlanHttpClientResult<Option<HeaderValue>> {
        if authorization(headers)?.is_some() {
            return Ok(None);
        }
        self.token
            .as_ref()
            .map(|token| {
                let text = Zeroizing::new(format!("Bearer {}", token.as_str()));
                let mut value = HeaderValue::from_str(&text).map_err(|_| {
                    PlanHttpClientError::Invalid(
                        "The host project credential cannot be sent as a header.".into(),
                    )
                })?;
                value.set_sensitive(true);
                Ok(value)
            })
            .transpose()
    }

    pub(super) fn redact_error(
        &self,
        error: PlanHttpClientError,
        headers: &BTreeMap<String, String>,
    ) -> PlanHttpClientError {
        let redact = |mut text: String| {
            if let Some(token) = &self.token {
                text = text.replace(token.as_str(), "[REDACTED]");
            }
            for (name, value) in headers {
                if name.eq_ignore_ascii_case("authorization") {
                    text = text.replace(value, "[REDACTED]");
                    if let Some((_, secret)) = value.split_once(' ') {
                        if !secret.is_empty() {
                            text = text.replace(secret, "[REDACTED]");
                        }
                    }
                }
            }
            text
        };
        match error {
            PlanHttpClientError::Invalid(text) => PlanHttpClientError::Invalid(redact(text)),
            PlanHttpClientError::Remote(text) => PlanHttpClientError::Remote(redact(text)),
            PlanHttpClientError::Transport(text) => PlanHttpClientError::Transport(redact(text)),
            PlanHttpClientError::Closed(text) => PlanHttpClientError::Closed(redact(text)),
            PlanHttpClientError::RemoteResponse {
                method,
                url,
                status,
                detail,
            } => PlanHttpClientError::RemoteResponse {
                method,
                url: redact(url),
                status,
                detail: redact(detail),
            },
        }
    }
}

fn credential_response_error() -> PlanHttpClientError {
    PlanHttpClientError::Remote(
        "Remote response contained a protected credential and was rejected.".into(),
    )
}

fn json_contains(value: &JsonValue, contains: &impl Fn(&str) -> bool) -> bool {
    match value {
        JsonValue::String(text) => contains(text),
        JsonValue::Array(values) => values.iter().any(|value| json_contains(value, contains)),
        JsonValue::Object(values) => values
            .iter()
            .any(|(key, value)| contains(key) || json_contains(value, contains)),
        scalar => contains(&scalar.to_string()),
    }
}

fn require_matching_host(
    target: &str,
    headers: &BTreeMap<String, String>,
) -> PlanHttpClientResult<()> {
    let mut hosts = headers
        .iter()
        .filter(|(name, _)| name.eq_ignore_ascii_case("host"));
    let Some((_, host)) = hosts.next() else {
        return Ok(());
    };
    let url = Url::parse(target)
        .map_err(|_| PlanHttpClientError::Invalid("Invalid request URL.".into()))?;
    let hostname = url.host_str().unwrap_or_default();
    let authority = match url.port() {
        Some(port) => format!("{hostname}:{port}"),
        None => hostname.to_owned(),
    };
    let matches = host.eq_ignore_ascii_case(&authority)
        || (url.port().is_none()
            && url
                .port_or_known_default()
                .is_some_and(|port| host.eq_ignore_ascii_case(&format!("{hostname}:{port}"))));
    if hosts.next().is_some() || !matches {
        return Err(PlanHttpClientError::Invalid(
            "Host header must match the selected request authority.".into(),
        ));
    }
    Ok(())
}

fn authorization(headers: &BTreeMap<String, String>) -> PlanHttpClientResult<Option<&str>> {
    let mut values = headers
        .iter()
        .filter(|(name, _)| name.eq_ignore_ascii_case("authorization"));
    let value = values.next().map(|(_, value)| value.as_str());
    if values.next().is_some() {
        return Err(PlanHttpClientError::Invalid(
            "Conflicting Authorization header names are not supported.".into(),
        ));
    }
    if value.is_some_and(|value| value.trim().is_empty() || HeaderValue::from_str(value).is_err()) {
        return Err(PlanHttpClientError::Invalid(
            "Authorization is not a valid HTTP header value.".into(),
        ));
    }
    Ok(value)
}

#[cfg(test)]
mod tests;
