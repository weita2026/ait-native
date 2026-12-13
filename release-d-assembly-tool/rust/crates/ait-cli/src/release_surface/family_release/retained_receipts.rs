use super::*;

const PUBLISHED_FROZEN_MANIFESTS: &[&[u8]] = &[include_bytes!(
    "../../../resources/releases/ait-native-v1.2.1.frozen.json"
)];

/// Read-only published evidence supplied beside the selected receipt directory.
/// Its source map is validated by the same parser as the current source map.
pub(super) struct RetainedPublication {
    frozen: JsonValue,
    family: FamilyReleaseManifest,
    authority: PublicGitSourceAuthority,
}

fn verify_published_frozen_identity(bytes: &[u8], frozen: &JsonValue) -> Result<(), String> {
    // This authority is compiled into the reviewed Core artifact. It cannot be
    // supplied or replaced alongside a receipt directory.
    let authority = parse_slice_value(
        include_bytes!("../../../resources/releases/published-family-authorities.json"),
        "Bundled published family authority must contain valid JSON",
    )?;
    if string_field(&authority, "schema").as_deref()
        != Some("ait.release.published-family-authorities/v1")
    {
        return Err("Bundled published family authority has an invalid contract.".to_string());
    }
    let digest = sha256_hex(bytes);
    if !PUBLISHED_FROZEN_MANIFESTS
        .iter()
        .any(|published| sha256_hex(published) == digest)
    {
        return Err(
            "Retained frozen manifest does not match an independently pinned published digest."
                .to_string(),
        );
    }
    let publications = authority["publications"]
        .as_array()
        .ok_or("Bundled published family authority lacks publications")?;
    let published = publications
        .iter()
        .find(|row| {
            string_field(row, "repository").as_deref() == Some(PUBLIC_SOURCE_IDENTITY)
                && string_field(row, "asset_name").as_deref()
                    == Some(FAMILY_FROZEN_MANIFEST_FILENAME)
                && string_field(row, "sha256").as_deref() == Some(digest.as_str())
        })
        .ok_or(
            "Retained frozen manifest does not match an independently pinned published digest.",
        )?;
    if ["release_id", "version", "tag"].iter().any(|field| {
        string_field(published, field).is_none()
            || string_field(published, field) != string_field(frozen, field)
    }) {
        return Err(
            "Retained frozen manifest differs from its pinned publication identity.".to_string(),
        );
    }
    Ok(())
}

impl RetainedPublication {
    pub(super) fn required_components(
        current: &FamilyReleaseManifest,
    ) -> Result<BTreeSet<String>, String> {
        let mut components = BTreeSet::new();
        if !current_package_description_required(&current.family.version)? {
            return Ok(components);
        }
        for bytes in PUBLISHED_FROZEN_MANIFESTS {
            let frozen = parse_slice_value(
                bytes,
                "Bundled published frozen manifest must contain valid JSON",
            )?;
            verify_published_frozen_identity(bytes, &frozen)?;
            let published = parse_family_release_manifest(&frozen["family"])?;
            for selected in &current.components {
                for prior in published.components.iter().filter(|prior| {
                    prior.id == selected.id && prior.source_repository == selected.source_repository
                }) {
                    if prior.version == selected.version
                        || prior.source_snapshot == selected.source_snapshot
                    {
                        if prior.version != selected.version
                            || prior.source_snapshot != selected.source_snapshot
                        {
                            return Err(format!(
                                "Published component {} version and source CMT are immutable.",
                                selected.id
                            ));
                        }
                        components.insert(selected.id.clone());
                    }
                }
            }
        }
        Ok(components)
    }

