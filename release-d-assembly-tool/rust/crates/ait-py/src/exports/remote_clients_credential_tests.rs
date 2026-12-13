use super::*;

#[path = "../../../../tests/support/project_credential_host.rs"]
mod host;

#[test]
fn prior_low_level_python_get_plan_has_no_repository_selector() {
    // Released 162D passes None for repository_index. Preserve that named prior
    // limitation without adding a new SDK argument in this Task.
    let socket = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    socket.set_nonblocking(true).unwrap();
    let base = format!("http://{}/opaque/sdk/", socket.local_addr().unwrap());
    let mut client = PlanHttpClientManagerPy::new(&base, None, Some(2_000), 0, 0, 1).unwrap();
    Python::initialize();
    Python::attach(|py| {
        let error = client.get_plan(py, "PR-1").unwrap_err();
        assert!(error.to_string().contains("repository_index is required"));
    });
    assert!(
        matches!(socket.accept(), Err(error) if error.kind() == std::io::ErrorKind::WouldBlock)
    );
}

#[test]
fn repository_shaped_python_entry_points_resolve_authentication_and_revocation() {
    let fixture = host::Fixture::new();
    let (_temp, root) = host::repository_root();
    Python::initialize();
    ait_core::plan_http_client::with_project_credential_provider(fixture.provider(), || {
        Python::attach(|py| {
            let payload = PyDict::new(py);
            payload.set_item("name", "origin").unwrap();
            payload.set_item("url", &fixture.base).unwrap();
            payload.set_item("make_default", true).unwrap();
            let added = cli_remote_add_py(py, &root, payload.into_any()).unwrap();
            let added = parse_json_value(added.bind(py).clone(), "native result").unwrap();
            assert_eq!(added["exit_code"], 0, "{added}");
            assert_eq!(added["result"]["outcome"], "ok");
            let listed = cli_plan_list_py(py, &root, false, Some("origin")).unwrap();
            let listed = parse_json_value(listed.bind(py).clone(), "native result").unwrap();
            assert_eq!(listed["exit_code"], 0, "{listed}");
            assert_eq!(listed["result"]["outcome"], "ok");
            let payload = PyDict::new(py);
            payload.set_item("name", "other").unwrap();
            payload
                .set_item(
                    "url",
                    fixture.base.replace("/opaque/sdk/", "/opaque/other/"),
                )
                .unwrap();
            payload.set_item("make_default", false).unwrap();
            let denied = cli_remote_add_py(py, &root, payload.into_any()).unwrap();
            let denied = parse_json_value(denied.bind(py).clone(), "native result").unwrap();
            assert_eq!(denied["exit_code"], 1, "{denied}");
            assert_eq!(denied["result"]["outcome"], "error");
            fixture
                .revoked
                .store(true, std::sync::atomic::Ordering::SeqCst);
            let denied = cli_plan_list_py(py, &root, false, Some("origin")).unwrap();
            let denied = parse_json_value(denied.bind(py).clone(), "native result").unwrap();
            assert_eq!(denied["exit_code"], 1, "{denied}");
            assert_eq!(denied["result"]["outcome"], "error");
            assert!(!denied.to_string().contains(host::FAKE));
        })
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
