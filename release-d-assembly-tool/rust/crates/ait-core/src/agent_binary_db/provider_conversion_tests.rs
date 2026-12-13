use super::provider_tests::{agent_bytes, legacy_pool, published_reader, reopen};
use super::*;
use crate::binary_db::{BinaryDbError, BinaryDbStdFsyncPolicy};
use std::{fs, path::Path};

#[test]
fn declared_legacy_conversion_preserves_keys_payloads_and_archived_bindings() {
    let (temp, db) = legacy_pool(100);
    let before = agent_bytes(&db);
    let agents = single_team::read(&db).unwrap();
    assert_eq!(agents[1].provider, SessionProvider::Claude);
    assert!(agents[2].archived);
    // The actual published descriptor admits this header; its decoder rejects
    // the later development Claude bit, which never meant OpenCode in layout 1.
    let old = BinaryDbReadTxn::new(&db);
    assert_eq!(
        old.record_count(published_reader::agents_file()).unwrap(),
        100
    );
    let codex = old.read_record(published_reader::agents_file(), 0).unwrap();
    let (offset, len) = locator(&codex).unwrap();
    assert!(published_reader::Agent::decode(
        &codex,
        &old.read_payload(payload_file(), offset, len).unwrap()
    )
    .is_ok());
    drop(old);

    single_team::ensure_pool(&db).unwrap();
    single_team::assign(&db, 0, &agents[0], 0, "same").unwrap();
    assert_eq!(agent_bytes(&db), before);
    let mut stale = agents[0].clone();
    stale.name = "stale".into();
    assert!(single_team::assign(&db, 0, &stale, 1, "same").is_err());
    assert!(single_team::assign_for_executable(
        &db,
        3,
        &agents[3],
        1,
        "retained-claude",
        Path::new("claude")
    )
    .is_err());
    assert_eq!(agent_bytes(&db), before);

    // A real role write activates layout 2 in the same single-file publication.
    single_team::assign(&db, 0, &agents[0], 1, "same").unwrap();
    let mut exact = before[0].clone();
    exact[..4].copy_from_slice(&2u32.to_le_bytes());
    for row in exact[4..]
        .as_chunks_mut::<16>()
        .0
        .iter_mut()
        .map(|row| row.as_mut_slice())
    {
        if row[1] == 3 {
            row[1] = 2;
        }
    }
    exact[16..20].copy_from_slice(&2u32.to_le_bytes());
    assert_eq!(agent_bytes(&db), [exact, before[1].clone()]);
    let current = single_team::read(&db).unwrap();
    assert_eq!(&current[1..], &agents[1..]);
    assert_eq!(current[0].session, agents[0].session);
    assert_eq!(current[0].role, Some(1));

    let restarted = reopen(&db, &temp);
    assert_eq!(single_team::read(&restarted).unwrap(), current);
    let old = BinaryDbReadTxn::new(&restarted);
    assert_eq!(
        old.record_count(published_reader::agents_file())
            .unwrap_err()
            .kind(),
        BinaryDbErrorKind::LayoutMismatch
    );
    drop(old);

    // The identical textual ID may belong to a different provider. Layout-2
    // OpenCode byte 3 survives restart/retry rather than being converted again.
    single_team::assign_for_executable(
        &restarted,
        3,
        &current[3],
        1,
        "same",
        Path::new("opencode"),
    )
    .unwrap();
    let bound = single_team::read(&restarted).unwrap();
    assert_eq!(bound[3].provider, SessionProvider::OpenCode);
    assert_eq!(agent_bytes(&restarted)[0][4 + 3 * 16 + 1], 3);
    let committed = agent_bytes(&restarted);
    let restarted_again = reopen(&db, &temp);
    single_team::assign_for_executable(
        &restarted_again,
        3,
        &bound[3],
        1,
        "same",
        Path::new("opencode"),
    )
    .unwrap();
    assert!(single_team::assign_for_executable(
        &restarted_again,
        4,
        &bound[4],
        1,
        "same",
        Path::new("opencode")
    )
    .is_err());
    assert!(single_team::assign_for_executable(
        &restarted_again,
        3,
        &current[3],
        1,
        "same",
        Path::new("opencode")
    )
    .is_err());
    assert_eq!(agent_bytes(&restarted_again), committed);
}

#[test]
fn malformed_legacy_bindings_never_publish_conversion_or_salvage_reserved_values() {
    for meta in [2, 5, 128] {
        let (_temp, db) = legacy_pool(100);
        let agents = single_team::read(&db).unwrap();
        let mut bytes = agent_bytes(&db)[0].clone();
        bytes[4 + 16 + 1] = meta;
        fs::write(db.authority_root().as_path().join("agents.bin"), bytes).unwrap();
        let corrupt = agent_bytes(&db);
        assert!(single_team::read(&db).is_err());
        assert!(single_team::assign(&db, 0, &agents[0], 1, "new").is_err());
        assert_eq!(agent_bytes(&db), corrupt);
    }
}

