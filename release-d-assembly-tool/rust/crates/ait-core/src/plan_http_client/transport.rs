use std::collections::BTreeMap;
use std::fmt::{Display, Formatter};
use std::thread;
use std::thread::sleep;
use std::time::Duration;

use crate::json_support::JsonValue as Value;
use reqwest::blocking::{Client, Response};
use reqwest::header::{HeaderMap, HeaderName, HeaderValue, ACCEPT, AUTHORIZATION, CONTENT_TYPE};
use reqwest::{Method, Url};

use super::credentials::{
    current_provider, ProjectCredential, ProjectCredentialProvider, ProjectScope,
};
use crate::json_support::JsonCodec;
use crate::server_operational::RepositoryIndex;

pub use super::transport_ports::{
    close_with_plan_http_client_lifecycle, execute_bytes_with_plan_http_transport,
    execute_json_with_plan_http_transport, inspect_with_plan_http_client_lifecycle,
    PlanHttpBytesRequestSpec, PlanHttpClientLifecycle, PlanHttpRequestSpec, PlanHttpTransport,
};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PlanHttpClientError {
    Invalid(String),
    Remote(String),
    RemoteResponse {
        method: String,
        url: String,
        status: u16,
        detail: String,
    },
    Transport(String),
    Closed(String),
}

impl Display for PlanHttpClientError {
    fn fmt(&self, f: &mut Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Invalid(message)
            | Self::Remote(message)
            | Self::Transport(message)
            | Self::Closed(message) => f.write_str(message),
            Self::RemoteResponse {
                method,
                url,
                status,
                detail,
            } => write!(f, "{method} {url} failed: {status} {detail}"),
        }
    }
}

impl std::error::Error for PlanHttpClientError {}

impl PlanHttpClientError {
    pub fn remote_status(&self) -> Option<u16> {
        match self {
            Self::RemoteResponse { status, .. } => Some(*status),
            _ => None,
        }
    }

    pub fn remote_detail(&self) -> Option<&str> {
        match self {
            Self::RemoteResponse { detail, .. } => Some(detail.as_str()),
            _ => None,
        }
    }

    pub fn is_retryable_busy(&self) -> bool {
        self.remote_status() == Some(503)
            && self
                .remote_detail()
                .is_some_and(|detail| detail.starts_with(RETRYABLE_BUSY_ERROR_PREFIX))
    }

    pub fn is_transport_timeout(&self) -> bool {
        matches!(self, Self::Transport(message) if message.ends_with(" failed: timed out"))
    }
}

const RETRYABLE_BUSY_ERROR_PREFIX: &str = "ait.binary-db.error.v1|retryable_busy|";
pub(super) const RETRYABLE_BUSY_READ_MAX_RETRIES: usize = 120;
const RETRYABLE_BUSY_READ_BACKOFF: Duration = Duration::from_millis(250);

pub type PlanHttpClientResult<T> = Result<T, PlanHttpClientError>;

#[derive(Clone, PartialEq, Eq)]
pub struct PlanHttpClientConfig {
    pub base_url: String,
    /// Repository authority selected by `.ait/config.json` for repository-local
    /// Binary DB routes. This is HTTP routing state, not Plan identity.
    pub repository_index: Option<RepositoryIndex>,
    pub headers: BTreeMap<String, String>,
    pub default_timeout_ms: u64,
    pub retry_attempts: usize,
    pub retry_backoff_ms: u64,
    pub pool_max_idle_per_host: usize,
}

impl std::fmt::Debug for PlanHttpClientConfig {
    fn fmt(&self, f: &mut Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PlanHttpClientConfig")
            .field("base_url", &self.base_url)
            .field("repository_index", &self.repository_index)
            .field("header_names", &self.headers.keys().collect::<Vec<_>>())
            .field("default_timeout_ms", &self.default_timeout_ms)
            .field("retry_attempts", &self.retry_attempts)
            .field("retry_backoff_ms", &self.retry_backoff_ms)
            .field("pool_max_idle_per_host", &self.pool_max_idle_per_host)
            .finish()
    }
}

