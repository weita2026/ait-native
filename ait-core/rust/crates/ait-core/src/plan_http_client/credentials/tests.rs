use super::*;
use crate::json_support::{json, JsonValue};
use crate::plan_http_client::transport::build_request_spec;
use crate::plan_http_client::{PlanHttpBytesRequestSpec, PlanHttpClientManager};
use reqwest::Method;
use std::io::{Read, Write};
use std::net::TcpListener;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Mutex;
use std::thread;
use std::time::Duration;

const CERT: &[u8] = include_bytes!("fixtures/test-cert.der");
const KEY: &[u8] = include_bytes!("fixtures/test-key.der");
const FAKE: &str = "synthetic-project-token-for-local-tests";

struct FakeProvider {
    selector: String,
    token: Zeroizing<String>,
    calls: AtomicUsize,
}

impl ProjectCredentialProvider for FakeProvider {
    fn lookup(&self, scope: &ProjectScope) -> PlanHttpClientResult<Option<Zeroizing<String>>> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        Ok((scope.selector() == self.selector).then(|| self.token.clone()))
    }

    fn trusted_root_certificates(&self, _scope: &ProjectScope) -> Vec<reqwest::Certificate> {
        vec![reqwest::Certificate::from_der(CERT).unwrap()]
    }
}

#[derive(Clone)]
struct Observation {
    path: String,
    authorized: bool,
    actor: bool,
}

struct Service {
    base: String,
    observations: Arc<Mutex<Vec<Observation>>>,
    revoked: Arc<AtomicBool>,
    allow_anonymous: Arc<AtomicBool>,
    connections: Arc<AtomicUsize>,
    successful_body: Arc<Mutex<Option<String>>>,
    foreign: Arc<Mutex<String>>,
    stop: Arc<AtomicBool>,
    thread: Option<thread::JoinHandle<()>>,
}

