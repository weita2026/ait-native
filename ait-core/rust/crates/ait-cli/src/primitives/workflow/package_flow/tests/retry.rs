use super::*;

#[test]
fn native_acceptance_without_packet_never_uses_summary_or_reconstructs_a_job() {
    for summary in [
        JsonValue::Null,
        json!(" Original description\n"),
        json!("ait-history-promotion/v1 {untrusted}"),
    ] {
        let f = fixture();
        let server = tiny_http::Server::http("127.0.0.1:0").unwrap();
        let remote = RemoteRow {
            url: format!("http://{}", server.server_addr()),
            ..f.remote.clone()
        };
        let receipt = json!({"repository_index":0,"task_id":"RT-0001","change_id":null,"change_ref":null,
            "submission_id":"RT-0001/L-01","patchset_id":"RT-0001/P-01","status":"succeeded",
            "target_line":"A","target_line_index":0,"mode":"direct","base_snapshot_id":f.base,
            "revision_snapshot_id":f.original,"landed_snapshot_id":f.original,"pre_land_target_snapshot_id":f.base,
            "created_at":"2026-10-20T00:00:00Z","updated_at":"2026-10-20T00:00:00Z"});
        let task = json!({"task_id":"RT-0001","successful_land":receipt});
        let land = receipt.clone();
        let patchset = json!({"repository_index":0,"patchset_index":9,"patchset_id":"RT-0001/P-01","task_id":"RT-0001",
            "base_snapshot_id":f.base,"revision_snapshot_id":f.original,"change_ref":null,"change_id":null,"summary":summary});
        let handle = std::thread::spawn(move || {
            let mut reads = Vec::new();
            for _ in 0..2 {
                let request = server
                    .recv_timeout(Duration::from_secs(5))
                    .unwrap()
                    .unwrap();
                assert_eq!(request.method().as_str(), "GET");
                let path = request.url().to_string();
                let response = if path.contains("/patchsets/") {
                    &patchset
                } else if path.contains("/lands/") {
                    &land
                } else {
                    panic!("Unexpected native read: {path}")
                };
                reads.push(path);
                request
                    .respond(
                        tiny_http::Response::from_string(response.to_string())
                            .with_status_code(200),
                    )
                    .unwrap();
            }
            reads
        });
        let mut client = PlanHttpClientManager::new(http_config(&f.repo, &remote)).unwrap();
        let result = super::super::retry::native_accepted_without_packet(
            &mut client,
            "fixture",
            0,
            &f.id,
            "RT-0001",
            task,
            None,
        )
        .unwrap();
        assert_eq!(result.get("expected_identity"), Some(&JsonValue::Null));
        assert_eq!(result["package_identity_verified"], false);
        assert_eq!(result["native_receipt"], receipt);
        assert_eq!(
            result["native_expected_identity"]["patchset_id"],
            "RT-0001/P-01"
        );
        assert!(result["native_expected_identity"]
            .get("package_hash")
            .is_none());
        assert!(result["native_expected_identity"]
            .get("worker_job_index")
            .is_none());
        assert_eq!(result["closeout_status"], "partial");
        assert!(handle
            .join()
            .unwrap()
            .iter()
            .all(|path| !path.contains("/worker-jobs/")));
    }
}
