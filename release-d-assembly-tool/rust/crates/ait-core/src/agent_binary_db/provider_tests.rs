use super::*;
use std::path::Path;

#[path = "fixtures/published_v1_2_agent_reader.rs"]
#[rustfmt::skip]
pub(super) mod published_reader;

/// Explicit development-layout-1 bytes, independent of the current encoder.
pub(super) fn legacy_pool(count: u32) -> (tempfile::TempDir, LocalBinaryDbFs) {
    let (temp, db) = tests::fixture();
    let mut write = BinaryDbWriteTxn::begin(&db, BinaryDbCommandScope::General).unwrap();
    let mut bytes = 1u32.to_le_bytes().to_vec();
    for index in 0..count {
        let name = if matches!(index, 4 | 5) {
            "Repeated custom display".into()
        } else {
            format!("custom-{index}")
        };
        let session = match index {
            0 | 1 => "same",
            2 => "retained-claude",
            _ => "",
        };
        let mut payload = (name.len() as u16).to_le_bytes().to_vec();
        payload.extend(name.as_bytes());
        payload.extend(session.as_bytes());
        let range = write.append_payload(payload_file(), &payload).unwrap();
        let mut row = vec![0; 16];
        row[0] = if index == 2 { 128 } else { 0 };
        row[1] = match index {
            0 => 1,
            1 | 2 => 3,
            _ => 0,
        };
        row[2..4].copy_from_slice(&(payload.len() as u16).to_le_bytes());
        row[4..12].copy_from_slice(&range.payload_offset.to_le_bytes());
        let role_plus1 = if index < 3 { index + 1 } else { 0 };
        row[12..16].copy_from_slice(&role_plus1.to_le_bytes());
        bytes.extend(row);
    }
    write
        .commit_with_atomic_file_replacement(
            published_reader::agents_file(),
            &bytes,
            "legacy-agent-fixture",
        )
        .unwrap();
    drop(write);
    (temp, db)
}

pub(super) fn agent_bytes(db: &LocalBinaryDbFs) -> [Vec<u8>; 2] {
    ["agents.bin", "agents_payload.bin"]
        .map(|leaf| std::fs::read(db.authority_root().as_path().join(leaf)).unwrap())
}

pub(super) fn reopen(db: &LocalBinaryDbFs, temp: &tempfile::TempDir) -> LocalBinaryDbFs {
    use crate::binary_db::{AuthorityId, LocalStateScope, REPOSITORY_BINARY_DB_BIN_PATHS};
    LocalBinaryDbFs::new(
        db.authority_root().clone(),
        temp.path().to_path_buf(),
        AuthorityId::new("agents-test"),
        LocalStateScope::Repository,
    )
    .with_declared_bin_paths(REPOSITORY_BINARY_DB_BIN_PATHS)
}

#[test]
fn provider_codec_distinguishes_declared_layouts_and_published_legacy_reader() {
    let mut bound = [0, 1, 4, 0, 4, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0];
    let bound_payload = [1, 0, b'N', b's'];
    let mut unbound = bound;
    unbound[2] = 3;
    let empty_payload = [1, 0, b'N'];
    for meta in 0..=255 {
        bound[1] = meta;
        unbound[1] = meta;
        assert_eq!(
            published_reader::Agent::decode(&bound, &bound_payload).is_ok(),
            meta == 1
        );
        assert_eq!(
            published_reader::Agent::decode(&unbound, &empty_payload).is_ok(),
            meta == 0
        );
        for layout in [1, 2] {
            assert_eq!(
                Agent::decode(layout, &bound, &bound_payload).is_ok(),
                if layout == 1 {
                    matches!(meta, 1 | 3)
                } else {
                    matches!(meta, 1..=4)
                }
            );
            assert_eq!(
                Agent::decode(layout, &unbound, &empty_payload).is_ok(),
                meta == 0
            );
        }
    }
    for (layout, meta, provider) in [
        (1, 1, SessionProvider::Codex),
        (1, 3, SessionProvider::Claude),
        (2, 1, SessionProvider::Codex),
        (2, 2, SessionProvider::Claude),
        (2, 3, SessionProvider::OpenCode),
        (2, 4, SessionProvider::Gemini),
    ] {
        bound[1] = meta;
        let agent = Agent::decode(layout, &bound, &bound_payload).unwrap();
        assert_eq!(agent.provider, provider);
        assert_eq!(agent.payload().unwrap(), bound_payload);
        assert_eq!(agent.encode(layout, 4, 4).unwrap(), bound);
    }
    unbound[1] = 0;
    for layout in [1, 2] {
        let mut agent = Agent::decode(layout, &unbound, &empty_payload).unwrap();
        assert_eq!(agent.encode(layout, 4, 3).unwrap(), unbound);
        for provider in [
            SessionProvider::Claude,
            SessionProvider::OpenCode,
            SessionProvider::Gemini,
        ] {
            agent.provider = provider;
            assert!(agent.payload().is_err());
            assert!(agent.encode(layout, 4, 3).is_err());
        }
    }
    assert!(Agent::decode(3, &bound, &bound_payload).is_err());
    assert_eq!(
        (
            SessionProvider::Codex as u8,
            SessionProvider::Claude as u8,
            SessionProvider::OpenCode as u8,
            SessionProvider::Gemini as u8
        ),
        (1, 2, 3, 4)
    );
}

