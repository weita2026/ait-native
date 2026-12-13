use super::*;
use std::io::{BufRead, BufReader, Write};

#[path = "../../../tests/support/project_credential_host.rs"]
mod host;

#[test]
fn repository_shaped_node_entry_points_resolve_authentication_and_revocation() {
    let fixture = host::Fixture::new();
    let (_temp, root) = host::repository_root();
    ait_core::plan_http_client::with_project_credential_provider(fixture.provider(), || {
        let added = crate::repository::cli_remote_add(
            root.clone(),
            ait_core::json_support::json!({
                "name":"origin", "url":fixture.base, "make_default":true
            })
            .into(),
        )
        .unwrap();
        assert_eq!(added["exitCode"], 0, "{added}");
        assert_eq!(added["result"]["outcome"], "ok");
        let listed = crate::plans::cli_plan_list(
            root.clone(),
            Some(crate::repository::ScopeOptions {
                remote_name: Some("origin".into()),
                ..Default::default()
            }),
        )
        .unwrap();
        assert_eq!(listed["exitCode"], 0, "{listed}");
        assert_eq!(listed["result"]["outcome"], "ok");
        let wrong = fixture.base.replace("/opaque/sdk/", "/opaque/other/");
        let denied = crate::repository::cli_remote_add(
            root.clone(),
            ait_core::json_support::json!({
                "name":"other", "url":wrong, "make_default":false
            })
            .into(),
        )
        .unwrap();
        assert_eq!(denied["exitCode"], 1, "{denied}");
        assert_eq!(denied["result"]["outcome"], "error");
        fixture
            .revoked
            .store(true, std::sync::atomic::Ordering::SeqCst);
        let denied = crate::plans::cli_plan_list(
            root.clone(),
            Some(crate::repository::ScopeOptions {
                remote_name: Some("origin".into()),
                ..Default::default()
            }),
        )
        .unwrap();
        assert_eq!(denied["exitCode"], 1, "{denied}");
        assert_eq!(denied["result"]["outcome"], "error");
        assert!(!denied.to_string().contains(host::FAKE));
    });
    let seen = fixture.observations();
    assert!(seen
        .iter()
        .any(|(path, present)| path.starts_with("/opaque/sdk/") && *present));
    assert!(seen
        .iter()
        .any(|(path, present)| path.starts_with("/opaque/other/") && !present));
    assert!(
        !std::fs::read_to_string(std::path::Path::new(&root).join(".ait/config.json"))
            .unwrap()
            .contains(host::FAKE)
    );
}

#[test]
fn existing_sdk_headers_keep_prefix_reject_credential_echo_and_redact_revocation() {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://{}/opaque/sdk/", listener.local_addr().unwrap());
    let server = std::thread::spawn(move || {
        for (status, body) in [
            (200, r#"{"plan_id":"PR-1"}"#),
            (200, r#"{"plan_id":"PR-1","title":"sdk-fixture"}"#),
            (401, r#"{"detail":"revoked sdk-fixture"}"#),
        ] {
            let (mut stream, _) = listener.accept().unwrap();
            stream
                .set_read_timeout(Some(std::time::Duration::from_secs(3)))
                .unwrap();
            let mut reader = BufReader::new(stream.try_clone().unwrap());
            let mut first = String::new();
            reader.read_line(&mut first).unwrap();
            assert!(first.starts_with("GET /opaque/sdk/"));
            let mut credential = false;
            loop {
                let mut line = String::new();
                reader.read_line(&mut line).unwrap();
                if line == "\r\n" || line.is_empty() {
                    break;
                }
                if let Some((name, value)) = line.split_once(':') {
                    if name.eq_ignore_ascii_case("authorization") {
                        credential = value.trim() == "Bearer sdk-fixture";
                    }
                }
            }
            assert!(credential);
            write!(stream, "HTTP/1.1 {status} result\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()).unwrap();
        }
    });
    let mut client = PlanHttpClientManager::new(
        base,
        Some(PlanHttpOptions {
            headers_json: Some(r#"{"Authorization":"Bearer sdk-fixture"}"#.into()),
            repository_index: Some(ait_core::json_support::json!(0).into()),
            ..Default::default()
        }),
    )
    .unwrap();
    assert_eq!(client.get_plan("PR-1".into()).unwrap()["plan_id"], "PR-1");
    let result = client.get_plan("PR-1".into());
    assert!(result.is_err());
    assert!(!format!("{result:?}").contains("sdk-fixture"));
    let error = client.get_plan("PR-1".into()).unwrap_err();
    assert!(!format!("{error:?}").contains("sdk-fixture"));
    server.join().unwrap();
}