impl Service {
    fn new() -> Self {
        let socket = TcpListener::bind("127.0.0.1:0").unwrap();
        socket.set_nonblocking(true).unwrap();
        let address = socket.local_addr().unwrap();
        let base = format!("https://{address}/opaque/a/");
        let cert = rustls::pki_types::CertificateDer::from(CERT.to_vec());
        let key = rustls::pki_types::PrivatePkcs8KeyDer::from(KEY.to_vec());
        let config = Arc::new(
            rustls::ServerConfig::builder()
                .with_no_client_auth()
                .with_single_cert(vec![cert], key.into())
                .unwrap(),
        );
        let observations = Arc::new(Mutex::new(Vec::new()));
        let revoked = Arc::new(AtomicBool::new(false));
        let allow_anonymous = Arc::new(AtomicBool::new(false));
        let connections = Arc::new(AtomicUsize::new(0));
        let successful_body = Arc::new(Mutex::new(None::<String>));
        let foreign = Arc::new(Mutex::new(String::new()));
        let stop = Arc::new(AtomicBool::new(false));
        let (seen, denied, redirect, stopping) = (
            observations.clone(),
            revoked.clone(),
            foreign.clone(),
            stop.clone(),
        );
        let (anonymous, accepted) = (allow_anonymous.clone(), connections.clone());
        let reply = successful_body.clone();
        let thread = thread::spawn(move || {
            while !stopping.load(Ordering::SeqCst) {
                let (stream, _) = match socket.accept() {
                    Ok(value) => value,
                    Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                        thread::sleep(Duration::from_millis(5));
                        continue;
                    }
                    Err(_) => break,
                };
                if stopping.load(Ordering::SeqCst) {
                    break;
                }
                accepted.fetch_add(1, Ordering::SeqCst);
                stream.set_nonblocking(false).unwrap();
                stream
                    .set_read_timeout(Some(Duration::from_secs(3)))
                    .unwrap();
                stream
                    .set_write_timeout(Some(Duration::from_secs(3)))
                    .unwrap();
                let session = rustls::ServerConnection::new(config.clone()).unwrap();
                let mut tls = rustls::StreamOwned::new(session, stream);
                let mut request = Vec::new();
                let mut byte = [0];
                while !request.ends_with(b"\r\n\r\n") && request.len() < 32_768 {
                    if tls.read_exact(&mut byte).is_err() {
                        break;
                    }
                    request.push(byte[0]);
                }
                let text = String::from_utf8_lossy(&request);
                let path = text
                    .lines()
                    .next()
                    .and_then(|line| line.split_whitespace().nth(1))
                    .unwrap_or("")
                    .to_owned();
                let mut body_len = 0;
                let mut has_credential = false;
                let mut actor = false;
                for line in text.lines().skip(1) {
                    if let Some((name, value)) = line.split_once(':') {
                        if name.eq_ignore_ascii_case("authorization") {
                            has_credential = value.trim() == format!("Bearer {FAKE}");
                        }
                        if name.eq_ignore_ascii_case("x-ait-actor") {
                            actor = true;
                        }
                        if name.eq_ignore_ascii_case("content-length") {
                            body_len = value.trim().parse().unwrap_or(0);
                        }
                    }
                }
                let _ = std::io::copy(&mut (&mut tls).take(body_len), &mut std::io::sink());
                let authorized = has_credential
                    && path.starts_with("/opaque/a/")
                    && !denied.load(Ordering::SeqCst);
                seen.lock().unwrap().push(Observation {
                    path: path.clone(),
                    authorized,
                    actor,
                });
                let allowed = authorized || anonymous.load(Ordering::SeqCst);
                let (status, location, body) = if !allowed || path.ends_with("/revoked") {
                    (
                        401,
                        None,
                        json!({"detail":if has_credential {format!("revoked {FAKE}")} else {"credential required".into()}}).to_string(),
                    )
                } else if path.ends_with("/redirect-in") {
                    (302, Some("/opaque/a/echo".into()), String::new())
                } else if path.ends_with("/redirect-out") {
                    (302, Some("/opaque/b/echo".into()), String::new())
                } else if path.ends_with("/redirect-origin") {
                    (302, Some(redirect.lock().unwrap().clone()), String::new())
                } else if let Some(body) = reply.lock().unwrap().clone() {
                    (200, None, body)
                } else if path.ends_with("/credential-result") || path.contains("PR-CREDENTIAL") {
                    (
                        200,
                        None,
                        json!({"plan_id":"PR-CREDENTIAL", "nested":[{"title":FAKE}]}).to_string(),
                    )
                } else {
                    (200, None, "{}".into())
                };
                let location = location
                    .map(|value| format!("Location: {value}\r\n"))
                    .unwrap_or_default();
                let response = format!("HTTP/1.1 {status} result\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n{location}\r\n{body}", body.len());
                let _ = tls.write_all(response.as_bytes());
                let _ = tls.flush();
            }
        });
        Self {
            base,
            observations,
            revoked,
            allow_anonymous,
            connections,
            successful_body,
            foreign,
            stop,
            thread: Some(thread),
        }
    }

    fn client(&self) -> PlanHttpClientManager {
        client(&self.base, &self.base)
    }
}

impl Drop for Service {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        if let Some(thread) = self.thread.take() {
            thread.join().unwrap();
        }
    }
}

fn client(base: &str, selected: &str) -> PlanHttpClientManager {
    client_with_token(base, selected, FAKE)
}

fn client_with_token(base: &str, selected: &str, token: &str) -> PlanHttpClientManager {
    let provider = FakeProvider {
        selector: selected.into(),
        token: Zeroizing::new(token.into()),
        calls: AtomicUsize::new(0),
    };
    let config = PlanHttpClientConfig {
        base_url: base.into(),
        default_timeout_ms: 2_000,
        headers: BTreeMap::from([("X-AIT-Actor".into(), "test attribution".into())]),
        ..Default::default()
    };
    PlanHttpClientManager::with_credential_provider(config, &provider).unwrap()
}

fn get(client: &mut PlanHttpClientManager, path: &str) -> PlanHttpClientResult<Option<JsonValue>> {
    let spec = build_request_spec(&client.config, Method::GET, path, vec![], None).unwrap();
    client.execute_json(spec)
}

