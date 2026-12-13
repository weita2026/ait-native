//! Shared private TLS host fixture for the actual repository-shaped SDK entry points.
use ait_core::json_support::{json, JsonValue};
use ait_core::plan_http_client::{
    PlanHttpClientResult, ProjectCredentialProvider, ProjectCredentialScope,
    ProjectCredentialTrustAnchor, ProjectCredentialValue,
};
use std::io::{Read, Write};
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc, Mutex,
};
use std::thread;
use std::time::Duration;

const CERT: &[u8] =
    include_bytes!("../../crates/ait-core/src/plan_http_client/credentials/fixtures/test-cert.der");
const KEY: &[u8] =
    include_bytes!("../../crates/ait-core/src/plan_http_client/credentials/fixtures/test-key.der");
pub const FAKE: &str = "synthetic-sdk-host-credential";

struct Provider(String);
impl ProjectCredentialProvider for Provider {
    fn lookup(
        &self,
        scope: &ProjectCredentialScope,
    ) -> PlanHttpClientResult<Option<ProjectCredentialValue>> {
        Ok((scope.selector() == self.0).then(|| ProjectCredentialValue::new(FAKE.to_owned())))
    }
    fn trusted_root_certificates(
        &self,
        _scope: &ProjectCredentialScope,
    ) -> Vec<ProjectCredentialTrustAnchor> {
        vec![ProjectCredentialTrustAnchor::from_der(CERT).unwrap()]
    }
}

pub struct Fixture {
    pub base: String,
    pub revoked: Arc<AtomicBool>,
    observations: Arc<Mutex<Vec<(String, bool)>>>,
    stop: Arc<AtomicBool>,
    thread: Option<thread::JoinHandle<()>>,
}

impl Fixture {
    pub fn new() -> Self {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        listener.set_nonblocking(true).unwrap();
        let base = format!("https://{}/opaque/sdk/", listener.local_addr().unwrap());
        let config = Arc::new(
            rustls::ServerConfig::builder()
                .with_no_client_auth()
                .with_single_cert(
                    vec![rustls::pki_types::CertificateDer::from(CERT.to_vec())],
                    rustls::pki_types::PrivatePkcs8KeyDer::from(KEY.to_vec()).into(),
                )
                .unwrap(),
        );
        let revoked = Arc::new(AtomicBool::new(false));
        let observations = Arc::new(Mutex::new(Vec::new()));
        let stop = Arc::new(AtomicBool::new(false));
        let (denied, seen, stopping) = (revoked.clone(), observations.clone(), stop.clone());
        let thread = thread::spawn(move || {
            while !stopping.load(Ordering::SeqCst) {
                let (stream, _) = match listener.accept() {
                    Ok(value) => value,
                    Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                        thread::sleep(Duration::from_millis(5));
                        continue;
                    }
                    Err(_) => break,
                };
                stream.set_nonblocking(false).unwrap();
                stream
                    .set_read_timeout(Some(Duration::from_secs(3)))
                    .unwrap();
                stream
                    .set_write_timeout(Some(Duration::from_secs(3)))
                    .unwrap();
                let mut tls = rustls::StreamOwned::new(
                    rustls::ServerConnection::new(config.clone()).unwrap(),
                    stream,
                );
                let mut request = Vec::new();
                let mut byte = [0];
                while !request.ends_with(b"\r\n\r\n") && request.len() < 32_768 {
                    if tls.read_exact(&mut byte).is_err() {
                        break;
                    }
                    request.push(byte[0]);
                }
                let text = String::from_utf8_lossy(&request);
                let first = text.lines().next().unwrap_or("");
                let method = first.split_whitespace().next().unwrap_or("");
                let path = first.split_whitespace().nth(1).unwrap_or("").to_string();
                let mut authorized = false;
                let mut length = 0usize;
                for line in text.lines().skip(1) {
                    if let Some((name, value)) = line.split_once(':') {
                        if name.eq_ignore_ascii_case("authorization") {
                            authorized = value.trim() == format!("Bearer {FAKE}");
                        }
                        if name.eq_ignore_ascii_case("content-length") {
                            length = value.trim().parse().unwrap_or(0);
                        }
                    }
                }
                seen.lock().unwrap().push((path.clone(), authorized));
                let mut body = vec![0; length];
                if tls.read_exact(&mut body).is_err() {
                    continue;
                }
                let (status, response) = if !authorized
                    || !path.starts_with("/opaque/sdk/")
                    || denied.load(Ordering::SeqCst)
                {
                    (
                        401,
                        json!({"detail": if authorized { format!("revoked {FAKE}") } else { "credential required".into() }}),
                    )
                } else if method == "GET" && path == "/opaque/sdk/v1/handshake" {
                    assert!(body.is_empty());
                    (
                        200,
                        json!({"ready":true,"contract_version":"ait.agent_server_protocol.v2",
                            "package_version":"1.2.3","authority_backend":"binary_v0",
                            "repository_identity":"repository_index","operational_capabilities":{
                                "contract":ait_core::server_operational::SERVER_OPERATIONAL_CAPABILITY_CONTRACT}}),
                    )
                } else if method == "POST" && path.ends_with("/v1/native/repository-authorities") {
                    let input: JsonValue = serde_json_from_slice(&body);
                    (
                        200,
                        json!({"contract":"ait.server.repository-registration.v1", "created":true,
                        "actor_key_index":0, "repository":{"repository_index":0,
                        "repository_name":input["repository_name"], "namespace":input["namespace"],
                        "policy_flags":input["policy_flags"], "tombstoned":false}}),
                    )
                } else if method == "GET" && path.ends_with("/sprints") {
                    (200, json!([]))
                } else {
                    (404, json!({"detail":"fixture route not implemented"}))
                };
                let body = response.to_string();
                let _ = write!(tls, "HTTP/1.1 {status} result\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len());
                let _ = tls.flush();
            }
        });
        Self {
            base,
            revoked,
            observations,
            stop,
            thread: Some(thread),
        }
    }

    pub fn provider(&self) -> Arc<dyn ProjectCredentialProvider> {
        Arc::new(Provider(self.base.clone()))
    }
    pub fn observations(&self) -> Vec<(String, bool)> {
        self.observations.lock().unwrap().clone()
    }
}

fn serde_json_from_slice(bytes: &[u8]) -> JsonValue {
    ait_core::json_support::JsonCodec::parse_value_with_error_prefix(
        std::str::from_utf8(bytes).unwrap(),
        "fixture JSON",
    )
    .unwrap()
}

impl Drop for Fixture {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        if let Some(thread) = self.thread.take() {
            thread.join().unwrap();
        }
    }
}

pub fn repository_root() -> (tempfile::TempDir, String) {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("sdk-project");
    std::fs::create_dir(&root).unwrap();
    ait_cli::init_surface::init_repo(&ait_cli::init_surface::InitRequest {
        root: root.clone(),
        name: None,
        default_line: "main".into(),
        policy_profile: "prototype".into(),
        default_author_mode: "ai_only_experimental".into(),
        default_model: None,
        repair_existing: false,
    })
    .unwrap();
    let repo = ait_cli::runtime::RepoRuntime::discover_from_path(&root).unwrap();
    ait_cli::config_surface::config_set(
        &repo,
        &ait_cli::config_surface::ConfigSetRequest {
            user_name: Some("SDK Fixture".into()),
            user_email: Some("sdk-fixture@example.invalid".into()),
            ..Default::default()
        },
    )
    .unwrap();
    (temp, root.to_string_lossy().into_owned())
}
