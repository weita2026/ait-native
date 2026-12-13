#![cfg(unix)]
#[path = "support/agent_teams_cli.rs"]
mod fixture;
use ait_cli::team_remote::native_session::*;
use std::{fs, path::Path};

#[test]
fn selected_codex_native_host_reads_original_session_without_work_or_new_state() {
    let temp = fixture::uninitialized_fixture();
    let root = temp.path().canonicalize().unwrap();
    std::env::set_var("CODEX_HOME", root.join("native-home"));
    // The selected absolute executable must work even when PATH has no codex.
    std::env::set_var("PATH", "/usr/bin:/bin");
    let mut host = connect(&root.join("bin/codex")).unwrap();
    assert_eq!(
        host.capabilities(),
        Capabilities {
            read: true,
            ..Capabilities::default()
        }
    );
    let target = SessionIdentity {
        host: host.identity(),
        session_id: "original".into(),
        cwd: root.clone(),
    };
    assert_eq!(
        read(host.as_mut(), &target).unwrap().state,
        SessionState::Idle
    );
    for (file, state) in [
        ("active-role", SessionState::Busy),
        ("original.not-loaded", SessionState::NotLoaded),
        ("original.system-error", SessionState::Unknown),
    ] {
        fs::write(root.join(file), "").unwrap();
        assert_eq!(read(host.as_mut(), &target).unwrap().state, state);
        fs::remove_file(root.join(file)).unwrap();
    }
    let before = fs::read(root.join("rpc.log")).unwrap();
    let member = MemberSession {
        session: target.clone(),
        agent_index: 2,
        role_index: 1,
        role_revision_index: 0,
    };
    assert_eq!(
        send(&root, host.as_mut(), &member, "work"),
        Err(SessionError::Unsupported {
            provider: Provider::Codex,
            operation: Operation::Send
        })
    );
    assert!(matches!(
        resume(&root, host.as_mut(), &member),
        Err(SessionError::Unsupported {
            operation: Operation::Resume,
            ..
        })
    ));
    assert!(matches!(
        read_reply(host.as_mut(), &target, "turn"),
        Err(SessionError::Unsupported {
            operation: Operation::ReadReply,
            ..
        })
    ));
    let mut wrong = target.clone();
    wrong.host.scope = "other-host".into();
    assert_eq!(
        read(host.as_mut(), &wrong),
        Err(SessionError::IdentityMismatch)
    );
    wrong.host = target.host.clone();
    wrong.host.provider = Provider::Claude;
    assert_eq!(
        read(host.as_mut(), &wrong),
        Err(SessionError::IdentityMismatch)
    );
    assert_eq!(fs::read(root.join("rpc.log")).unwrap(), before);
    fs::write(root.join("original.wrong-workspace"), "").unwrap();
    assert_eq!(
        read(host.as_mut(), &target),
        Err(SessionError::IdentityMismatch)
    );
    fs::remove_file(root.join("original.wrong-workspace")).unwrap();
    fs::write(root.join("original.missing"), "").unwrap();
    assert!(matches!(
        read(host.as_mut(), &target),
        Err(SessionError::Unknown(_))
    ));
    let calls = fs::read_to_string(root.join("rpc.log")).unwrap();
    for line in calls.lines() {
        assert!(
            ["initialize", "initialized", "thread/read", "thread/list"]
                .iter()
                .any(|method| line.contains(&format!("\"method\":\"{method}\""))),
            "{line}"
        );
    }
    assert!(!root.join("count").exists());
    assert!(!root.join(".ait").exists());
    // Neither unknown executable selection nor deferred Claude can launch.
    let claude = root.join("bin/claude");
    fs::write(&claude, "this must never execute").unwrap();
    assert!(matches!(
        connect(&claude),
        Err(SessionError::Unsupported {
            provider: Provider::Claude,
            operation: Operation::Connect
        })
    ));
    assert!(matches!(
        connect(Path::new("unknown")),
        Err(SessionError::UnsupportedExecutable(_))
    ));
}