#[test]
fn executable_selection_is_exact_and_platform_native() {
    for (name, provider) in [
        ("codex", SessionProvider::Codex),
        ("claude", SessionProvider::Claude),
        ("opencode", SessionProvider::OpenCode),
        ("agy", SessionProvider::Gemini),
        ("antigravity", SessionProvider::Gemini),
        ("Antigravity", SessionProvider::Gemini),
    ] {
        assert_eq!(provider_for_executable(Path::new(name)), Some(provider));
        assert_eq!(
            provider_for_executable(&Path::new("native-tools").join(name)),
            Some(provider)
        );
    }
    for name in [
        "",
        "codex-helper",
        "myclaude",
        "claude.json",
        "codex/other",
        "claude.cmd",
        "agy-helper",
        "myagy",
        "agy.cmd",
        "language_server",
    ] {
        assert_eq!(provider_for_executable(Path::new(name)), None);
    }
    #[cfg(windows)]
    for (name, provider) in [
        ("CODEX.EXE", SessionProvider::Codex),
        ("claude.exe", SessionProvider::Claude),
        ("opencode.exe", SessionProvider::OpenCode),
        ("AGY.EXE", SessionProvider::Gemini),
        ("antigravity.exe", SessionProvider::Gemini),
        ("Antigravity.exe", SessionProvider::Gemini),
    ] {
        assert_eq!(provider_for_executable(Path::new(name)), Some(provider));
    }
    #[cfg(not(windows))]
    for name in [
        "CODEX",
        "codex.exe",
        "claude.exe",
        "opencode.exe",
        "AGY",
        "agy.exe",
        "antigravity.exe",
    ] {
        assert_eq!(provider_for_executable(Path::new(name)), None);
    }
}

#[test]
fn stored_provider_fences_cas_and_same_text_noop_without_rewriting_neighbors() {
    let (_temp, db) = tests::fixture();
    single_team::ensure_pool(&db).unwrap();
    let before = single_team::read(&db).unwrap();
    single_team::assign_for_executable(&db, 4, &before[4], 1, "same", Path::new("codex")).unwrap();
    single_team::assign_for_executable(&db, 5, &before[5], 1, "same", Path::new("claude")).unwrap();
    let bound = single_team::read(&db).unwrap();
    assert_eq!(bound[4].provider, SessionProvider::Codex);
    assert_eq!(bound[5].provider, SessionProvider::Claude);
    assert_eq!(bound[4].session, bound[5].session);
    assert_eq!(&bound[..4], &before[..4]);
    let mut stale = bound[5].clone();
    stale.provider = SessionProvider::Codex;
    assert!(single_team::assign(&db, 5, &stale, 1, "same").is_err());
    assert!(single_team::assign(&db, 5, &bound[5], 1, "same").is_err());
    assert!(bind(&db, 5, "same", "new").is_err());
    assert!(
        single_team::assign_for_executable(&db, 6, &bound[6], 1, "same", Path::new("claude"))
            .is_err()
    );
    assert!(single_team::assign_for_executable(
        &db,
        6,
        &bound[6],
        1,
        "different",
        Path::new("unknown")
    )
    .is_err());
    assert_eq!(single_team::read(&db).unwrap(), bound);
    single_team::ensure_pool(&db).unwrap();
    assert_eq!(single_team::read(&db).unwrap(), bound);

    // An archived binding still reserves the same provider/session pair.
    let mut tx = BinaryDbWriteTxn::begin(&db, BinaryDbCommandScope::General).unwrap();
    let mut bytes = agents_file().layout_id().to_le_bytes().to_vec();
    for i in 0..single_team::ROSTER.len() as u32 {
        let mut row = tx.read_record(agents_file(), i).unwrap();
        if i == 5 {
            row[0] = 128;
        }
        bytes.extend(row);
    }
    tx.commit_with_atomic_file_replacement(agents_file(), &bytes, "archive-fixture")
        .unwrap();
    drop(tx);
    assert!(
        single_team::assign_for_executable(&db, 6, &bound[6], 1, "same", Path::new("claude"))
            .is_err()
    );
}

#[test]
fn gemini_agy_provider_byte_four_binds_reopens_and_enforces_uniqueness() {
    let (temp, db) = tests::fixture();
    single_team::ensure_pool(&db).unwrap();
    let before = single_team::read(&db).unwrap();
    single_team::assign_for_executable(&db, 6, &before[6], 1, "same", Path::new("agy")).unwrap();
    assert_eq!(agent_bytes(&db)[0][4 + 6 * 16 + 1], 4);
    let restarted = reopen(&db, &temp);
    let bound = single_team::read(&restarted).unwrap();
    assert_eq!(bound[6].provider, SessionProvider::Gemini);
    assert_eq!(bound[6].session, "same");
    assert_eq!(bound[6].role, Some(1));
    assert!(single_team::assign_for_executable(
        &restarted,
        7,
        &bound[7],
        1,
        "same",
        Path::new("Antigravity")
    )
    .is_err());
    single_team::assign_for_executable(
        &restarted,
        7,
        &bound[7],
        1,
        "other-gemini",
        Path::new("Antigravity"),
    )
    .unwrap();
    let updated = single_team::read(&restarted).unwrap();
    assert_eq!(updated[7].provider, SessionProvider::Gemini);
    assert_eq!(agent_bytes(&restarted)[0][4 + 7 * 16 + 1], 4);
}
