use super::*;
#[path = "../template_pack.rs"]
mod packer;

#[test]
fn deterministic_level_three_pack_round_trips_every_document_and_both_members() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let first = packer::build(root).unwrap();
    let second = packer::build(root).unwrap();
    assert_eq!(first.compressed, second.compressed);
    assert_eq!(first.compressed, PACKED);
    assert_eq!(first.raw_sha256, RAW_SHA256);
    assert_eq!(first.raw_len, RAW_LEN);
    assert_eq!(COMPRESSION_LEVEL, 3);
    assert_eq!(first.document_bytes, DOCUMENT_BYTES);
    assert_eq!(first.seed_bytes, SEED_BYTES);
    assert_eq!(first.inputs.len(), 97);
    let resource = templates().unwrap();
    assert!(std::ptr::eq(resource, templates().unwrap()));
    for file in &resource.files {
        let input = root
            .join("resources/team_templates")
            .join(format!("{}.in", file.path));
        assert_eq!(
            std::fs::read(input).unwrap(),
            file.body.as_bytes(),
            "{}",
            file.path
        );
    }
    let normal = ait_core::agent_binary_db::single_team::pristine::generate().unwrap();
    assert_eq!(resource.pool.agents(), normal.agents());
    assert_eq!(resource.pool.payload(), normal.payload());
    println!("documents={} document_bytes={} seed_bytes={} raw_resource_bytes={} compressed_bytes={} level={}",resource.files.len(),DOCUMENT_BYTES,SEED_BYTES,RAW_LEN,PACKED.len(),COMPRESSION_LEVEL);
}

fn raw_value() -> serde_json::Value {
    serde_json::from_slice(&zstd::bulk::decompress(PACKED, RAW_LEN).unwrap()).unwrap()
}

#[test]
fn shipped_links_resolve_to_manifest_keys_including_windows_separator_regression() {
    let resource = templates().unwrap();
    let paths: BTreeSet<_> = resource
        .files
        .iter()
        .map(|file| file.path.as_str())
        .collect();
    let source = "company_roles/README.md";
    assert!(!paths.contains(r"industries\0_default.md"));
    #[cfg(windows)]
    assert_eq!(
        Path::new("industries")
            .join("0_default.md")
            .to_str()
            .unwrap(),
        r"industries\0_default.md"
    );
    for (target, expected) in [
        ("../industries/0_default.md", "industries/0_default.md"),
        ("erp-evidence.md", "company_roles/erp-evidence.md"),
        ("./erp-evidence.md", "company_roles/erp-evidence.md"),
        (
            "../industries/../industries/0_default.md",
            "industries/0_default.md",
        ),
    ] {
        let key = resolve_packaged_link(source, target).unwrap();
        assert_eq!(key, expected);
        assert!(paths.contains(key.as_str()));
        assert!(!key.contains('\\'));
    }
    let mut count = 0;
    for file in resource.files.iter().filter(|file| {
        file.path.starts_with("company_roles/")
            || file.path.starts_with("industries/")
            || file.path == "rust/agent_teams.md"
    }) {
        for link in file.body.split("](").skip(1) {
            let target = link
                .split(')')
                .next()
                .unwrap()
                .split('#')
                .next()
                .unwrap()
                .replace("%20", " ");
            if target.is_empty() || target.starts_with("https:") {
                continue;
            }
            if file.path == "rust/agent_teams.md" && target == "../../AGENTS.md" {
                continue;
            }
            let key = resolve_packaged_link(&file.path, &target).unwrap();
            assert!(
                paths.contains(key.as_str())
                    || (target.ends_with('/')
                        && paths
                            .iter()
                            .any(|path| path.starts_with(&format!("{key}/")))),
                "{} -> {target} -> {key}",
                file.path
            );
            assert!(!key.contains('\\'));
            count += 1;
        }
    }
    assert_eq!(count, 191);
}

#[test]
fn compact_reference_decode_requires_shipped_targets_or_its_generated_workflow() {
    for (target, expected_error) in [
        ("../industries/0_default.md", None),
        ("../industries/", None),
        ("../roles/", None),
        ("../../AGENTS.md", None),
        ("../../AGENTS.md#workflow", None),
        ("../engineering_plan.md", Some("Unresolved packaged link")),
        (
            "./provider_session_transport.md",
            Some("Unresolved packaged link"),
        ),
        ("../missing/", Some("Unresolved packaged link")),
        ("../../missing.md", Some("escapes documents")),
        ("../../../AGENTS.md", Some("escapes documents")),
        (r"..\..\AGENTS.md", Some("Invalid packaged document link")),
    ] {
        let mut value = raw_value();
        let source = value["files"]
            .as_array_mut()
            .unwrap()
            .iter_mut()
            .find(|file| file["path"] == "rust/agent_teams.md")
            .unwrap();
        source["body"] = format!("# Compact Reference\n\n[target]({target})\n").into();
        let (bytes, integrity) = encode(&value);
        let result = decode(&bytes, integrity);
        if let Some(expected) = expected_error {
            let error = result.err().unwrap_or_else(|| panic!("accepted {target}"));
            assert!(error.contains(expected), "{target}: {error}");
        } else {
            assert!(result.is_ok(), "rejected compact reference link {target}");
        }
    }
}