#[test]
fn selects_exact_https_project_before_host_lookup() {
    let provider = FakeProvider {
        selector: "https://example.test/opaque/a/".into(),
        token: Zeroizing::new(FAKE.into()),
        calls: AtomicUsize::new(0),
    };
    let config = |base: &str| PlanHttpClientConfig {
        base_url: base.into(),
        ..Default::default()
    };
    let selected =
        ProjectCredential::resolve(&config("https://EXAMPLE.test:443/opaque/a"), &provider)
            .unwrap();
    assert!(selected.header(&BTreeMap::new()).unwrap().is_some());
    assert!(
        ProjectCredential::resolve(&config("https://example.test/opaque/b/"), &provider)
            .unwrap()
            .scope()
            .is_none()
    );
    assert_eq!(provider.calls.load(Ordering::SeqCst), 2);
    for value in [
        "http://127.0.0.1/a",
        "https://example.test/a?x=1",
        "https://example.test/a#x",
        "https://user@example.test/a",
        "https://example.test/a%2fb/",
    ] {
        assert!(ProjectCredential::resolve(&config(value), &provider)
            .unwrap()
            .scope()
            .is_none());
    }
    assert_eq!(provider.calls.load(Ordering::SeqCst), 2);
}

#[test]
fn invalid_host_values_and_provider_diagnostics_remain_private() {
    let config = PlanHttpClientConfig {
        base_url: "https://credential-fixture.invalid/project/".into(),
        ..Default::default()
    };
    for token in [
        "",
        "synthetic secret",
        "synthetic\r\nInjected: value",
        "非 ASCII",
    ] {
        let provider = FakeProvider {
            selector: config.base_url.clone(),
            token: Zeroizing::new(token.into()),
            calls: AtomicUsize::new(0),
        };
        let error = ProjectCredential::resolve(&config, &provider).unwrap_err();
        assert_eq!(
            error.to_string(),
            "The host project credential is not a valid Bearer credential."
        );
    }
    struct FailedProvider;
    impl ProjectCredentialProvider for FailedProvider {
        fn lookup(&self, _: &ProjectScope) -> PlanHttpClientResult<Option<ProjectCredentialValue>> {
            Err(PlanHttpClientError::Remote(format!("host rejected {FAKE}")))
        }
    }
    let error = ProjectCredential::resolve(&config, &FailedProvider).unwrap_err();
    assert!(!format!("{error:?} {error}").contains(FAKE));
}

#[test]
fn json_pack_and_parallel_pack_requests_keep_project_and_actor_separate() {
    let service = Service::new();
    let mut client = service.client();
    let result = get(&mut client, "echo");
    assert!(result.is_ok(), "{result:?}");
    let byte_spec = |name: &str| PlanHttpBytesRequestSpec {
        method: "POST".into(),
        path: name.into(),
        url: format!("{}{name}", service.base),
        query_pairs: vec![],
        headers: client.config.headers.clone(),
        body: Some(vec![1, 2, 3]),
        timeout_ms: 2_000,
    };
    let one = byte_spec("pack");
    let parallel = vec![byte_spec("pack-a"), byte_spec("pack-b")];
    assert!(client.execute_bytes(one).is_ok());
    assert!(client.execute_bytes_bounded(parallel, 2).is_ok());
    client.config.repository_index = Some(crate::server_operational::RepositoryIndex::new(0));
    let key = crate::server_operational::WorkerJobKey::new(
        crate::server_operational::RepositoryIndex::new(0),
        crate::server_operational::WorkerJobIndex::new(73),
    );
    assert!(client.get_worker_job(key).is_ok());
    let seen = service.observations.lock().unwrap();
    assert_eq!(seen.len(), 5);
    assert!(seen.iter().all(|row| row.authorized && row.actor));
    assert!(!format!("{client:?}").contains(FAKE));
    assert!(!client
        .config
        .headers
        .values()
        .any(|value| value.contains(FAKE)));
}

