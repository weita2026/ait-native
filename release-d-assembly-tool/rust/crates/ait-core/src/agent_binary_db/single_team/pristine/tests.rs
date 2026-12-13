use super::*;
use crate::agent_binary_db::{
    provider_conversion_tests::{FailPayloadSync, FailPublishedAgentRoot},
    provider_tests::{agent_bytes, legacy_pool, reopen},
    tests::fixture,
};

#[test]
fn deterministic_seed_matches_normal_initial_pool_and_publishes_exact_bytes() {
    let seed = generate().unwrap();
    let (_temp, normal) = fixture();
    super::super::ensure_pool(&normal).unwrap();
    assert_eq!(
        agent_bytes(&normal),
        [seed.agents().to_vec(), seed.payload().to_vec()]
    );
    let (_temp, fresh) = fixture();
    ensure_pool(&fresh, &seed).unwrap();
    assert_eq!(agent_bytes(&fresh), agent_bytes(&normal));
    assert_eq!(read(&fresh).unwrap(), read(&normal).unwrap());
    ensure_pool(&fresh, &seed).unwrap();
    assert_eq!(agent_bytes(&fresh), agent_bytes(&normal));
}

#[test]
fn malformed_or_mismatched_seed_pair_never_becomes_a_validated_seed() {
    let seed = generate().unwrap();
    for case in 0..10 {
        let mut agents = seed.agents().to_vec();
        let mut payload = seed.payload().to_vec();
        match case {
            0 => agents[0] = 1,
            1 => payload[0] = 2,
            2 => {
                agents.pop();
            }
            3 => agents[4] = 128,
            4 => agents[5] = 1,
            5 => agents[16] = 1,
            6 => agents[8] = 255,
            7 => payload[6] = b'X',
            8 => {
                payload.pop();
            }
            9 => payload.push(0),
            _ => unreachable!(),
        }
        assert!(
            PristinePoolSeed::from_bytes(agents, payload).is_err(),
            "case {case}"
        );
    }
}

#[test]
fn fresh_failures_before_and_after_publication_retry_without_duplicate_or_partial_pool() {
    let seed = generate().unwrap();
    let (temp, db) = fixture();
    let write = BinaryDbWriteTxn::begin_with_fsync_policy(
        &db,
        BinaryDbCommandScope::General,
        FailPayloadSync,
    )
    .unwrap();
    assert!(ensure_under_write(write, &seed).is_err());
    for leaf in ["agents.bin", "agents_payload.bin"] {
        assert!(!db.authority_root().as_path().join(leaf).exists());
    }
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
    assert!(ensure_under_write(write, &seed)
        .unwrap_err()
        .to_string()
        .contains("may already be committed"));
    let restarted = reopen(&db, &temp);
    assert_eq!(
        agent_bytes(&restarted),
        [seed.agents().to_vec(), seed.payload().to_vec()]
    );
    ensure_pool(&restarted, &seed).unwrap();
    assert_eq!(
        agent_bytes(&restarted),
        [seed.agents().to_vec(), seed.payload().to_vec()]
    );
}

#[test]
fn existing_custom_bound_archived_and_legacy_seats_use_normal_growth_and_remain_exact() {
    let seed = generate().unwrap();
    for count in [50, 100] {
        let (_temp, db) = legacy_pool(count);
        let before = agent_bytes(&db);
        let seats = read(&db).unwrap();
        ensure_pool(&db, &seed).unwrap();
        let after = agent_bytes(&db);
        assert_eq!(&after[0][..before[0].len()], before[0]);
        assert_eq!(&after[1][..before[1].len()], before[1]);
        assert_eq!(&read(&db).unwrap()[..count as usize], seats);
        assert_eq!(after[0][..4], 1u32.to_le_bytes());
    }
}

#[test]
fn incomplete_existing_pair_uses_recovery_instead_of_replacing_with_seed() {
    let seed = generate().unwrap();
    let (_temp, db) = fixture();
    let root = db.authority_root().as_path();
    let mut orphan = 1u32.to_le_bytes().to_vec();
    orphan.extend(b"retained orphan payload");
    std::fs::write(root.join("agents_payload.bin"), &orphan).unwrap();
    ensure_pool(&db, &seed).unwrap();
    assert_eq!(&agent_bytes(&db)[1][..orphan.len()], orphan);
    assert_ne!(agent_bytes(&db)[0], seed.agents());
    assert_eq!(read(&db).unwrap().len(), 100);

    let (_temp, db) = fixture();
    let root = db.authority_root().as_path();
    std::fs::write(root.join("agents.bin"), seed.agents()).unwrap();
    assert!(ensure_pool(&db, &seed).is_err());
    assert_eq!(
        std::fs::read(root.join("agents.bin")).unwrap(),
        seed.agents()
    );
    assert!(!root.join("agents_payload.bin").exists());
}

#[test]
fn concurrent_seed_initializers_publish_only_one_canonical_pool() {
    use std::{
        sync::{Arc, Barrier},
        thread,
    };
    let (_temp, db) = fixture();
    let db = Arc::new(db);
    let seed = Arc::new(generate().unwrap());
    let barrier = Arc::new(Barrier::new(3));
    let workers = (0..2)
        .map(|_| {
            let db = Arc::clone(&db);
            let seed = Arc::clone(&seed);
            let barrier = Arc::clone(&barrier);
            thread::spawn(move || {
                barrier.wait();
                ensure_pool(&db, &seed)
            })
        })
        .collect::<Vec<_>>();
    barrier.wait();
    for worker in workers {
        worker.join().unwrap().unwrap();
    }
    assert_eq!(
        agent_bytes(&db),
        [seed.agents().to_vec(), seed.payload().to_vec()]
    );
}
