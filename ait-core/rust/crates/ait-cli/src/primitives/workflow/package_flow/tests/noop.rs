use super::*;

pub(super) fn empty_task(f: &Fixture) -> String {
    let task = TaskStore::create_task(
        &f.repo.task_store().unwrap(),
        "fixture",
        "Documentation",
        "Preserve its own receipt and Task identity",
        None,
        None,
        None,
        None,
    )
    .unwrap();
    required_string_field(&task, "task_id").unwrap()
}

fn finish_empty(f: &Fixture, id: &str, anchor: &str) {
    finish_empty_on(f, id, anchor, "main");
}

pub(super) fn finish_empty_on(f: &Fixture, id: &str, anchor: &str, target: &str) {
    f.repo
        .task_store()
        .unwrap()
        .finish_local_task(id, anchor, target, Some(anchor), None, None)
        .unwrap();
}

fn prepare(f: &Fixture, id: &str) -> Result<PreparedSource, String> {
    let entry = workflow_completed_local_entry_if_present(&f.repo, id, Some("origin"))?
        .ok_or("Missing fixture source")?;
    prepare_source_history_at_base(
        &f.repo,
        &f.remote,
        &entry,
        &f.base,
        None,
        Some("Publish original completed history"),
    )
}

#[test]
fn intermediate_noops_keep_native_receipt_order_and_distinct_mappings_after_restart() {
    let f = fixture();
    let first = empty_task(&f);
    let second = empty_task(&f);
    // Deliberately finish in reverse creation order within the same clock tick.
    finish_empty(&f, &second, &f.original);
    finish_empty(&f, &first, &f.original);
    let (last, revision) = replay::completed(&f, "last", &f.original, "last.txt", true, true);
    let tasks = f.repo.task_store().unwrap();
    let owner = tasks
        .snapshot_ownership_rows(std::slice::from_ref(&f.original))
        .unwrap();
    let receipt = tasks.local_task_receipt(&first).unwrap();
    let prepared = prepare(&f, &last).unwrap();
    let ids = [&f.id, &second, &first, &last];
    assert_eq!(
        prepared
            .mappings
            .iter()
            .map(|row| &row.local_task_id)
            .collect::<Vec<_>>(),
        ids
    );
    assert_eq!(prepared.manifest.revision_snapshot_id, revision);
    for i in [1, 2] {
        let entry = &prepared.manifest.history_entries[i];
        assert_eq!(entry["pre_land_target_snapshot_id"], f.original);
        assert_eq!(entry["landed_snapshot_id"], f.original);
        assert_eq!(entry["changes"], json!([]));
        assert_eq!(entry["snapshots"], json!([]));
        assert!(prepared.mappings[i].snapshots.is_empty());
        assert!(prepared.mappings[i].changes.is_empty());
    }
    assert_eq!(prepared.mappings[3].changes.len(), 1);
    assert_eq!(prepared.mappings[3].snapshots.len(), 2);
    assert_eq!(tasks.local_task_receipt(&first).unwrap(), receipt);
    assert_eq!(
        tasks
            .snapshot_ownership_rows(std::slice::from_ref(&f.original))
            .unwrap(),
        owner
    );
    assert_eq!(owner[0]["task_id"], f.id);
    let identity = PackageWorkflowExpectedIdentity {
        repository_index: 0,
        worker_job_index: 0,
        package_hash: prepared.package.package_hash,
        base_snapshot_id: f.base.clone(),
        revision_snapshot_id: revision,
    };
    // A later receipt at the old anchor cannot join an already pinned cohort.
    let later = empty_task(&f);
    finish_empty(&f, &later, &identity.revision_snapshot_id);
    let mut reopened = RepoRuntime::discover_from_path(f.temp.path()).unwrap();
    reopened.config.insert("repository_index".into(), json!(0));
    let (_, recovered) = recover_source_history(&reopened, &last, "origin", &identity).unwrap();
    assert_eq!(recovered, prepared.mappings);

    let entries = prepared
        .mappings
        .iter()
        .enumerate()
        .map(|(i, row)| {
            let remote = format!("RT-{:04}", i + 1);
            let changes = row
                .changes
                .iter()
                .map(|change| {
                    json!({"local_change_ref":change.local_change_ref,
                    "remote_change_ref":format!("{remote}/C-01")})
                })
                .collect::<Vec<_>>();
            json!({"local_task_id":row.local_task_id,"remote_task_id":remote,"changes":changes})
        })
        .collect::<Vec<_>>();
    let response = json!({"outcome":"confirmed","expected_identity":identity,
        "patchset_id":"RT-0004/P-01","submission_id":"RT-0004/L-01","entries":entries});
    let completion = PackageCompletion::from_value(&response, &identity, &recovered).unwrap();
    tasks
        .record_package_publication(&completion, &recovered)
        .unwrap();
    let reopened_tasks = reopened.task_store().unwrap();
    reopened_tasks
        .record_package_publication(&completion, &recovered)
        .unwrap();
    assert_eq!(
        TaskStore::get_task(&reopened_tasks, &first).unwrap()["published_task_id"],
        "RT-0003"
    );
    assert_eq!(
        TaskStore::get_task(&reopened_tasks, &second).unwrap()["published_task_id"],
        "RT-0002"
    );
    assert_eq!(reopened_tasks.local_task_receipt(&first).unwrap(), receipt);
    assert_eq!(
        reopened_tasks
            .snapshot_ownership_rows(std::slice::from_ref(&f.original))
            .unwrap(),
        owner
    );
    assert_eq!(
        TaskStore::get_task(&reopened_tasks, &later).unwrap()["publication_state"],
        "local_draft"
    );
    let mut aliased = response.clone();
    aliased["entries"][1]["remote_task_id"] = json!("RT-0001");
    assert!(PackageCompletion::from_value(&aliased, &identity, &recovered).is_err());
    let mut missing = response;
    missing["entries"].as_array_mut().unwrap().remove(1);
    assert!(PackageCompletion::from_value(&missing, &identity, &recovered).is_err());
}