#[test]
fn native_host_scope_restores_on_unwind_and_does_not_cross_threads() {
    let scope = ProjectScope::from_base("https://scope-fixture.invalid/project/", true).unwrap();
    let provider = Arc::new(FakeProvider {
        selector: scope.selector().into(),
        token: Zeroizing::new(FAKE.into()),
        calls: AtomicUsize::new(0),
    });
    assert!(current_provider()
        .trusted_root_certificates(&scope)
        .is_empty());
    let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        with_project_credential_provider(provider, || {
            assert_eq!(
                current_provider().trusted_root_certificates(&scope).len(),
                1
            );
            let other = scope.clone();
            thread::spawn(move || {
                assert!(current_provider()
                    .trusted_root_certificates(&other)
                    .is_empty())
            })
            .join()
            .unwrap();
            panic!("synthetic host scope unwind");
        })
    }));
    assert!(outcome.is_err());
    assert!(current_provider()
        .trusted_root_certificates(&scope)
        .is_empty());
}

#[test]
fn redirects_and_direct_requests_cannot_escape_the_credential_project() {
    let service = Service::new();
    let other = Service::new();
    *service.foreign.lock().unwrap() = format!("{}echo", other.base);
    let mut client = service.client();
    assert!(get(&mut client, "redirect-in").is_ok());
    assert!(get(&mut client, "redirect-out").is_err());
    assert!(get(&mut client, "redirect-origin").is_err());
    let before = service.observations.lock().unwrap().len();
    assert!(get(&mut client, "../b/echo").is_err());
    assert!(get(&mut client, "%2f../b/echo").is_err());
    assert_eq!(service.observations.lock().unwrap().len(), before);
    assert!(other.observations.lock().unwrap().is_empty());
    assert!(service
        .observations
        .lock()
        .unwrap()
        .iter()
        .all(|row| !row.path.starts_with("/opaque/b/")));
}

#[test]
fn conflicting_host_is_rejected_before_json_or_bytes_network_io() {
    let service = Service::new();
    let mut client = service.client();
    let mut json = build_request_spec(&client.config, Method::GET, "echo", vec![], None).unwrap();
    json.headers
        .insert("hOsT".into(), "other-project.invalid".into());
    let error = client.execute_json(json).unwrap_err();
    assert!(error.to_string().contains("Host header must match"));
    let bytes = PlanHttpBytesRequestSpec {
        method: "POST".into(),
        path: "pack".into(),
        url: format!("{}pack", service.base),
        query_pairs: vec![],
        headers: BTreeMap::from([("Host".into(), "other-project.invalid".into())]),
        body: Some(vec![1, 2, 3]),
        timeout_ms: 2_000,
    };
    assert!(client.execute_bytes(bytes).is_err());
    assert_eq!(client.inspect().request_count, 0);
    assert_eq!(service.connections.load(Ordering::SeqCst), 0);
    assert!(service.observations.lock().unwrap().is_empty());
    let url = reqwest::Url::parse(&service.base).unwrap();
    let host = format!("{}:{}", url.host_str().unwrap(), url.port().unwrap());
    let mut matching =
        build_request_spec(&client.config, Method::GET, "echo", vec![], None).unwrap();
    matching.headers.insert("Host".into(), host.clone());
    matching.headers.insert("host".into(), host.clone());
    assert!(client.execute_json(matching.clone()).is_err());
    assert_eq!(service.connections.load(Ordering::SeqCst), 0);
    matching.headers.remove("host");
    assert!(client.execute_json(matching).is_ok());
    for (url, host) in [
        ("https://EXAMPLE.test/", "example.test:443"),
        ("https://[::1]:443/", "[::1]"),
    ] {
        assert!(
            require_matching_host(url, &BTreeMap::from([("Host".into(), host.into())])).is_ok()
        );
    }
    assert!(require_matching_host(
        "https://example.test:444/",
        &BTreeMap::from([("Host".into(), "example.test".into())])
    )
    .is_err());
}

