use super::*;

#[test]
fn foreign_secondary_source_requires_exact_native_mapping_and_immutable_metadata() {
    let f = fixture();
    let tasks = f.repo.task_store().unwrap();
    let content = f
        .repo
        .local_content_maintenance_store::<SNAPSHOT_BINARY_DB_WRITE_LAYOUT>()
        .unwrap();
    let capture = |line: &str, title: &str, parents: &[String]| {
        f.repo
            .line_store()
            .unwrap()
            .create_line(line, Some(&parents[0]), "2026-10-21T00:00:00Z")
            .unwrap();
        let task = TaskStore::create_task(
            &tasks,
            "fixture",
            title,
            "Keep exact source ownership",
            None,
            None,
            None,
            None,
        )
        .unwrap();
        let task = required_string_field(&task, "task_id").unwrap();
        let owner = SnapshotWorkflowBinding {
            task_id: task.clone(),
            change_id: String::new(),
            line_name: line.into(),
        };
        let snapshot = content
            .create_snapshot_content_with_workflow_binding(
                "fixture",
                line,
                parents,
                Some(title),
                true,
                SnapshotAuthoringOptions::default(),
                Some((&owner, "")),
            )
            .unwrap();
        (
            task,
            required_string_field(&snapshot, "snapshot_id").unwrap(),
        )
    };
    let (a_task, a) = capture("A", "Pinned A source", std::slice::from_ref(&f.base));
    tasks
        .finish_local_task(&a_task, &a, "A", Some(&f.base), None, None)
        .unwrap();
    let (integration, merged) = capture(
        "integration-feature",
        "Integrate A",
        &[f.original.clone(), a.clone()],
    );
    tasks
        .finish_local_task(&integration, &merged, "main", Some(&f.original), None, None)
        .unwrap();
    let (entries, _) = local_completion::workflow_local_history_entries(
        &f.repo,
        &integration,
        "main",
        &f.base,
        &merged,
    )
    .unwrap();
    let originals = entries
        .iter()
        .map(|entry| {
            let task = required_string_field(entry, "local_task_id").unwrap();
            let rows = tasks.completed_task_source_snapshots(&task).unwrap();
            (task, rows)
        })
        .collect();
    let record = content.snapshots().snapshot_by_id(&a).unwrap().unwrap();
    let root = content.snapshot_tree_root_locator(&a).unwrap();
    let row = json!({
        "snapshot_id":a,"repository_index":0,"repo_name":"fixture",
        "remote_head_history_boundary":false,"parent_snapshot_ids":record.parent_snapshot_ids,
        "parent_snapshot_id":f.base,"primary_parent_snapshot_id":f.base,
        "root_tree_pack_id":root.root_tree_pack_id,"root_entry_ordinal":root.root_entry_ordinal,
        "manifest_hash":record.manifest_hash,"message":record.message,"line_name":record.line_name,
        "snapshot_kind":record.snapshot_kind,"file_count":record.file_count,"total_bytes":record.total_bytes,
        "created_at":record.created_at,"workflow_owner":{"task_id":"RT-0009","change_ref":null},
    });
    let mut remote = AncestryRemote {
        rows: BTreeMap::from([(a.clone(), row.clone())]),
        reads: vec![],
    };
    let before = content.snapshots().list_line_snapshots().unwrap();
    let error = super::super::dependencies::verify(
        &f.repo,
        &f.remote,
        &mut remote,
        &entries,
        &originals,
        &f.base,
        &merged,
    )
    .unwrap_err();
    assert!(error.contains("UNMAPPED_INTEGRATION_SOURCE"), "{error}");
    assert!(remote.reads.is_empty());
    TaskStore::mark_task_published(&tasks, &a_task, Some("origin"), Some("RT-0009")).unwrap();
    let verified = super::super::dependencies::verify(
        &f.repo,
        &f.remote,
        &mut remote,
        &entries,
        &originals,
        &f.base,
        &merged,
    )
    .unwrap();
    assert_eq!(verified.keys().collect::<Vec<_>>(), vec![&a]);
    assert_eq!(verified[&a].parent_snapshot_ids, vec![f.base.clone()]);
    for (field, value) in [
        ("repository_index", json!(1)),
        (
            "workflow_owner",
            json!({"task_id":"RT-0010","change_ref":null}),
        ),
        (
            "workflow_owner",
            json!({"task_id":"RT-0009","change_ref":"RT-0009/C-01"}),
        ),
        ("manifest_hash", json!("0".repeat(64))),
        ("parent_snapshot_ids", json!([])),
        ("remote_head_history_boundary", json!(true)),
        ("created_at", json!("1")),
    ] {
        let mut invalid = row.clone();
        invalid[field] = value;
        remote.rows.insert(a.clone(), invalid);
        assert!(
            super::super::dependencies::verify(
                &f.repo,
                &f.remote,
                &mut remote,
                &entries,
                &originals,
                &f.base,
                &merged
            )
            .is_err(),
            "{field}"
        );
    }
    assert_eq!(content.snapshots().list_line_snapshots().unwrap(), before);
    assert_eq!(
        TaskStore::get_task(&tasks, &a_task).unwrap()["status"],
        "completed"
    );
}