#[test]
fn duplicate_retained_bindings_block_conversion_and_growth_before_publication() {
    let (_temp, db) = legacy_pool(50);
    let agents = single_team::read(&db).unwrap();
    let mut bytes = agent_bytes(&db)[0].clone();
    let retained = bytes[4 + 2 * 16..4 + 3 * 16].to_vec();
    bytes[4 + 3 * 16..4 + 4 * 16].copy_from_slice(&retained);
    std::fs::write(db.authority_root().as_path().join("agents.bin"), bytes).unwrap();
    let invalid = agent_bytes(&db);
    assert!(single_team::assign(&db, 0, &agents[0], 1, "new").is_err());
    assert!(single_team::ensure_pool(&db).is_err());
    assert_eq!(agent_bytes(&db), invalid);
}

pub(super) struct FailPayloadSync;
impl BinaryDbFsyncPolicy for FailPayloadSync {
    fn sync_file(&self, path: &Path) -> StoreResult<()> {
        if path.file_name().unwrap() == "agents_payload.bin" {
            return Err(BinaryDbError::new(
                BinaryDbErrorKind::Io,
                "injected payload sync failure",
            ));
        }
        BinaryDbStdFsyncPolicy.sync_file(path)
    }
    fn sync_directory(&self, path: &Path) -> StoreResult<()> {
        BinaryDbStdFsyncPolicy.sync_directory(path)
    }
}

pub(super) struct FailPublishedAgentRoot {
    pub root: std::path::PathBuf,
    pub layout: u32,
    pub count: usize,
}
impl BinaryDbFsyncPolicy for FailPublishedAgentRoot {
    fn sync_file(&self, path: &Path) -> StoreResult<()> {
        BinaryDbStdFsyncPolicy.sync_file(path)
    }
    fn sync_directory(&self, path: &Path) -> StoreResult<()> {
        if path == self.root {
            let bytes = fs::read(path.join("agents.bin")).unwrap_or_default();
            if bytes.len() == 4 + self.count * 16 && bytes[..4] == self.layout.to_le_bytes() {
                return Err(BinaryDbError::new(
                    BinaryDbErrorKind::Io,
                    "injected publication sync failure",
                ));
            }
        }
        BinaryDbStdFsyncPolicy.sync_directory(path)
    }
}

#[test]
fn conversion_failure_before_and_after_publication_reconciles_after_restart() {
    let (temp, db) = legacy_pool(100);
    let before = agent_bytes(&db);
    let agents = single_team::read(&db).unwrap();
    let write = BinaryDbWriteTxn::begin_with_fsync_policy(
        &db,
        BinaryDbCommandScope::General,
        FailPayloadSync,
    )
    .unwrap();
    assert!(single_team::assign_under_write(
        write,
        0,
        &agents[0],
        1,
        "new",
        SessionProvider::Codex
    )
    .is_err());
    assert_eq!(agent_bytes(&db), before);
    assert_eq!(single_team::read(&reopen(&db, &temp)).unwrap(), agents);

    let write = BinaryDbWriteTxn::begin_with_fsync_policy(
        &db,
        BinaryDbCommandScope::General,
        FailPublishedAgentRoot {
            root: db.authority_root().as_path().into(),
            layout: 2,
            count: 100,
        },
    )
    .unwrap();
    let error =
        single_team::assign_under_write(write, 0, &agents[0], 1, "new", SessionProvider::Codex)
            .unwrap_err();
    assert!(error.to_string().contains("may already be committed"));
    let restarted = reopen(&db, &temp);
    let current = single_team::read(&restarted).unwrap();
    assert_eq!(current[0].session, "new");
    assert_eq!(current[1].provider, SessionProvider::Claude);
    assert_eq!(agent_bytes(&restarted)[0][..4], 2u32.to_le_bytes());
    let committed = agent_bytes(&restarted);
    assert!(single_team::assign(&restarted, 0, &agents[0], 1, "new").is_err());
    single_team::assign(&restarted, 0, &current[0], 1, "new").unwrap();
    assert_eq!(agent_bytes(&restarted), committed);
}

#[test]
fn native_read_lock_fences_conversion_until_the_complete_legacy_view_is_released() {
    use std::{
        sync::{mpsc, Arc},
        thread,
        time::Duration,
    };
    let (_temp, db) = legacy_pool(100);
    let db = Arc::new(db);
    let agents = single_team::read(db.as_ref()).unwrap();
    let read = BinaryDbReadTxn::new(db.as_ref());
    assert_eq!(read.layout_id(published_reader::agents_file()).unwrap(), 1);
    let worker_db = Arc::clone(&db);
    let (sender, receiver) = mpsc::channel();
    let worker = thread::spawn(move || {
        sender
            .send(single_team::assign(
                worker_db.as_ref(),
                0,
                &agents[0],
                1,
                "same",
            ))
            .unwrap();
    });
    assert!(receiver.recv_timeout(Duration::from_millis(100)).is_err());
    assert_eq!(
        read.record_count(published_reader::agents_file()).unwrap(),
        100
    );
    drop(read);
    receiver
        .recv_timeout(Duration::from_secs(3))
        .unwrap()
        .unwrap();
    worker.join().unwrap();
    assert_eq!(agent_bytes(db.as_ref())[0][..4], 2u32.to_le_bytes());
}