#[test]
fn successful_json_and_bytes_cannot_return_the_credential() {
    let service = Service::new();
    let mut client = service.client();
    client.config.repository_index = Some(crate::server_operational::RepositoryIndex::new(0));
    let result = client.get_plan("PR-CREDENTIAL");
    assert!(result.is_err());
    assert!(!format!("{result:?}").contains(FAKE));
    assert!(result
        .unwrap_err()
        .to_string()
        .contains("protected credential"));
    let spec = PlanHttpBytesRequestSpec {
        method: "GET".into(),
        path: "credential-result".into(),
        url: format!("{}credential-result", service.base),
        query_pairs: vec![],
        headers: BTreeMap::new(),
        body: None,
        timeout_ms: 2_000,
    };
    let result = client.execute_bytes(spec);
    assert!(result.is_err());
    assert!(!format!("{result:?}").contains(FAKE));
    let escaped: JsonValue = serde_json::from_str(r#"{"nested":[{"a\"b":"safe"}]}"#).unwrap();
    let explicit = BTreeMap::from([("Authorization".into(), "Bearer a\"b".into())]);
    assert!(ProjectCredential::default()
        .validate_json_response(&escaped, &explicit)
        .is_err());
}

#[test]
fn byte_upload_receipts_reject_decoded_credential_keys_and_values() {
    fn rejected<T: std::fmt::Debug>(result: PlanHttpClientResult<T>) {
        let error = result.unwrap_err();
        assert!(error.to_string().contains("protected credential"));
        assert!(!format!("{error:?} {error}").contains(FAKE));
    }
    let service = Service::new();
    let mut client = service.client();
    let repository = crate::server_operational::RepositoryIndex::new(0);
    client.config.repository_index = Some(repository);
    client.actor_context = Some((repository, 0));
    let identity = crate::workflow_expected_identity::PackageWorkflowExpectedIdentity {
        repository_index: 0,
        worker_job_index: 0,
        package_hash: "ab".repeat(32),
        base_snapshot_id: "SNP-000000000001".into(),
        revision_snapshot_id: "SNP-000000000002".into(),
    };
    let restore_token = "a".repeat(32);
    let escaped = FAKE
        .bytes()
        .map(|byte| format!("\\u{byte:04x}"))
        .collect::<String>();
    for body in [
        format!(r#"{{"pack_id":"fixture-pack","receipt":"{escaped}"}}"#),
        format!(r#"{{"pack_id":"fixture-pack","{escaped}":"received"}}"#),
    ] {
        assert!(!body.contains(FAKE));
        *service.successful_body.lock().unwrap() = Some(body);
        rejected(client.upload_repository_restore_file(&restore_token, "receipt.bin", vec![1]));
        rejected(client.reprepare_workflow_package(&identity));
        rejected(client.put_remote_zstd_object_pack("fixture", "OPK-1", &[1]));
        rejected(client.put_remote_zstd_tree_pack("fixture", "TPK-1", &[2]));
        rejected(client.put_remote_zstd_packs_bounded(
            "fixture",
            &[("OPK-1".into(), vec![1])],
            &[("TPK-1".into(), vec![2])],
            2,
        ));
    }
    *service.successful_body.lock().unwrap() =
        Some(r#"{"pack_id":"fixture-pack","stored":true,"receipt":"ordinary"}"#.into());
    assert_eq!(
        client
            .upload_repository_restore_file(&restore_token, "receipt.bin", vec![1])
            .unwrap()["receipt"],
        "ordinary"
    );
    assert_eq!(
        client.reprepare_workflow_package(&identity).unwrap()["receipt"],
        "ordinary"
    );
    assert!(client
        .put_remote_zstd_object_pack("fixture", "OPK-1", &[1])
        .is_ok());
    assert!(client
        .put_remote_zstd_tree_pack("fixture", "TPK-1", &[2])
        .is_ok());
    assert!(client
        .put_remote_zstd_packs_bounded(
            "fixture",
            &[("OPK-1".into(), vec![1])],
            &[("TPK-1".into(), vec![2])],
            2
        )
        .is_ok());
}

#[test]
fn decoded_byte_json_uses_request_authorization_and_keeps_downloads_opaque() {
    let service = Service::new();
    let mut client = service.client();
    client.config.repository_index = Some(crate::server_operational::RepositoryIndex::new(0));
    let escaped = FAKE
        .bytes()
        .map(|byte| format!("\\u{byte:04x}"))
        .collect::<String>();
    let wire = format!(r#"{{"receipt":"{escaped}"}}"#);
    *service.successful_body.lock().unwrap() = Some(wire.clone());
    assert_eq!(
        client
            .get_remote_zstd_object_pack("fixture", "OPK-1")
            .unwrap(),
        wire.as_bytes()
    );
    assert_eq!(
        client
            .get_remote_zstd_tree_pack("fixture", "TPK-1")
            .unwrap(),
        wire.as_bytes()
    );
    let (objects, trees) = client
        .get_remote_zstd_packs_bounded("fixture", &["OPK-1".into()], &["TPK-1".into()], 2)
        .unwrap();
    assert_eq!(objects["OPK-1"], wire.as_bytes());
    assert_eq!(trees["TPK-1"], wire.as_bytes());

    const REQUEST_TOKEN: &str = "per-request-credential";
    service.allow_anonymous.store(true, Ordering::SeqCst);
    let escaped = REQUEST_TOKEN
        .bytes()
        .map(|byte| format!("\\u{byte:04x}"))
        .collect::<String>();
    *service.successful_body.lock().unwrap() = Some(format!(r#"{{"receipt":"{escaped}"}}"#));
    let spec = PlanHttpBytesRequestSpec {
        method: "PUT".into(),
        path: "receipt".into(),
        url: format!("{}receipt", service.base),
        query_pairs: vec![],
        headers: BTreeMap::from([("Authorization".into(), format!("Bearer {REQUEST_TOKEN}"))]),
        body: Some(vec![1]),
        timeout_ms: 2_000,
    };
    let result = client.execute_bytes_json(spec);
    assert!(result.is_err());
    let diagnostic = format!("{result:?}");
    assert!(diagnostic.contains("protected credential"));
    assert!(!diagnostic.contains(REQUEST_TOKEN));
    assert!(!diagnostic.contains(FAKE));
}

#[test]
fn trust_without_a_token_remains_scoped_for_direct_requests_and_redirects() {
    struct TrustOnly;
    impl ProjectCredentialProvider for TrustOnly {
        fn lookup(&self, _: &ProjectScope) -> PlanHttpClientResult<Option<ProjectCredentialValue>> {
            Ok(None)
        }
        fn trusted_root_certificates(&self, _: &ProjectScope) -> Vec<ProjectCredentialTrustAnchor> {
            vec![ProjectCredentialTrustAnchor::from_der(CERT).unwrap()]
        }
    }
    let service = Service::new();
    let other = Service::new();
    service.allow_anonymous.store(true, Ordering::SeqCst);
    other.allow_anonymous.store(true, Ordering::SeqCst);
    *service.foreign.lock().unwrap() = format!("{}echo", other.base);
    let mut client = PlanHttpClientManager::with_credential_provider(
        PlanHttpClientConfig {
            base_url: service.base.clone(),
            default_timeout_ms: 2_000,
            ..Default::default()
        },
        &TrustOnly,
    )
    .unwrap();
    assert!(get(&mut client, "echo").is_ok());
    let before = service.connections.load(Ordering::SeqCst);
    assert!(get(&mut client, "../b/echo").is_err());
    let mut direct = build_request_spec(&client.config, Method::GET, "echo", vec![], None).unwrap();
    direct.url = format!("{}echo", other.base);
    assert!(client.execute_json(direct).is_err());
    let bytes = PlanHttpBytesRequestSpec {
        method: "GET".into(),
        path: "echo".into(),
        url: format!("{}echo", other.base),
        query_pairs: vec![],
        headers: BTreeMap::new(),
        body: None,
        timeout_ms: 2_000,
    };
    assert!(client.execute_bytes(bytes).is_err());
    assert_eq!(service.connections.load(Ordering::SeqCst), before);
    assert_eq!(other.connections.load(Ordering::SeqCst), 0);
    assert!(get(&mut client, "redirect-in").is_ok());
    assert!(get(&mut client, "redirect-out").is_err());
    assert!(get(&mut client, "redirect-origin").is_err());
    assert_eq!(other.connections.load(Ordering::SeqCst), 0);
    assert!(service
        .observations
        .lock()
        .unwrap()
        .iter()
        .all(|row| row.path.starts_with("/opaque/a/")));
}

#[test]
fn absent_revoked_and_explicit_sdk_credentials_do_not_leak_or_fall_back() {
    let service = Service::new();
    let mut missing = client(&service.base, "https://elsewhere.invalid/project/");
    let error = get(&mut missing, "echo").unwrap_err();
    assert_eq!(error.remote_status(), Some(401));
    assert!(!format!("{error:?}").contains(FAKE));
    let mut client = service.client();
    service.revoked.store(true, Ordering::SeqCst);
    let error = get(&mut client, "echo").unwrap_err();
    assert_eq!(error.remote_status(), Some(401));
    assert!(!format!("{error:?} {error}").contains(FAKE));
    assert_eq!(client.inspect().request_count, 1);
    service.revoked.store(false, Ordering::SeqCst);
    let provider = FakeProvider {
        selector: service.base.clone(),
        token: Zeroizing::new(FAKE.into()),
        calls: AtomicUsize::new(0),
    };
    let config = PlanHttpClientConfig {
        base_url: service.base.clone(),
        headers: BTreeMap::from([("authorization".into(), format!("Bearer {FAKE}"))]),
        ..Default::default()
    };
    let mut explicit = PlanHttpClientManager::with_credential_provider(config, &provider).unwrap();
    assert_eq!(provider.calls.load(Ordering::SeqCst), 0);
    assert!(get(&mut explicit, "echo").is_ok());
    let spec = build_request_spec(&explicit.config, Method::GET, "echo", vec![], None).unwrap();
    assert!(!format!("{:?} {spec:?}", explicit.config).contains(FAKE));
}

#[test]
fn independent_processes_resolve_again_and_observe_server_revocation() {
    let service = Service::new();
    let temp = tempfile::tempdir().unwrap();
    let state = temp.path().join("fake-host-store.json");
    for authorized in [true, true, false] {
        service.revoked.store(!authorized, Ordering::SeqCst);
        std::fs::write(&state, json!({"base":service.base,"selector":service.base,"credential":FAKE,"authorized":authorized}).to_string()).unwrap();
        let output = std::process::Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "plan_http_client::credentials::tests::credential_process_child",
                "--ignored",
                "--nocapture",
            ])
            .env("TEST_PROJECT_CREDENTIAL_FIXTURE", &state)
            .output()
            .unwrap();
        assert!(output.status.success(), "isolated credential child failed");
        assert!(!String::from_utf8_lossy(&output.stdout).contains(FAKE));
        assert!(!String::from_utf8_lossy(&output.stderr).contains(FAKE));
    }
    let seen = service.observations.lock().unwrap();
    assert_eq!(seen.len(), 3);
    assert!(seen[0].authorized && seen[1].authorized && !seen[2].authorized);
}

#[test]
#[ignore = "invoked only by the isolated process credential test"]
fn credential_process_child() {
    let state = std::env::var_os("TEST_PROJECT_CREDENTIAL_FIXTURE").expect("private test fixture");
    let value: JsonValue = serde_json::from_slice(&std::fs::read(state).unwrap()).unwrap();
    let base = value["base"].as_str().unwrap();
    let mut client = client_with_token(
        base,
        value["selector"].as_str().unwrap(),
        value["credential"].as_str().unwrap(),
    );
    let result = get(&mut client, "echo");
    if value["authorized"] == true {
        assert!(result.is_ok());
    } else {
        let error = result.unwrap_err();
        assert_eq!(error.remote_status(), Some(401));
        assert!(!format!("{error:?}").contains(FAKE));
    }
}