    pub(super) fn load(receipts_root: &Path) -> Result<Option<Self>, String> {
        let parent = receipts_root
            .parent()
            .ok_or("Receipt directory has no parent")?;
        let manifest_path = parent.join(FAMILY_FROZEN_MANIFEST_FILENAME);
        let mapping_path = parent.join(PUBLIC_SOURCE_MAPPING_FILENAME);
        let exists = |path: &Path| -> Result<bool, String> {
            match fs::symlink_metadata(path) {
                Ok(_) => Ok(true),
                Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(false),
                Err(error) => Err(io_error(error)),
            }
        };
        match (exists(&manifest_path)?, exists(&mapping_path)?) {
            (false, false) => return Ok(None),
            (true, true) => {}
            _ => return Err("Retained receipts require both the prior frozen manifest and source map beside receipts/.".to_string()),
        }
        let frozen_bytes = read_bounded_file(
            &manifest_path,
            MAX_DOSSIER_BYTES,
            "Retained frozen manifest",
        )?;
        let frozen = parse_slice_value(
            &frozen_bytes,
            "Retained frozen manifest must contain valid JSON",
        )?;
        verify_published_frozen_identity(&frozen_bytes, &frozen)?;
        let family = parse_family_release_manifest(&frozen["family"])?;
        let map_bytes = read_bounded_file(&mapping_path, MAX_DOSSIER_BYTES, "Retained source map")?;
        let mapping = parse_slice_value(&map_bytes, "Retained source map must contain valid JSON")?;
        let authority = public_git_mapping_authority(parent.to_path_buf(), &map_bytes, &family)?;
        if string_field(&frozen, "contract").as_deref()
            != Some(FAMILY_RELEASE_FROZEN_MANIFEST_CONTRACT)
            || string_field(&frozen, "repo_name").as_deref() != Some("ait-core")
            || string_field(&frozen, "version").as_deref() != Some(family.family.version.as_str())
            || string_field(&frozen, "tag").as_deref() != Some(family.family.tag.as_str())
            || string_field(&frozen, "channel").as_deref() != Some(family.family.channel.as_str())
            || family_record_commit(&frozen)? != authority.coordinator_snapshot
            || family_record_branch(&frozen)? != "main"
            || string_field(&frozen, "source_manifest_hash").as_deref()
                != Some(authority.coordinator_manifest_hash.as_str())
            || string_field(&frozen, "built_at").as_deref()
                != Some(authority.coordinator_created_at.as_str())
            || frozen.get("family_manifest_sha256") != mapping.get("family_manifest_sha256")
        {
            return Err(
                "Retained frozen manifest differs from its published source map.".to_string(),
            );
        }
        validate_release_id(&required_string_field(&frozen, "release_id")?)?;
        Ok(Some(Self {
            frozen,
            family,
            authority,
        }))
    }