#[test]
fn multiple_advancing_receipts_still_fail_with_an_intermediate_noop() {
    let f = fixture();
    let noop = empty_task(&f);
    finish_empty(&f, &noop, &f.original);
    let conflicting = empty_task(&f);
    f.repo
        .task_store()
        .unwrap()
        .finish_local_task(&conflicting, &f.original, "main", Some(&f.base), None, None)
        .unwrap();
    let (last, _) = replay::completed(&f, "last", &f.original, "last.txt", false, false);
    let error = prepare(&f, &last).err().unwrap();
    assert!(error.contains("ambiguous"), "{error}");
}

#[test]
fn noop_at_an_anchor_after_its_successor_is_rejected() {
    let f = fixture();
    let (_, middle) = replay::completed(&f, "middle", &f.original, "middle.txt", false, false);
    let misplaced = empty_task(&f);
    let error = f
        .repo
        .task_store()
        .unwrap()
        .finish_local_task(
            &misplaced,
            &f.original,
            "main",
            Some(&f.original),
            None,
            None,
        )
        .unwrap_err();
    assert!(error.to_string().contains("target changed"), "{error}");
    assert_eq!(
        local_line_head_snapshot_id(&f.repo, "main").unwrap(),
        Some(middle)
    );
}

#[test]
fn advancing_empty_source_does_not_gain_the_noop_exception() {
    let f = fixture();
    let id = empty_task(&f);
    fs::write(f.temp.path().join("unowned.txt"), "unowned").unwrap();
    let snapshot = f
        .repo
        .local_content_maintenance_store::<SNAPSHOT_BINARY_DB_WRITE_LAYOUT>()
        .unwrap()
        .create_snapshot_content_with_workflow_binding(
            "fixture",
            "main",
            std::slice::from_ref(&f.original),
            Some("Unowned"),
            false,
            SnapshotAuthoringOptions::default(),
            None,
        )
        .unwrap();
    let revision = required_string_field(&snapshot, "snapshot_id").unwrap();
    f.repo
        .task_store()
        .unwrap()
        .finish_local_task(&id, &revision, "main", Some(&f.original), None, None)
        .unwrap();
    let error = prepare(&f, &id).err().unwrap();
    assert!(
        error.contains("exact") || error.contains("fixed"),
        "{error}"
    );
}

#[test]
fn source_preflight_rejects_duplicate_and_aliased_noop_task_identities() {
    let f = fixture();
    let id = empty_task(&f);
    finish_empty(&f, &id, &f.original);
    let (last, revision) = replay::completed(&f, "last", &f.original, "last.txt", false, false);
    let (mut entries, _) = local_completion::workflow_local_history_entries(
        &f.repo, &last, "main", &f.base, &revision,
    )
    .unwrap();
    let mut duplicate = entries.clone();
    duplicate.insert(1, entries[1].clone());
    assert!(preflight_source_entries(&f.repo, &duplicate, false)
        .unwrap_err()
        .contains("repeat"));
    entries[0]["task"]["published_task_id"] = json!("RT-0001");
    entries[1]["task"]["published_task_id"] = json!("RT-0001");
    assert!(preflight_source_entries(&f.repo, &entries, false)
        .unwrap_err()
        .contains("alias"));
}
