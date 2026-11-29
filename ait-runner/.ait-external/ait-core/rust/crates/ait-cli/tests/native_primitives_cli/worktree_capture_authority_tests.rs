const CAPTURE_TEST_URL: &str = "https://capture-user:capture-secret@example.test/private-token";

fn capture_authority_fixture() -> (TempDir, PathBuf) {
    let temp = init_repo(&(CAPTURE_TEST_URL.to_string() + "///"));
    let root = temp.path().canonicalize().unwrap();
    let worktree = init_registered_worktree(
        &root,
        "capture-selected",
        "feature/capture-selected",
        None,
        None,
        false,
        None,
    );
    (temp, worktree)
}

fn capture_test_pin() -> JsonValue {
    json!({
        "capture_remote_name": "origin",
        "capture_remote_url": CAPTURE_TEST_URL,
        "capture_repository_index": FIXTURE_REPOSITORY_INDEX,
    })
}

fn set_capture_test_pin(root: &Path, pin: &JsonValue) {
    let path = root.join(".ait/worktrees/capture-selected.json");
    let mut metadata = parse_json_file(&path);
    let object = metadata.as_object_mut().unwrap();
    for key in [
        "capture_remote_name",
        "capture_remote_url",
        "capture_repository_index",
    ] {
        object.remove(key);
    }
    object.extend(pin.as_object().unwrap().clone());
    write_file(&path, &encode_json_pretty(&metadata));
}

