use super::provider_conversion_tests::{FailPayloadSync, FailPublishedAgentRoot};
use super::provider_tests::{agent_bytes, legacy_pool, reopen};
use super::*;
use std::path::Path;

#[test]
fn fresh_pool_has_100_unbound_seats_and_the_last_seat_can_be_assigned() {
    let (_temp, db) = tests::fixture();
    single_team::ensure_pool(&db).unwrap();
    let agents = single_team::read(&db).unwrap();
    assert_eq!(agents.len(), 100);
    assert_eq!(agents[99].name, "Ada Yonath");
    assert!(agents
        .iter()
        .all(|a| !a.archived && a.role.is_none() && a.session.is_empty()));
    let initial = agent_bytes(&db);
    assert_eq!(initial[0][..4], 2u32.to_le_bytes());
    assert_eq!(initial[1][..4], 1u32.to_le_bytes());
    single_team::ensure_pool(&db).unwrap();
    assert_eq!(agent_bytes(&db), initial);
    single_team::assign_for_executable(
        &db,
        99,
        &agents[99],
        1,
        "last-opencode",
        Path::new("opencode"),
    )
    .unwrap();
    let current = single_team::read(&db).unwrap();
    assert_eq!(current[99].provider, SessionProvider::OpenCode);
    assert_eq!(current[99].session, "last-opencode");
    assert_eq!(&current[..99], &agents[..99]);
    let committed = agent_bytes(&db);
    assert!(single_team::assign(&db, 100, &agents[99], 1, "overflow").is_err());
    assert_eq!(agent_bytes(&db), committed);
}

#[test]
fn growth_preserves_custom_legacy_prefix_and_reads_and_assignment_noops_do_not_grow() {
    let (temp, db) = legacy_pool(50);
    let before = agent_bytes(&db);
    let agents = single_team::read(&db).unwrap();
    assert_eq!(agents.len(), 50);
    single_team::assign(&db, 0, &agents[0], 0, "same").unwrap();
    assert_eq!(agent_bytes(&db), before);
    single_team::ensure_pool(&db).unwrap();
    let grown = agent_bytes(&db);
    assert_eq!(&grown[0][..before[0].len()], &before[0]);
    assert_eq!(&grown[1][..before[1].len()], &before[1]);
    let current = single_team::read(&reopen(&db, &temp)).unwrap();
    assert_eq!(&current[..50], &agents);
    assert_eq!(current[4].name, current[5].name);
    assert!(current[50..].iter().enumerate().all(|(i, a)| {
        a.name == single_team::ROSTER[i + 50]
            && !a.archived
            && a.role.is_none()
            && a.session.is_empty()
    }));
    assert_eq!(current.len(), 100);
    single_team::ensure_pool(&db).unwrap();
    assert_eq!(agent_bytes(&db), grown);

    let (_temp, oversized) = legacy_pool(101);
    let before = agent_bytes(&oversized);
    assert!(single_team::read(&oversized)
        .unwrap_err()
        .to_string()
        .contains("exceeds 100"));
    assert!(single_team::ensure_pool(&oversized)
        .unwrap_err()
        .to_string()
        .contains("exceeds 100"));
    assert!(single_team::assign(&oversized, 0, &agents[0], 1, "new")
        .unwrap_err()
        .to_string()
        .contains("exceeds 100"));
    assert_eq!(agent_bytes(&oversized), before);
}

#[test]
fn growth_preserves_all_literal_layout2_providers_and_archived_rows() {
    let (_temp, db) = legacy_pool(50);
    let old = single_team::read(&db).unwrap();
    single_team::assign_for_executable(&db, 3, &old[3], 1, "opencode", Path::new("opencode"))
        .unwrap();
    let before = agent_bytes(&db);
    let agents = single_team::read(&db).unwrap();
    assert_eq!(agents[0].provider, SessionProvider::Codex);
    assert_eq!(agents[1].provider, SessionProvider::Claude);
    assert_eq!(agents[3].provider, SessionProvider::OpenCode);
    assert!(agents[2].archived);
    single_team::ensure_pool(&db).unwrap();
    let grown = agent_bytes(&db);
    assert_eq!(&grown[0][..before[0].len()], &before[0]);
    assert_eq!(&grown[1][..before[1].len()], &before[1]);
    assert_eq!(&single_team::read(&db).unwrap()[..50], &agents);
}

#[test]
fn interrupted_growth_reconciles_old_or_complete_root_without_duplicate_seats() {
    let (temp, db) = legacy_pool(50);
    let before = agent_bytes(&db);
    let write = BinaryDbWriteTxn::begin_with_fsync_policy(
        &db,
        BinaryDbCommandScope::General,
        FailPayloadSync,
    )
    .unwrap();
    assert!(single_team::ensure_pool_under_write(write).is_err());
    assert_eq!(agent_bytes(&db), before);
    assert_eq!(single_team::read(&reopen(&db, &temp)).unwrap().len(), 50);

    let write = BinaryDbWriteTxn::begin_with_fsync_policy(
        &db,
        BinaryDbCommandScope::General,
        FailPublishedAgentRoot {
            root: db.authority_root().as_path().into(),
            layout: 1,
            count: 100,
        },
    )
    .unwrap();
    let error = single_team::ensure_pool_under_write(write).unwrap_err();
    assert!(error.to_string().contains("may already be committed"));
    let restarted = reopen(&db, &temp);
    assert_eq!(single_team::read(&restarted).unwrap().len(), 100);
    let committed = agent_bytes(&restarted);
    single_team::ensure_pool(&restarted).unwrap();
    assert_eq!(agent_bytes(&restarted), committed);
}