#[test]
fn complete_decode_accepts_relative_links_and_rejects_escape_invalid_or_missing_targets() {
    for (target, expected_error) in [
        ("../industries/0_default.md#selection", None),
        ("erp-evidence.md", None),
        ("../roles/55_Process%20Engineer.md", None),
        ("../../outside.md", Some("escapes documents")),
        ("../../AGENTS.md", Some("escapes documents")),
        ("../industries/../../outside.md", Some("escapes documents")),
        (
            "/industries/0_default.md",
            Some("Invalid packaged document link"),
        ),
        (
            r"..\industries\0_default.md",
            Some("Invalid packaged document link"),
        ),
        (
            "C:/industries/0_default.md",
            Some("Invalid packaged document link"),
        ),
        (
            "//server/share/default.md",
            Some("Invalid packaged document link"),
        ),
        ("../industries/missing.md", Some("Unresolved packaged link")),
        ("missing.md", Some("Unresolved packaged link")),
    ] {
        let mut value = raw_value();
        let source = value["files"]
            .as_array_mut()
            .unwrap()
            .iter_mut()
            .find(|file| file["path"] == "company_roles/README.md")
            .unwrap();
        source["body"] = format!("# Catalog\n\n[target]({target})\n").into();
        let (bytes, integrity) = encode(&value);
        let result = decode(&bytes, integrity);
        if let Some(expected) = expected_error {
            let error = result.err().unwrap_or_else(|| panic!("accepted {target}"));
            assert!(error.contains(expected), "{target}: {error}");
        } else {
            assert!(result.is_ok(), "rejected shipped link {target}");
        }
    }
}
fn encode(value: &serde_json::Value) -> (Vec<u8>, Integrity) {
    let raw = serde_json::to_vec(value).unwrap();
    let bytes = zstd::bulk::compress(&raw, 3).unwrap();
    let integrity = Integrity {
        raw_len: raw.len(),
        raw_sha: Sha256::digest(raw).into(),
        pack_sha: Sha256::digest(&bytes).into(),
    };
    (bytes, integrity)
}
#[test]
fn complete_validation_rejects_malformed_documents_links_and_mismatched_pool() {
    let original = raw_value();
    for case in 0..11 {
        let mut value = original.clone();
        match case {
            0 => {
                value["version"] = 2.into();
            }
            1 => {
                value["files"].as_array_mut().unwrap().pop();
            }
            2 => {
                value["files"][1] = value["files"][0].clone();
            }
            3 => {
                value["files"][0]["path"] = "../escape.md".into();
            }
            4 => {
                value["files"][0]["body"] = "# Catalog\n[missing](../roles/999_Missing.md)".into();
            }
            5 => {
                value["files"]
                    .as_array_mut()
                    .unwrap()
                    .iter_mut()
                    .find(|file| file["path"] == "roles/0_Project Manager.md")
                    .unwrap()["body"] = "# Wrong [plan-ref: agent-teams/role/81]".into();
            }
            6 => {
                value["seeds"]
                    .as_object_mut()
                    .unwrap()
                    .remove("agents_payload.bin");
            }
            7 => {
                value["seeds"]["agents.bin"][4] = 128.into();
            }
            8 => {
                value["seeds"]["agents_payload.bin"]
                    .as_array_mut()
                    .unwrap()
                    .pop();
            }
            9 => {
                value["seeds"]["agents.bin"][8] = 255.into();
            }
            10 => {
                value["unexpected"] = true.into();
            }
            _ => unreachable!(),
        }
        let (bytes, integrity) = encode(&value);
        assert!(
            decode(&bytes, integrity).is_err(),
            "accepted malformed case {case}"
        );
    }
}

#[test]
fn damaged_truncated_oversized_or_wrong_digest_resource_fails_and_failure_is_cached() {
    let resource = damaged_for_test();
    let first = resource.get().err().unwrap();
    assert_eq!(resource.get().err().unwrap(), first);
    assert!(resource.decoded.get().unwrap().is_err());
    for bytes in [
        Vec::new(),
        vec![0; PACKED.len()],
        {
            let mut bytes = PACKED.to_vec();
            bytes[100] ^= 1;
            bytes
        },
        {
            let mut bytes = PACKED.to_vec();
            bytes.push(0);
            bytes
        },
    ] {
        assert!(decode(&bytes, RESOURCE.integrity).is_err());
    }
    for integrity in [
        Integrity {
            raw_len: MAX_RAW_LEN + 1,
            ..RESOURCE.integrity
        },
        Integrity {
            raw_len: 1,
            ..RESOURCE.integrity
        },
        Integrity {
            raw_sha: [0; 32],
            ..RESOURCE.integrity
        },
    ] {
        assert!(decode(PACKED, integrity).is_err());
    }
}