fn assert_capture_test_no_secrets(output: &Output) {
    let text = format!(
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    for secret in [
        CAPTURE_TEST_URL,
        "capture-user",
        "capture-secret",
        "private-token",
        "capture_remote_url",
        "capture_remote_name",
        "capture_repository_index",
    ] {
        assert!(
            !text.contains(secret),
            "disclosed private capture authority"
        );
    }
}

fn assert_capture_test_status(output: &Output, expected_success: bool) {
    assert_capture_test_no_secrets(output);
    assert!(
        output.status.success() == expected_success,
        "capture authority show returned unexpected status: {}",
        output.status
    );
}

fn assert_capture_test_unchanged<T: PartialEq + ?Sized>(
    actual: &T,
    expected: &T,
    kind: &'static str,
) {
    assert!(actual == expected, "capture authority show changed {kind}");
}

fn capture_test_json_output(root: &Path, args: &[&str]) -> JsonValue {
    let owned_args = fixture_snapshot_args(root, args);
    let borrowed = owned_args.iter().map(String::as_str).collect::<Vec<_>>();
    let output = command_output_with_env(root, &borrowed, &[]);
    assert_capture_test_status(&output, true);
    parse_cli_json_bytes(&output.stdout)
}

#[cfg(any(unix, windows))]
#[test]
fn native_worktree_capture_authority_failure_diagnostics_do_not_echo_contents() {
    fn failure_message(action: impl FnOnce() + std::panic::UnwindSafe) -> String {
        let panic = std::panic::catch_unwind(action).expect_err("expected diagnostic failure");
        panic
            .downcast_ref::<String>()
            .cloned()
            .or_else(|| panic.downcast_ref::<&str>().map(|text| text.to_string()))
            .expect("text diagnostic")
    }

    let sentinel = "capture-diagnostic-sentinel";
    #[cfg(unix)]
    let status = {
        use std::os::unix::process::ExitStatusExt;
        std::process::ExitStatus::from_raw(7 << 8)
    };
    #[cfg(windows)]
    let status = {
        use std::os::windows::process::ExitStatusExt;
        std::process::ExitStatus::from_raw(7)
    };
    let output = Output {
        status,
        stdout: sentinel.as_bytes().to_vec(),
        stderr: sentinel.as_bytes().to_vec(),
    };
    let message = failure_message(|| assert_capture_test_status(&output, true));
    assert!(message.contains("capture authority show returned unexpected status"));
    assert!(message.contains(&status.to_string()));
    assert!(!message.contains(sentinel));

    let message = failure_message(|| {
        assert_capture_test_unchanged(sentinel.as_bytes(), b"expected", "repository config")
    });
    assert!(message.contains("changed repository config"));
    assert!(!message.contains(sentinel));

    let actual = json!({"capture_remote_url": sentinel});
    let expected = json!({"capture_remote_url": "expected"});
    let message =
        failure_message(|| assert_capture_test_unchanged(&actual, &expected, "capture pin"));
    assert!(message.contains("changed capture pin"));
    assert!(!message.contains(sentinel));

    let disclosed = Output {
        stdout: CAPTURE_TEST_URL.as_bytes().to_vec(),
        ..output
    };
    let message = failure_message(|| assert_capture_test_status(&disclosed, true));
    assert!(message.contains("disclosed private capture authority"));
    assert!(!message.contains(CAPTURE_TEST_URL));
    assert!(!message.contains(sentinel));
}

#[test]
fn native_worktree_capture_authority_show_ordinary_json_selects_named_and_current_worktree() {
    let (_temp, selected) = capture_authority_fixture();
    let root = selected.parent().unwrap();
    let other = init_registered_worktree(
        root,
        "capture-other",
        "feature/capture-other",
        None,
        None,
        false,
        None,
    );
    let other_overlay = other.join(".ait-worktree.json");
    let mut overlay = parse_json_file(&other_overlay);
    overlay["repository_index"] = json!(99);
    write_file(&other_overlay, &encode_json_pretty(&overlay));
    let config_path = root.join(".ait/config.json");
    let mut config = parse_json_file(&config_path);
    config["default_remote"] = json!("unrelated-default");
    write_file(&config_path, &encode_json_pretty(&config));
    set_capture_test_pin(root, &capture_test_pin());
    let before_snapshots = capture_test_json_output(root, &["snapshot", "list", ])["items"].clone();
    let before_lines = capture_test_json_output(root, &["line", "list", "--all", ])["items"].clone();
    let before_config = fs::read(root.join(".ait/config.json")).unwrap();
    for (cwd, args) in [
        (root, vec!["worktree", "show", "capture-selected", ]),
        (selected.as_path(), vec!["worktree", "show", ]),
        (
            other.as_path(),
            vec!["worktree", "show", "capture-selected", ],
        ),
    ] {
        // Call the executable directly: no helper may add --full or bypass stdout rendering.
        let output = command_output_with_env(cwd, &args, &[]);
        assert_capture_test_status(&output, true);
        let payload = parse_cli_json_bytes(&output.stdout);
        assert_eq!(payload["name"], json!("capture-selected"));
        assert_eq!(
            payload["capture_authority"],
            json!({
                "remote_name": "origin", "repository_index": FIXTURE_REPOSITORY_INDEX,
            })
        );
        assert_eq!(payload["current_branch"], json!("feature/capture-selected"));
        assert_eq!(
            payload["head_commit_id"],
            json!(public_id(FIXTURE_BASE_SNAPSHOT_ID))
        );
        assert!(payload.get("bound_task_id").is_some());
    }
    let other_payload = capture_test_json_output(&other, &["worktree", "show", ]);
    assert_eq!(other_payload["name"], json!("capture-other"));
    assert!(other_payload
        .as_object()
        .unwrap()
        .contains_key("capture_authority"));
    assert_eq!(other_payload["capture_authority"], JsonValue::Null);
    let list = capture_test_json_output(root, &["worktree", "list", ])["items"].clone();
    assert!(list
        .as_array()
        .unwrap()
        .iter()
        .all(|row| row.get("capture_authority").is_none()));
    assert_eq!(
        capture_test_json_output(root, &["snapshot", "list", ])["items"].clone(),
        before_snapshots
    );
    assert_eq!(
        capture_test_json_output(root, &["line", "list", "--all", ])["items"].clone(),
        before_lines
    );
    assert_capture_test_unchanged(
        &fs::read(root.join(".ait/config.json")).unwrap(),
        &before_config,
        "repository config",
    );
    let metadata = parse_json_file(root.join(".ait/worktrees/capture-selected.json"));
    assert!(metadata.get("capture_pending").is_none());
}

#[test]
fn native_worktree_capture_authority_show_rejects_partial_and_malformed_pins() {
    let (temp, _) = capture_authority_fixture();
    let root = temp.path();
    let valid = capture_test_pin();
    let keys = [
        "capture_remote_name",
        "capture_remote_url",
        "capture_repository_index",
    ];
    let mut cases = Vec::new();
    for mask in 1..7 {
        let mut pin = json!({});
        for (bit, key) in keys.iter().enumerate() {
            if mask & (1 << bit) != 0 {
                pin[*key] = valid[*key].clone();
            }
        }
        cases.push(pin);
    }
    for key in keys {
        for malformed in [JsonValue::Null, json!(true), json!([]), json!({})] {
            let mut pin = valid.clone();
            pin[key] = malformed;
            cases.push(pin);
        }
    }
    for key in ["capture_remote_name", "capture_remote_url"] {
        for malformed in [json!(""), json!(" \t"), json!(7)] {
            let mut pin = valid.clone();
            pin[key] = malformed;
            cases.push(pin);
        }
    }
    for malformed in [
        json!(-1),
        json!(7.0),
        json!(7.5),
        json!("7"),
        json!(4_294_967_296_u64),
    ] {
        let mut pin = valid.clone();
        pin["capture_repository_index"] = malformed;
        cases.push(pin);
    }
    cases.push(json!({
        "capture_remote_name": null, "capture_remote_url": null, "capture_repository_index": null,
    }));
    for pin in cases {
        set_capture_test_pin(root, &pin);
        let output = command_output_with_env(
            root,
            &["worktree", "show", "capture-selected", ],
            &[],
        );
        assert_capture_test_status(&output, false);
        assert_eq!(parse_json_bytes(&output.stdout)["outcome"], "error");
        assert!(output.stderr.is_empty());
        assert_capture_test_no_secrets(&output);
        assert!(cli_error_text(&output).contains("Verify its pinned authority"));
        let stored = parse_json_file(root.join(".ait/worktrees/capture-selected.json"));
        for (key, value) in pin.as_object().unwrap() {
            assert_capture_test_unchanged(&stored[key], value, "capture pin");
        }
    }
}

#[test]
fn native_worktree_capture_authority_show_rejects_selected_identity_mismatch() {
    let (temp, selected) = capture_authority_fixture();
    set_capture_test_pin(temp.path(), &capture_test_pin());
    let overlay_path = selected.join(".ait-worktree.json");
    let mut overlay = parse_json_file(&overlay_path);
    overlay["worktree_name"] = json!("unrelated-worktree");
    write_file(&overlay_path, &encode_json_pretty(&overlay));
    let output = command_output_with_env(
        temp.path(),
        &["worktree", "show", "capture-selected", ],
        &[],
    );
    assert_capture_test_status(&output, false);
    assert_eq!(parse_json_bytes(&output.stdout)["outcome"], "error");
    assert!(output.stderr.is_empty());
    assert!(cli_error_text(&output).contains("Repository identity does not match"));
    assert_capture_test_no_secrets(&output);
}

#[test]
fn native_worktree_capture_authority_show_rejects_authority_mismatches_and_accepts_zero() {
    let (temp, selected) = capture_authority_fixture();
    let root = temp.path();
    for (key, mismatch) in [
        ("capture_remote_name", json!("missing")),
        ("capture_remote_name", json!(" origin ")),
        ("capture_remote_url", json!("https://other.test")),
        (
            "capture_remote_url",
            json!(CAPTURE_TEST_URL.to_string() + "/"),
        ),
        ("capture_repository_index", json!(8)),
    ] {
        let mut pin = capture_test_pin();
        pin[key] = mismatch;
        set_capture_test_pin(root, &pin);
        let output = command_output_with_env(&selected, &["worktree", "show", ], &[]);
        assert_capture_test_status(&output, false);
        assert_eq!(parse_json_bytes(&output.stdout)["outcome"], "error");
        assert!(output.stderr.is_empty());
        assert_capture_test_no_secrets(&output);
    }
    let config_path = root.join(".ait/config.json");
    let mut config = parse_json_file(&config_path);
    config["repository_index"] = json!(0);
    write_file(&config_path, &encode_json_pretty(&config));
    let mut pin = capture_test_pin();
    pin["capture_repository_index"] = json!(0);
    set_capture_test_pin(root, &pin);
    let payload = capture_test_json_output(root, &["worktree", "show", "capture-selected", ]);
    assert_eq!(
        payload["capture_authority"],
        json!({"remote_name": "origin", "repository_index": 0})
    );
    config.as_object_mut().unwrap().remove("repository_index");
    write_file(&config_path, &encode_json_pretty(&config));
    let output = command_output_with_env(
        root,
        &["worktree", "show", "capture-selected", ],
        &[],
    );
    assert_capture_test_status(&output, false);
    assert_capture_test_no_secrets(&output);
}

#[test]
fn native_worktree_capture_authority_show_has_no_remote_requests() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let server = Server::from_listener(listener, None).unwrap();
    let requested = Arc::new(AtomicBool::new(false));
    let stopped = Arc::new(AtomicBool::new(false));
    let worker_requested = Arc::clone(&requested);
    let worker_stopped = Arc::clone(&stopped);
    let worker = thread::spawn(move || {
        while !worker_stopped.load(Ordering::SeqCst) {
            if let Ok(Some(request)) = server.recv_timeout(Duration::from_millis(10)) {
                worker_requested.store(true, Ordering::SeqCst);
                request.respond(Response::empty(500)).unwrap();
            }
        }
    });
    let temp = init_repo(&url);
    let root = temp.path().canonicalize().unwrap();
    init_registered_worktree(
        &root,
        "capture-selected",
        "feature/capture-selected",
        None,
        None,
        false,
        None,
    );
    let mut pin = capture_test_pin();
    pin["capture_remote_url"] = json!(url);
    set_capture_test_pin(temp.path(), &pin);
    let output = command_output_with_env(
        temp.path(),
        &["worktree", "show", "capture-selected", ],
        &[],
    );
    stopped.store(true, Ordering::SeqCst);
    worker.join().unwrap();
    assert_capture_test_status(&output, true);
    assert!(
        !requested.load(Ordering::SeqCst),
        "show contacted remote authority"
    );
}