impl Default for PlanHttpClientConfig {
    fn default() -> Self {
        Self {
            base_url: String::new(),
            repository_index: None,
            headers: BTreeMap::new(),
            default_timeout_ms: 30_000,
            retry_attempts: 0,
            retry_backoff_ms: 0,
            pool_max_idle_per_host: 1,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PlanHttpClientStats {
    pub base_url: String,
    pub default_timeout_ms: u64,
    pub retry_attempts: usize,
    pub retry_backoff_ms: u64,
    pub pool_max_idle_per_host: usize,
    pub request_count: usize,
    pub retry_count: usize,
    pub closed: bool,
}

#[derive(Debug)]
pub struct PlanHttpClientManager {
    pub(crate) config: PlanHttpClientConfig,
    credential: ProjectCredential,
    trusted_roots: Vec<reqwest::Certificate>,
    /// Attribution resolved for one caller operation, never persisted or shared
    /// between Repository authorities.
    pub(crate) actor_context: Option<(RepositoryIndex, u32)>,
    pub(crate) actor_registration: Option<super::actor_registration::RequestActorRegistration>,
    peer_vocabulary: Option<(
        String,
        Option<RepositoryIndex>,
        super::finish_vocabulary::PeerVocabulary,
    )>,
    pub(crate) client: Option<Client>,
    pub(crate) request_count: usize,
    pub(crate) retry_count: usize,
    pub(crate) closed: bool,
}

impl PlanHttpClientManager {
    pub fn new(config: PlanHttpClientConfig) -> PlanHttpClientResult<Self> {
        Self::with_credential_provider(config, current_provider().as_ref())
    }

    pub(super) fn with_credential_provider(
        config: PlanHttpClientConfig,
        provider: &dyn ProjectCredentialProvider,
    ) -> PlanHttpClientResult<Self> {
        let normalized_config = normalize_client_config(config)?;
        let mut credential = ProjectCredential::resolve(&normalized_config, provider)?;
        let trust_scope = ProjectScope::from_base(&normalized_config.base_url, true);
        let trusted_roots = trust_scope
            .as_ref()
            .map(|scope| provider.trusted_root_certificates(scope))
            .unwrap_or_default();
        if let Some(scope) = trust_scope.filter(|_| !trusted_roots.is_empty()) {
            credential.bind_trust_scope(scope);
        }
        let client = build_client(&normalized_config, credential.scope(), &trusted_roots)?;
        Ok(Self {
            config: normalized_config,
            credential,
            trusted_roots,
            actor_context: None,
            actor_registration: None,
            peer_vocabulary: None,
            client: Some(client),
            request_count: 0,
            retry_count: 0,
            closed: false,
        })
    }

    pub fn inspect(&self) -> PlanHttpClientStats {
        PlanHttpClientStats {
            base_url: self.config.base_url.clone(),
            default_timeout_ms: self.config.default_timeout_ms,
            retry_attempts: self.config.retry_attempts,
            retry_backoff_ms: self.config.retry_backoff_ms,
            pool_max_idle_per_host: self.config.pool_max_idle_per_host,
            request_count: self.request_count,
            retry_count: self.retry_count,
            closed: self.closed,
        }
    }

    pub fn close(&mut self) -> PlanHttpClientStats {
        self.client = None;
        self.credential = ProjectCredential::default();
        self.actor_context = None;
        self.actor_registration = None;
        self.peer_vocabulary = None;
        self.closed = true;
        self.inspect()
    }

    pub(super) fn execute_json(
        &mut self,
        spec: PlanHttpRequestSpec,
    ) -> PlanHttpClientResult<Option<Value>> {
        self.preflight_workflow_actor(&spec)?;
        let refreshing_handshake = spec.method == "GET" && spec.path == "/v1/handshake";
        if refreshing_handshake {
            self.peer_vocabulary = None;
        }
        let trusted_handshake = refreshing_handshake
            && join_url(&self.config.base_url, "/v1/handshake")?.as_str() == spec.url;
        let shape = super::vcs_vocabulary::surface(&spec);
        let finish_shape = super::finish_vocabulary::surface(&spec);
        let finish_model = super::finish_vocabulary::read_model(&spec);
        let selected = if shape.is_some() || finish_shape.is_some() {
            Some(self.select_peer_vocabulary(&spec)?)
        } else {
            None
        };
        use super::vcs_vocabulary::Vocabulary;
        let finish_vocabulary = selected.map_or(Vocabulary::Legacy, |peer| peer.finish);
        let package_exchange =
            finish_shape == Some(super::finish_vocabulary::Surface::PackageApply);
        let vcs_vocabulary = selected.map(|peer| {
            if (finish_shape.is_some() || finish_model.is_some()) && !package_exchange {
                peer.finish
            } else {
                peer.vcs
            }
        });
        let finish_canonical = finish_vocabulary == Vocabulary::Canonical
            && vcs_vocabulary == Some(Vocabulary::Canonical);
        let mut spec =
            super::finish_vocabulary::adapt_route(spec, finish_shape, finish_vocabulary)?;
        if finish_model.is_some() && !package_exchange {
            if let Some(body) = spec.body.take() {
                spec.body = Some(super::finish_vocabulary::translate(
                    body,
                    finish_canonical,
                    finish_canonical,
                    false,
                )?);
            }
        }
        let mut spec = match (shape, vcs_vocabulary) {
            (Some(shape), Some(vocabulary)) => {
                super::vcs_vocabulary::adapt_request(spec, shape, vocabulary)?
            }
            _ => spec,
        };
        if super::finish_vocabulary::dedicated(finish_shape, finish_vocabulary) {
            spec.query_pairs.retain(|(key, _)| key != "vocabulary");
            super::vcs_vocabulary::rebuild_url(&mut spec)?;
        }
        let headers = spec.headers.clone();
        let allow_transport_retry = (shape.is_none() && finish_shape.is_none())
            || matches!(spec.method.as_str(), "GET" | "HEAD");
        self.execute_json_inner(spec, allow_transport_retry)
            .and_then(|payload| {
                if let Some(value) = &payload {
                    self.credential.validate_json_response(value, &headers)?;
                }
                if trusted_handshake {
                    self.peer_vocabulary = payload
                        .as_ref()
                        .and_then(|value| {
                            super::finish_vocabulary::PeerVocabulary::from_handshake(value).ok()
                        })
                        .map(|vocabulary| {
                            (
                                self.config.base_url.clone(),
                                self.config.repository_index,
                                vocabulary,
                            )
                        });
                }
                let payload = match (payload, shape, vcs_vocabulary) {
                    (Some(value), Some(shape), Some(vocabulary)) => {
                        super::vcs_vocabulary::native_response(value, shape, vocabulary).map(Some)
                    }
                    (payload, _, _) => Ok(payload),
                }?;
                if let Some(model) = finish_model.filter(|_| !package_exchange) {
                    payload
                        .map(|mut value| {
                            crate::finish_json::project_finish_read_model(
                                &mut value,
                                model,
                                false,
                                finish_canonical,
                            )
                            .map_err(PlanHttpClientError::Invalid)?;
                            super::finish_vocabulary::translate(
                                value,
                                false,
                                false,
                                finish_canonical,
                            )
                        })
                        .transpose()
                } else {
                    Ok(payload)
                }
            })
            .map_err(|error| self.credential.redact_error(error, &headers))
    }

    fn select_peer_vocabulary(
        &mut self,
        spec: &PlanHttpRequestSpec,
    ) -> PlanHttpClientResult<super::finish_vocabulary::PeerVocabulary> {
        let mut expected = join_url(&self.config.base_url, &spec.path)?;
        if !spec.query_pairs.is_empty() {
            let mut pairs = expected.query_pairs_mut();
            for (key, value) in &spec.query_pairs {
                pairs.append_pair(key, value);
            }
        }
        if expected.as_str() != spec.url {
            return Err(PlanHttpClientError::Invalid(
                "VCS request must use the same configured authority as its handshake".into(),
            ));
        }
        let request_repository = spec
            .path
            .strip_prefix("/v1/native/repository-authorities/")
            .and_then(|tail| tail.split('/').next())
            .filter(|value| !value.is_empty())
            .map(|repository| {
                repository
                    .parse::<u32>()
                    .map(RepositoryIndex::new)
                    .map_err(|_| {
                        PlanHttpClientError::Invalid(
                            "VCS request Repository authority must be a numeric index".into(),
                        )
                    })
            })
            .transpose()?;
        if let Some((base_url, repository, vocabulary)) = &self.peer_vocabulary {
            if base_url == &self.config.base_url && repository == &request_repository {
                return Ok(*vocabulary);
            }
        }
        let handshake = self.get_server_handshake()?;
        let vocabulary = super::finish_vocabulary::PeerVocabulary::from_handshake(&handshake)?;
        self.peer_vocabulary = Some((self.config.base_url.clone(), request_repository, vocabulary));
        Ok(vocabulary)
    }

    fn execute_json_inner(
        &mut self,
        mut spec: PlanHttpRequestSpec,
        allow_transport_retry: bool,
    ) -> PlanHttpClientResult<Option<Value>> {
        if self.closed {
            return Err(PlanHttpClientError::Closed(
                "Rust plan HTTP client manager is already closed.".to_string(),
            ));
        }
        require_secure_transport(&spec.url)?;
        let scope =
            self.credential
                .request_scope(&self.config.base_url, &spec.url, &spec.headers)?;
        let authorization = self.credential.header(&spec.headers)?;
        self.attach_workflow_actor(&mut spec)?;
        let scoped = if scope.as_ref() != self.credential.scope() {
            Some(build_client(
                &self.config,
                scope.as_ref(),
                &self.trusted_roots,
            )?)
        } else {
            None
        };
        let Some(client) = scoped.as_ref().or(self.client.as_ref()) else {
            return Err(PlanHttpClientError::Closed(
                "Rust plan HTTP client manager is not available.".to_string(),
            ));
        };
        let mut transport_attempt = 0usize;
        let mut busy_read_retry_count = 0usize;
        loop {
            self.request_count += 1;
            match perform_request(client, &spec, authorization.as_ref()) {
                Ok(response) => match parse_response_payload(&spec.method, &spec.url, response) {
                    Ok(payload) => return Ok(payload),
                    Err(err) => {
                        let Some(delay) =
                            retryable_busy_read_delay(&spec.method, &err, busy_read_retry_count)
                        else {
                            return Err(err);
                        };
                        self.retry_count += 1;
                        busy_read_retry_count += 1;
                        sleep(delay);
                    }
                },
                Err(err)
                    if allow_transport_retry
                        && should_retry_transport_error(&err)
                        && transport_attempt < self.config.retry_attempts =>
                {
                    self.retry_count += 1;
                    transport_attempt += 1;
                    if self.config.retry_backoff_ms > 0 {
                        sleep(Duration::from_millis(self.config.retry_backoff_ms));
                    }
                }
                Err(err) => return Err(map_transport_error(&spec.method, &spec.url, err)),
            }
        }
    }

    /// Startup health intentionally uses HTTP503 while upgrading. Preserve its
    /// progress body without entering the fixed generic busy-read retry loop.
    pub fn get_upgrade_health(
        &mut self,
    ) -> PlanHttpClientResult<crate::workflow_admission::UpgradeHealth> {
        self.get_upgrade_health_inner()
            .map_err(|error| self.credential.redact_error(error, &self.config.headers))
    }

    fn get_upgrade_health_inner(
        &mut self,
    ) -> PlanHttpClientResult<crate::workflow_admission::UpgradeHealth> {
        let spec = super::build_get_server_health_request_spec(&self.config)?;
        if self.closed {
            return Err(PlanHttpClientError::Closed("HTTP client is closed".into()));
        }
        require_secure_transport(&spec.url)?;
        self.credential
            .request_scope(&self.config.base_url, &spec.url, &spec.headers)?;
        let authorization = self.credential.header(&spec.headers)?;
        let client = self
            .client
            .as_ref()
            .ok_or_else(|| PlanHttpClientError::Closed("HTTP client is unavailable".into()))?;
        self.request_count += 1;
        let response = perform_request(client, &spec, authorization.as_ref())
            .map_err(|error| map_transport_error(&spec.method, &spec.url, error))?;
        let status = response.status().as_u16();
        if !matches!(status, 200 | 503) {
            return parse_response_payload(&spec.method, &spec.url, response).and_then(|_| {
                Err(PlanHttpClientError::Remote(
                    "Unexpected health HTTP status".into(),
                ))
            });
        }
        let body = response
            .text()
            .map_err(|error| map_transport_error(&spec.method, &spec.url, error))?;
        let value = JsonCodec::parse_value_with_error_prefix(&body, "Invalid health JSON")
            .map_err(|error| PlanHttpClientError::Remote(error.to_string()))?;
        self.credential
            .validate_json_response(&value, &spec.headers)?;
        let health = crate::workflow_admission::UpgradeHealth::from_value(&value)
            .map_err(PlanHttpClientError::Remote)?;
        if health.ready != (status == 200) {
            return Err(PlanHttpClientError::Remote(
                "Health readiness disagrees with HTTP status".into(),
            ));
        }
        Ok(health)
    }

    pub(super) fn execute_bytes(
        &mut self,
        spec: PlanHttpBytesRequestSpec,
    ) -> PlanHttpClientResult<Vec<u8>> {
        let headers = spec.headers.clone();
        self.execute_bytes_inner(spec)
            .and_then(|payload| {
                self.credential
                    .validate_bytes_response(&payload, &headers)?;
                Ok(payload)
            })
            .map_err(|error| self.credential.redact_error(error, &headers))
    }

    pub(super) fn execute_bytes_json(
        &mut self,
        spec: PlanHttpBytesRequestSpec,
    ) -> PlanHttpClientResult<Option<Value>> {
        let method = spec.method.clone();
        let url = spec.url.clone();
        let headers = spec.headers.clone();
        let bytes = self.execute_bytes(spec)?;
        self.decode_json_bytes_response(&method, &url, &headers, bytes)
    }

    pub(super) fn decode_json_bytes_response(
        &self,
        method: &str,
        url: &str,
        headers: &BTreeMap<String, String>,
        bytes: Vec<u8>,
    ) -> PlanHttpClientResult<Option<Value>> {
        let result = if bytes.is_empty() {
            Ok(None)
        } else {
            JsonCodec::parse_slice_with_error_prefix(
                &bytes,
                &format!("{method} {url} failed: invalid JSON response"),
            )
            .map(Some)
            .map_err(|error| PlanHttpClientError::Remote(error.to_string()))
        };
        result
            .and_then(|payload| {
                if let Some(value) = &payload {
                    self.credential.validate_json_response(value, headers)?;
                }
                Ok(payload)
            })
            .map_err(|error| self.credential.redact_error(error, headers))
    }

    fn execute_bytes_inner(
        &mut self,
        spec: PlanHttpBytesRequestSpec,
    ) -> PlanHttpClientResult<Vec<u8>> {
        if self.closed {
            return Err(PlanHttpClientError::Closed(
                "Rust plan HTTP client manager is already closed.".to_string(),
            ));
        }
        let scope =
            self.credential
                .request_scope(&self.config.base_url, &spec.url, &spec.headers)?;
        let authorization = self.credential.header(&spec.headers)?;
        let scoped = if scope.as_ref() != self.credential.scope() {
            Some(build_client(
                &self.config,
                scope.as_ref(),
                &self.trusted_roots,
            )?)
        } else {
            None
        };
        let Some(client) = scoped.as_ref().or(self.client.as_ref()) else {
            return Err(PlanHttpClientError::Closed(
                "Rust plan HTTP client manager is not available.".to_string(),
            ));
        };
        require_secure_transport(&spec.url)?;
        let mut transport_attempt = 0usize;
        let mut busy_read_retry_count = 0usize;
        loop {
            self.request_count += 1;
            match perform_bytes_request(client, &spec, authorization.as_ref()) {
                Ok(response) => {
                    match parse_bytes_response_payload(&spec.method, &spec.url, response) {
                        Ok(payload) => return Ok(payload),
                        Err(err) => {
                            let Some(delay) = retryable_busy_read_delay(
                                &spec.method,
                                &err,
                                busy_read_retry_count,
                            ) else {
                                return Err(err);
                            };
                            self.retry_count += 1;
                            busy_read_retry_count += 1;
                            sleep(delay);
                        }
                    }
                }
                Err(err)
                    if should_retry_transport_error(&err)
                        && transport_attempt < self.config.retry_attempts =>
                {
                    self.retry_count += 1;
                    transport_attempt += 1;
                    if self.config.retry_backoff_ms > 0 {
                        sleep(Duration::from_millis(self.config.retry_backoff_ms));
                    }
                }
                Err(err) => return Err(map_transport_error(&spec.method, &spec.url, err)),
            }
        }
    }

    pub(crate) fn execute_bytes_bounded(
        &mut self,
        specs: Vec<PlanHttpBytesRequestSpec>,
        max_parallelism: usize,
    ) -> PlanHttpClientResult<Vec<Vec<u8>>> {
        if specs.is_empty() {
            return Ok(Vec::new());
        }
        if self.closed {
            return Err(PlanHttpClientError::Closed(
                "Rust plan HTTP client manager is already closed.".to_string(),
            ));
        }
        let Some(shared_client) = self.client.as_ref().cloned() else {
            return Err(PlanHttpClientError::Closed(
                "Rust plan HTTP client manager is not available.".to_string(),
            ));
        };
        let parallelism = max_parallelism.clamp(1, 16).min(specs.len());
        if parallelism == 1 {
            return specs
                .into_iter()
                .map(|spec| self.execute_bytes(spec))
                .collect();
        }

        let mut output = Vec::with_capacity(specs.len());
        for chunk in specs.chunks(parallelism) {
            let config = self.config.clone();
            let credential = self.credential.clone();
            let trusted_roots = self.trusted_roots.clone();
            let chunk_results = thread::scope(|scope| {
                let handles = chunk
                    .iter()
                    .cloned()
                    .map(|spec| {
                        let client = shared_client.clone();
                        let worker_config = config.clone();
                        let worker_credential = credential.clone();
                        let worker_roots = trusted_roots.clone();
                        scope.spawn(move || {
                            let mut worker = PlanHttpClientManager {
                                config: worker_config,
                                credential: worker_credential,
                                trusted_roots: worker_roots,
                                actor_context: None,
                                actor_registration: None,
                                peer_vocabulary: None,
                                client: Some(client),
                                request_count: 0,
                                retry_count: 0,
                                closed: false,
                            };
                            let result = worker.execute_bytes(spec);
                            (result, worker.request_count, worker.retry_count)
                        })
                    })
                    .collect::<Vec<_>>();
                handles
                    .into_iter()
                    .map(|handle| {
                        handle.join().map_err(|_| {
                            PlanHttpClientError::Transport(
                                "bounded HTTP transfer worker panicked".to_string(),
                            )
                        })
                    })
                    .collect::<PlanHttpClientResult<Vec<_>>>()
            })?;
            let mut first_error = None;
            for (result, request_count, retry_count) in chunk_results {
                self.request_count = self.request_count.saturating_add(request_count);
                self.retry_count = self.retry_count.saturating_add(retry_count);
                match result {
                    Ok(bytes) => output.push(bytes),
                    Err(error) if first_error.is_none() => first_error = Some(error),
                    Err(_) => {}
                }
            }
            if let Some(error) = first_error {
                return Err(error);
            }
        }
        Ok(output)
    }
}

impl PlanHttpClientLifecycle for PlanHttpClientManager {
    type Stats = PlanHttpClientStats;

    fn inspect(&self) -> Self::Stats {
        PlanHttpClientManager::inspect(self)
    }

    fn close(&mut self) -> Self::Stats {
        PlanHttpClientManager::close(self)
    }
}

impl PlanHttpTransport for PlanHttpClientManager {
    type Error = PlanHttpClientError;

    fn execute_json(&mut self, spec: PlanHttpRequestSpec) -> Result<Option<Value>, Self::Error> {
        PlanHttpClientManager::execute_json(self, spec)
    }

    fn execute_bytes(&mut self, spec: PlanHttpBytesRequestSpec) -> Result<Vec<u8>, Self::Error> {
        PlanHttpClientManager::execute_bytes(self, spec)
    }
}

pub(crate) fn build_request_spec(
    config: &PlanHttpClientConfig,
    method: Method,
    path: &str,
    query_pairs: Vec<(String, String)>,
    body: Option<Value>,
) -> PlanHttpClientResult<PlanHttpRequestSpec> {
    let mut url = join_url(&config.base_url, path)?;
    if !query_pairs.is_empty() {
        {
            let mut pairs = url.query_pairs_mut();
            for (key, value) in &query_pairs {
                pairs.append_pair(key, value);
            }
        }
    }
    let mut headers = BTreeMap::new();
    headers.insert("Accept".to_string(), "application/json".to_string());
    for (key, value) in &config.headers {
        headers.insert(key.clone(), value.clone());
    }
    if body.is_some() {
        headers.insert("Content-Type".to_string(), "application/json".to_string());
    }
    Ok(PlanHttpRequestSpec {
        method: method.as_str().to_string(),
        path: path.to_string(),
        url: url.to_string(),
        query_pairs,
        headers,
        body,
        timeout_ms: config.default_timeout_ms,
    })
}

pub(crate) fn build_bytes_request_spec(
    config: &PlanHttpClientConfig,
    method: Method,
    path: &str,
    query_pairs: Vec<(String, String)>,
    body: Option<Vec<u8>>,
    accept: &str,
    content_type: Option<&str>,
) -> PlanHttpClientResult<PlanHttpBytesRequestSpec> {
    let mut url = join_url(&config.base_url, path)?;
    if !query_pairs.is_empty() {
        {
            let mut pairs = url.query_pairs_mut();
            for (key, value) in &query_pairs {
                pairs.append_pair(key, value);
            }
        }
    }
    let mut headers = BTreeMap::new();
    headers.insert("Accept".to_string(), accept.to_string());
    for (key, value) in &config.headers {
        headers.insert(key.clone(), value.clone());
    }
    if body.is_some() {
        if let Some(content_type) = content_type {
            headers.insert("Content-Type".to_string(), content_type.to_string());
        }
    }
    Ok(PlanHttpBytesRequestSpec {
        method: method.as_str().to_string(),
        path: path.to_string(),
        url: url.to_string(),
        query_pairs,
        headers,
        body,
        timeout_ms: config.default_timeout_ms,
    })
}

fn normalize_optional_text(value: Option<&str>) -> Option<String> {
    let text = value?.trim();
    if text.is_empty() {
        None
    } else {
        Some(text.to_string())
    }
}

fn normalize_client_config(
    config: PlanHttpClientConfig,
) -> PlanHttpClientResult<PlanHttpClientConfig> {
    let base_url = normalize_optional_text(Some(config.base_url.as_str())).ok_or_else(|| {
        PlanHttpClientError::Invalid("Plan HTTP base_url must not be empty.".to_string())
    })?;
    if config.pool_max_idle_per_host == 0 {
        return Err(PlanHttpClientError::Invalid(
            "Plan HTTP pool_max_idle_per_host must be >= 1.".to_string(),
        ));
    }
    let base_url = normalize_base_url(&base_url)?;
    let mut normalized_headers = BTreeMap::new();
    for (key, value) in config.headers {
        let Some(key_text) = normalize_optional_text(Some(key.as_str())) else {
            return Err(PlanHttpClientError::Invalid(
                "Plan HTTP header names must be non-empty strings.".to_string(),
            ));
        };
        let Some(value_text) = normalize_optional_text(Some(value.as_str())) else {
            return Err(PlanHttpClientError::Invalid(format!(
                "Plan HTTP header `{key_text}` must carry a non-empty string value."
            )));
        };
        normalized_headers.insert(key_text, value_text);
    }
    Ok(PlanHttpClientConfig {
        base_url,
        headers: normalized_headers,
        ..config
    })
}

fn normalize_base_url(base_url: &str) -> PlanHttpClientResult<String> {
    let mut normalized = base_url.trim().to_string();
    if !normalized.ends_with('/') {
        normalized.push('/');
    }
    require_secure_transport(&normalized)?;
    Ok(normalized)
}

fn require_secure_transport(value: &str) -> PlanHttpClientResult<()> {
    let url = Url::parse(value)
        .map_err(|_| PlanHttpClientError::Invalid("Invalid Plan HTTP URL.".to_string()))?;
    let loopback = url.host_str().is_some_and(|host| {
        host.eq_ignore_ascii_case("localhost")
            || host
                .trim_start_matches('[')
                .trim_end_matches(']')
                .parse::<std::net::IpAddr>()
                .is_ok_and(|address| address.is_loopback())
    });
    if url.host_str().is_some() && (url.scheme() == "https" || (url.scheme() == "http" && loopback))
    {
        return Ok(());
    }
    // Do not include the URL: its path/query may carry session identifiers.
    Err(PlanHttpClientError::Invalid(
        "Plan HTTP requires HTTPS; plaintext HTTP is allowed only for loopback development endpoints."
            .to_string(),
    ))
}

fn build_client(
    config: &PlanHttpClientConfig,
    scope: Option<&ProjectScope>,
    roots: &[reqwest::Certificate],
) -> PlanHttpClientResult<Client> {
    let mut builder = Client::builder();
    for certificate in roots {
        builder = builder.add_root_certificate(certificate.clone());
    }
    build_client_from(config, scope, builder)
}

fn build_client_from(
    config: &PlanHttpClientConfig,
    scope: Option<&ProjectScope>,
    builder: reqwest::blocking::ClientBuilder,
) -> PlanHttpClientResult<Client> {
    let scope = scope.cloned();
    let mut builder = builder
        .pool_max_idle_per_host(config.pool_max_idle_per_host)
        .redirect(reqwest::redirect::Policy::custom(move |attempt| {
            if attempt.previous().len() >= 10 {
                return attempt.error("Plan HTTP redirect limit exceeded");
            }
            if require_secure_transport(attempt.url().as_str()).is_err()
                || (attempt.url().scheme() == "http"
                    && attempt.previous().iter().any(|url| url.scheme() == "https"))
            {
                return attempt.error("Plan HTTP refused an insecure redirect");
            }
            if scope
                .as_ref()
                .is_some_and(|scope| !scope.allows(attempt.url().as_str()))
            {
                return attempt
                    .error("Plan HTTP refused a redirect outside the selected credential project");
            }
            attempt.follow()
        }));
    if config.default_timeout_ms > 0 {
        builder = builder.timeout(Duration::from_millis(config.default_timeout_ms));
    }
    builder.build().map_err(|err| {
        PlanHttpClientError::Transport(format!(
            "Failed to build Rust plan HTTP client for {}: {}",
            config.base_url, err
        ))
    })
}

fn perform_request(
    client: &Client,
    spec: &PlanHttpRequestSpec,
    authorization: Option<&HeaderValue>,
) -> Result<Response, reqwest::Error> {
    let method = Method::from_bytes(spec.method.as_bytes()).unwrap_or(Method::GET);
    let mut request = client.request(method, &spec.url);
    request = request.timeout(Duration::from_millis(spec.timeout_ms));
    let mut header_map = HeaderMap::new();
    for (key, value) in &spec.headers {
        if let (Ok(name), Ok(mut header_value)) = (
            HeaderName::from_bytes(key.as_bytes()),
            HeaderValue::from_str(value),
        ) {
            header_value.set_sensitive(true);
            header_map.insert(name, header_value);
        }
    }
    if !header_map.contains_key(ACCEPT) {
        header_map.insert(ACCEPT, HeaderValue::from_static("application/json"));
    }
    request = request.headers(header_map);
    if let Some(value) = authorization {
        request = request.header(AUTHORIZATION, value.clone());
    }
    if let Some(body) = &spec.body {
        request = request
            .header(CONTENT_TYPE, "application/json")
            .body(body.to_string());
    }
    request.send()
}

fn perform_bytes_request(
    client: &Client,
    spec: &PlanHttpBytesRequestSpec,
    authorization: Option<&HeaderValue>,
) -> Result<Response, reqwest::Error> {
    let method = Method::from_bytes(spec.method.as_bytes()).unwrap_or(Method::GET);
    let mut request = client.request(method, &spec.url);
    request = request.timeout(Duration::from_millis(spec.timeout_ms));
    let mut header_map = HeaderMap::new();
    for (key, value) in &spec.headers {
        if let (Ok(name), Ok(mut header_value)) = (
            HeaderName::from_bytes(key.as_bytes()),
            HeaderValue::from_str(value),
        ) {
            header_value.set_sensitive(true);
            header_map.insert(name, header_value);
        }
    }
    if !header_map.contains_key(ACCEPT) {
        header_map.insert(ACCEPT, HeaderValue::from_static("*/*"));
    }
    request = request.headers(header_map);
    if let Some(value) = authorization {
        request = request.header(AUTHORIZATION, value.clone());
    }
    if let Some(body) = &spec.body {
        request = request.body(body.clone());
    }
    request.send()
}

fn parse_response_payload(
    method: &str,
    url: &str,
    response: Response,
) -> PlanHttpClientResult<Option<Value>> {
    let status = response.status();
    let body_text = response
        .text()
        .map_err(|err| map_transport_error(method, url, err))?;
    if status.is_success() {
        if body_text.trim().is_empty() {
            return Ok(None);
        }
        return JsonCodec::parse_value_with_error_prefix(&body_text, "invalid JSON response")
            .map(Some)
            .map_err(|err| PlanHttpClientError::Remote(format!("{method} {url} failed: {err}")));
    }
    let message = normalize_error_message(&body_text);
    Err(PlanHttpClientError::RemoteResponse {
        method: method.to_string(),
        url: url.to_string(),
        status: status.as_u16(),
        detail: message,
    })
}

fn parse_bytes_response_payload(
    method: &str,
    url: &str,
    response: Response,
) -> PlanHttpClientResult<Vec<u8>> {
    let status = response.status();
    let bytes = response
        .bytes()
        .map_err(|err| map_transport_error(method, url, err))?;
    if status.is_success() {
        return Ok(bytes.to_vec());
    }
    let body_text = String::from_utf8_lossy(&bytes);
    let message = normalize_error_message(&body_text);
    Err(PlanHttpClientError::RemoteResponse {
        method: method.to_string(),
        url: url.to_string(),
        status: status.as_u16(),
        detail: message,
    })
}

fn normalize_error_message(body_text: &str) -> String {
    if body_text.trim().is_empty() {
        return "unknown error".to_string();
    }
    match JsonCodec::parse_value_with_error_prefix(body_text, "invalid JSON error response") {
        Ok(Value::Object(map)) => {
            if let Some(Value::String(detail)) = map.get("detail") {
                return detail.clone();
            }
            if let Some(Value::String(detail)) = map.get("error") {
                return detail.clone();
            }
            Value::Object(map).to_string()
        }
        Ok(other) => other.to_string(),
        Err(_) => body_text.to_string(),
    }
}

fn should_retry_transport_error(err: &reqwest::Error) -> bool {
    err.is_timeout() || err.is_connect() || err.is_request()
}

pub(super) fn retryable_busy_read_delay(
    method: &str,
    err: &PlanHttpClientError,
    retry_count: usize,
) -> Option<Duration> {
    if method.eq_ignore_ascii_case("GET")
        && err.is_retryable_busy()
        && retry_count < RETRYABLE_BUSY_READ_MAX_RETRIES
    {
        Some(RETRYABLE_BUSY_READ_BACKOFF)
    } else {
        None
    }
}

fn map_transport_error(method: &str, url: &str, err: reqwest::Error) -> PlanHttpClientError {
    if err.is_timeout() {
        return PlanHttpClientError::Transport(format!("{method} {url} failed: timed out"));
    }
    PlanHttpClientError::Transport(format!("{method} {url} failed: {err}"))
}

fn join_url(base_url: &str, path: &str) -> PlanHttpClientResult<Url> {
    let parsed_base = Url::parse(base_url).map_err(|err| {
        PlanHttpClientError::Invalid(format!("Invalid plan HTTP base_url `{base_url}`: {err}"))
    })?;
    parsed_base
        .join(path.trim_start_matches('/'))
        .map_err(|err| {
            PlanHttpClientError::Invalid(format!("Invalid plan HTTP path `{path}`: {err}"))
        })
}