    pub(super) fn validate(
        &self,
        receipt: &JsonValue,
        bytes: &[u8],
        relative: &str,
        repo: &str,
        current: &FamilyReleaseManifest,
        current_authority: &PublicGitSourceAuthority,
    ) -> Result<String, String> {
        let git = validate_public_git_receipt_authority(receipt, repo, &self.authority)?;
        let prior = self
            .authority
            .subtrees
            .get(repo)
            .ok_or("Retained source subtree is missing")?;
        let selected = current_authority
            .subtrees
            .get(repo)
            .ok_or("Current source subtree is missing")?;
        // Preserve immutable source identity. Each export digest remains bound to its own
        // authenticated map; product orchestration verifies equivalence across export policies.
        if prior.source_snapshot != selected.source_snapshot
            || prior.source_manifest_hash != selected.source_manifest_hash
            || prior.source_snapshot_created_at != selected.source_snapshot_created_at
            || prior.path != selected.path
        {
            return Err(format!(
                "Retained receipt {relative} does not bind an unchanged selected source."
            ));
        }
        let ledger = self.frozen["component_receipts"]
            .as_array()
            .ok_or("Retained manifest lacks receipt ledger")?;
        let rows = ledger
            .iter()
            .filter(|row| string_field(row, "path").as_deref() == Some(relative))
            .collect::<Vec<_>>();
        if rows.len() != 1 {
            return Err(format!(
                "Retained receipt {relative} is not uniquely published."
            ));
        }
        let row = rows[0];
        let row_commit = family_commit_field(
            family_object(row, "Retained receipt ledger")?,
            "Retained receipt ledger",
            "source_commit",
            "snapshot_id",
        )?;
        if string_field(row, "sha256").as_deref() != Some(sha256_hex(bytes).as_str())
            || row.get("contract") != receipt.get("contract")
            || string_field(row, "repo_name").as_deref() != Some(repo)
            || row.get("version") != receipt.get("version")
            || row_commit != selected.source_snapshot
            || string_field(row, "git_commit").as_deref() != Some(git.as_str())
        {
            return Err(format!(
                "Retained receipt {relative} differs from its published receipt identity."
            ));
        }
        let ids = family_string_array(
            row.get("components"),
            "Retained receipt components",
            MAX_FAMILY_COMPONENTS,
            false,
        )?;
        for id in &ids {
            let old = self
                .family
                .components
                .iter()
                .find(|c| c.id == *id)
                .ok_or("Retained component is not published")?;
            let new = current
                .components
                .iter()
                .find(|c| c.id == *id)
                .ok_or("Retained component is not selected")?;
            if old.source_repository != repo
                || new.source_repository != repo
                || old.source_snapshot != new.source_snapshot
                || old.version != new.version
                || old.ecosystem != new.ecosystem
                || old.license != new.license
                || old.expected_artifact_keys() != new.expected_artifact_keys()
            {
                return Err(format!(
                    "Retained component {id} changed from its published identity."
                ));
            }
        }
        // The exact raw receipt digest pins all metadata and license evidence. Independently
        // match its artifact set to the prior frozen ledger before hashing staged files.
        let published = self.frozen["artifacts"]
            .as_array()
            .ok_or("Retained manifest lacks artifacts")?;
        let identity = |artifact: &JsonValue, path: &str| -> Result<_, String> {
            Ok((
                required_string_field(artifact, "component")?,
                required_string_field(artifact, "ecosystem")?,
                required_string_field(artifact, "kind")?,
                string_field(artifact, "target"),
                required_string_field(artifact, path)?,
                required_string_field(artifact, "sha256")?,
                artifact
                    .get("size_bytes")
                    .and_then(JsonValue::as_u64)
                    .ok_or("Retained artifact lacks size")?,
            ))
        };
        let expected = published
            .iter()
            .filter(|a| string_field(a, "source_receipt").as_deref() == Some(relative))
            .map(|a| identity(a, "source_path"))
            .collect::<Result<BTreeSet<_>, _>>()?;
        let artifacts = receipt["artifacts"]
            .as_array()
            .ok_or("Retained receipt lacks artifacts")?;
        let actual = artifacts
            .iter()
            .filter(|a| string_field(a, "role").as_deref() == Some("component-artifact"))
            .map(|a| identity(a, "path"))
            .collect::<Result<BTreeSet<_>, _>>()?;
        if expected.is_empty()
            || expected != actual
            || actual.len()
                != artifacts
                    .iter()
                    .filter(|a| string_field(a, "role").as_deref() == Some("component-artifact"))
                    .count()
            || ids.iter().cloned().collect::<BTreeSet<_>>()
                != actual.iter().map(|a| a.0.clone()).collect()
        {
            return Err(format!(
                "Retained receipt {relative} artifact identity differs from its published family."
            ));
        }
        Ok(git)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn published_twelve_receipts_keep_raw_identity_and_reject_drift() {
        let root =
            Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/retained_1_2_1/receipts");
        let publication = RetainedPublication::load(&root).unwrap().unwrap();
        let mut current = publication.family.clone();
        current.family.version = env!("CARGO_PKG_VERSION").to_string();
        current.family.tag = format!("v{}", current.family.version);
        let mut authority = publication.authority.clone();
        authority.coordinator_snapshot = "SNP-FFFFFFFFFFFF".to_string();
        authority.mapping_sha256 = "f".repeat(64);
        authority.content_sha256 = "e".repeat(64);
        let (root, paths) = component_receipt_paths(&root).unwrap();
        assert_eq!(paths.len(), 12);
        for path in paths {
            let bytes = fs::read(&path).unwrap();
            let receipt: JsonValue = serde_json::from_slice(&bytes).unwrap();
            let relative = receipt_relative_path(&root, &path).unwrap();
            let repo = required_string_field(&receipt, "repo_name").unwrap();
            let git = publication
                .validate(&receipt, &bytes, &relative, &repo, &current, &authority)
                .unwrap();
            assert_eq!(
                git,
                required_string_field(&receipt["authority"], "git_commit").unwrap()
            );
            assert!(validate_public_git_receipt_authority(&receipt, &repo, &authority).is_err());
            let mut different_export = authority.clone();
            different_export
                .subtrees
                .get_mut(&repo)
                .unwrap()
                .exported_content_sha256 = "a".repeat(64);
            publication
                .validate(
                    &receipt,
                    &bytes,
                    &relative,
                    &repo,
                    &current,
                    &different_export,
                )
                .unwrap();
            let mut changed_bytes = bytes.clone();
            changed_bytes.push(b'\n');
            assert!(publication
                .validate(
                    &receipt,
                    &changed_bytes,
                    &relative,
                    &repo,
                    &current,
                    &authority
                )
                .is_err());
            let mut changed_source = authority.clone();
            changed_source
                .subtrees
                .get_mut(&repo)
                .unwrap()
                .source_snapshot = "SNP-EEEEEEEEEEEE".to_string();
            assert!(publication
                .validate(
                    &receipt,
                    &bytes,
                    &relative,
                    &repo,
                    &current,
                    &changed_source
                )
                .is_err());
            let mut changed_version = current.clone();
            changed_version
                .components
                .iter_mut()
                .find(|c| c.source_repository == repo)
                .unwrap()
                .version = "9.9.9".to_string();
            assert!(publication
                .validate(
                    &receipt,
                    &bytes,
                    &relative,
                    &repo,
                    &changed_version,
                    &authority
                )
                .is_err());
            let mut changed_artifact = publication.frozen.clone();
            let artifact = changed_artifact["artifacts"]
                .as_array_mut()
                .unwrap()
                .iter_mut()
                .find(|a| string_field(a, "source_receipt").as_deref() == Some(relative.as_str()))
                .unwrap();
            artifact["sha256"] = json!("0".repeat(64));
            let changed = RetainedPublication {
                frozen: changed_artifact,
                family: publication.family.clone(),
                authority: publication.authority.clone(),
            };
            assert!(changed
                .validate(&receipt, &bytes, &relative, &repo, &current, &authority)
                .is_err());
        }
    }

    #[test]
    fn frozen_receipt_ledger_checks_bom_and_keeps_published_aliases() {
        let root =
            Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/retained_1_2_1/receipts");
        let publication = RetainedPublication::load(&root).unwrap().unwrap();
        validate_frozen_receipt_evidence(&publication.frozen, &publication.family).unwrap();
        let mut family = publication.family.clone();
        // The first canonical family is independent of this test binary's build version.
        family.family.version = "1.2.2".to_string();
        let mut frozen = publication.frozen.clone();
        for row in frozen["component_receipts"].as_array_mut().unwrap() {
            let object = row.as_object_mut().unwrap();
            let old = object.remove("snapshot_id").unwrap();
            object.insert(
                "source_commit".to_string(),
                json!(crate::commit_identity::public_commit_id(old.as_str().unwrap()).as_ref()),
            );
        }
        validate_frozen_receipt_evidence(&frozen, &family).unwrap();
        for (field, value) in [
            ("source_commit", "CMT-FFFFFFFFFFFF"),
            ("version", "9.9.9"),
            ("repo_name", "ait-other"),
        ] {
            let mut changed = frozen.clone();
            changed["component_receipts"][0][field] = json!(value);
            assert!(validate_frozen_receipt_evidence(&changed, &family).is_err());
        }
        assert!(validate_frozen_receipt_evidence(&publication.frozen, &family).is_err());
    }

    #[test]
    fn internally_consistent_unpublished_ledger_is_rejected_by_publication_pin() {
        let fixtures = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/retained_1_2_1");
        let publication = RetainedPublication::load(&fixtures.join("receipts"))
            .unwrap()
            .unwrap();
        let relative =
            "ait-component-receipt-ait-server-aarch64-apple-darwin/ait-release.receipt.json";
        let bytes = fs::read(fixtures.join("receipts").join(relative)).unwrap();
        let mut receipt: JsonValue = serde_json::from_slice(&bytes).unwrap();
        let git = "2".repeat(40);
        receipt["authority"]["git_commit"] = json!(git);
        let changed_receipt = encode_value_pretty_with_newline_error_string(&receipt)
            .unwrap()
            .into_bytes();
        let mut frozen = publication.frozen.clone();
        let row = frozen["component_receipts"]
            .as_array_mut()
            .unwrap()
            .iter_mut()
            .find(|row| string_field(row, "path").as_deref() == Some(relative))
            .unwrap();
        row["git_commit"] = json!(git);
        row["sha256"] = json!(sha256_hex(&changed_receipt));
        let internally_consistent = RetainedPublication {
            frozen: frozen.clone(),
            family: publication.family.clone(),
            authority: publication.authority.clone(),
        };
        internally_consistent
            .validate(
                &receipt,
                &changed_receipt,
                relative,
                "ait-server",
                &publication.family,
                &publication.authority,
            )
            .unwrap();

        let temp = tempfile::TempDir::new().unwrap();
        let root = temp.path().join("receipts");
        fs::create_dir(&root).unwrap();
        fs::copy(
            fixtures.join(PUBLIC_SOURCE_MAPPING_FILENAME),
            temp.path().join(PUBLIC_SOURCE_MAPPING_FILENAME),
        )
        .unwrap();
        fs::write(
            temp.path().join(FAMILY_FROZEN_MANIFEST_FILENAME),
            encode_value_pretty_with_newline_error_string(&frozen).unwrap(),
        )
        .unwrap();
        fs::write(temp.path().join("published-family-authorities.json"), json!({
            "schema":"ait.release.published-family-authorities/v1",
            "publications":[{"sha256":sha256_hex(encode_value_pretty_with_newline_error_string(&frozen).unwrap().as_bytes())}]
        }).to_string()).unwrap();
        let error = RetainedPublication::load(&root)
            .err()
            .expect("unpublished digest must fail");
        assert!(
            error.contains("independently pinned published digest"),
            "{error}"
        );
        let mut original = fs::read(fixtures.join(FAMILY_FROZEN_MANIFEST_FILENAME)).unwrap();
        original.push(b'\n');
        assert!(verify_published_frozen_identity(&original, &publication.frozen).is_err());
    }

    #[test]
    fn published_components_require_original_receipts_despite_current_origin_claims() {
        let root =
            Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/retained_1_2_1/receipts");
        let publication = RetainedPublication::load(&root).unwrap().unwrap();
        let mut family = publication.family.clone();
        family.family.version = "1.2.2".to_string();
        let required = RetainedPublication::required_components(&family).unwrap();
        assert!(required.contains("ait-server") && required.contains("ait-runner"));
        let mut changed = family.clone();
        changed
            .components
            .iter_mut()
            .find(|component| component.id == "ait-server")
            .unwrap()
            .source_snapshot = "SNP-FFFFFFFFFFFF".to_string();
        assert!(RetainedPublication::required_components(&changed).is_err());
        let mut changed = family;
        changed
            .components
            .iter_mut()
            .find(|component| component.id == "ait-server")
            .unwrap()
            .version = "9.9.9".to_string();
        assert!(RetainedPublication::required_components(&changed).is_err());
    }

    #[test]
    fn retained_proof_is_optional_but_incomplete_pair_fails_closed() {
        let temp = tempfile::TempDir::new().unwrap();
        let receipts = temp.path().join("receipts");
        fs::create_dir(&receipts).unwrap();
        assert!(RetainedPublication::load(&receipts).unwrap().is_none());
        fs::write(temp.path().join(FAMILY_FROZEN_MANIFEST_FILENAME), b"{}").unwrap();
        assert!(RetainedPublication::load(&receipts).is_err());
    }
}