#[test]
fn concurrent_growth_serializes_and_appends_each_missing_seat_once() {
    use std::{
        sync::{Arc, Barrier},
        thread,
    };
    let (_temp, db) = legacy_pool(50);
    let db = Arc::new(db);
    let barrier = Arc::new(Barrier::new(3));
    let workers = (0..2)
        .map(|_| {
            let db = Arc::clone(&db);
            let barrier = Arc::clone(&barrier);
            thread::spawn(move || {
                barrier.wait();
                single_team::ensure_pool(db.as_ref())
            })
        })
        .collect::<Vec<_>>();
    barrier.wait();
    for worker in workers {
        worker.join().unwrap().unwrap();
    }
    assert_eq!(single_team::read(db.as_ref()).unwrap().len(), 100);
    let concurrent = agent_bytes(db.as_ref());
    let (_serial_temp, serial) = legacy_pool(50);
    single_team::ensure_pool(&serial).unwrap();
    assert_eq!(concurrent, agent_bytes(&serial));
}

#[test]
fn historical_source_frozen_conversion_cannot_shrink_a_current_100_seat_pool() {
    use crate::binary_db::{AuthorityId, LocalStateScope, REPOSITORY_BINARY_DB_BIN_PATHS};
    use crate::binary_db_generation::{stage_agent_pool_50, AgentPool50Options};
    let temp = tempfile::TempDir::new().unwrap();
    let root = temp.path().join("ait-core");
    let authority = root.join(".ait/binary-db");
    std::fs::create_dir_all(&authority).unwrap();
    let db = LocalBinaryDbFs::new(
        authority.clone(),
        root.clone(),
        AuthorityId::new("local:ait-core"),
        LocalStateScope::Repository,
    )
    .with_declared_bin_paths(REPOSITORY_BINARY_DB_BIN_PATHS);
    single_team::ensure_pool(&db).unwrap();
    for leaf in [
        "agent_roles.bin",
        "agent_teams.bin",
        "agent_teams_payload.bin",
        "agent_team_membership.bin",
    ] {
        std::fs::write(authority.join(leaf), 1u32.to_le_bytes()).unwrap();
    }
    let before = agent_bytes(&db);
    let output = temp.path().join("historical-conversion");
    let error = stage_agent_pool_50(AgentPool50Options {
        repo_root: root,
        output_root: output.clone(),
    })
    .unwrap_err();
    assert!(error.contains("differs from both authorized source and validated target"));
    assert!(!output.exists());
    assert_eq!(agent_bytes(&db), before);
    assert_eq!(single_team::read(&db).unwrap().len(), 100);
}

// Resolve the actual default roster's abbreviated/alternate spellings before
// checking people. This is a roster audit, not a restriction on custom names.
fn canonical_person(name: &str) -> String {
    let normalized = name
        .chars()
        .flat_map(char::to_lowercase)
        .filter_map(|c| match c {
            'á' | 'à' | 'ä' => Some('a'),
            'é' | 'è' | 'ë' => Some('e'),
            'í' | 'ì' | 'ï' => Some('i'),
            'ó' | 'ò' | 'ö' => Some('o'),
            'ú' | 'ù' | 'ü' => Some('u'),
            'ł' => Some('l'),
            c if c.is_ascii_alphanumeric() => Some(c),
            _ => None,
        })
        .collect::<String>();
    match normalized.as_str() {
        "newton" => "isaacnewton",
        "einstein" => "alberteinstein",
        "maxwell" => "jamesclerkmaxwell",
        "curie" | "mariecurie" | "mariesklodowskacurie" => "mariesklodowskacurie",
        "feynman" | "richardfeynman" => "richardphillipsfeynman",
        "faraday" => "michaelfaraday",
        "noether" => "emmynoether",
        "jjthomson" => "josephjohnthomson",
        "lordkelvin" | "kelvin" => "williamthomson",
        "robertoppenheimer" | "jrobertoppenheimer" => "juliusrobertoppenheimer",
        "wilhelmrontgen" | "wilhelmconradrontgen" => "wilhelmconradroentgen",
        "mariagoppertmayer" => "mariagoeppertmayer",
        "sinitirotomonaga" => "shinichirotomonaga",
        _ => &normalized,
    }
    .to_owned()
}

#[test]
fn actual_default_roster_has_100_distinct_display_names_and_canonical_people() {
    let names = single_team::ROSTER.iter().copied().collect::<BTreeSet<_>>();
    let people = single_team::ROSTER
        .iter()
        .map(|name| canonical_person(name))
        .collect::<BTreeSet<_>>();
    assert_eq!(single_team::ROSTER.len(), 100);
    assert_eq!(names.len(), 100);
    assert_eq!(people.len(), 100);
    assert_eq!(
        canonical_person("Curie"),
        canonical_person("Marie Skłodowska-Curie")
    );
    assert_eq!(canonical_person("Curie"), canonical_person("Marie Curie"));
    assert_ne!(canonical_person("Curie"), canonical_person("Pierre Curie"));
    assert_eq!(
        canonical_person("William Thomson"),
        canonical_person("Lord Kelvin")
    );
    assert_ne!(
        canonical_person("William Thomson"),
        canonical_person("J. J. Thomson")
    );
    assert_eq!(
        canonical_person("Noether"),
        canonical_person("Emmy Noether")
    );
    assert_eq!(
        canonical_person("Henri Poincare"),
        canonical_person("Henri Poincaré")
    );
    assert_eq!(
        canonical_person("Sin-Itiro Tomonaga"),
        canonical_person("Shinichiro Tomonaga")
    );
}
