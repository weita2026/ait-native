//! Install templates without replacing the target repository's effective Markdown.
use super::*;
use sha2::{Digest, Sha256};
use std::io::Write;

// Exact shipped defaults from CMT-C2EF0D3AFF05. A project edit, including an
// edited template cache, is not evidence that effective Markdown is pristine.
fn previous_default(family: &str) -> Option<&'static str> {
    Some(match family {
        "industries/README.md" => {
            "5e3b51580cec5aa9e3dc8eff48b4ed118f8ad78207c42a814f65a3be54b2e40a"
        }
        "industries/default.md" => {
            "285745c6f49a9c5b16aaafa694f791dfcae39cecc324307b1cb83506f22a33f9"
        }
        "industries/manufacturing.md" => {
            "7d3d8e001b64a378f8288be4a3ae446042c325bba94a89dcfeb954988d069a59"
        }
        "industries/retail.md" => {
            "84c09f197c8d998377d7b5d40acad5936a9227ecd431fa17ed4986da003f059c"
        }
        "industries/software.md" => {
            "fabc4951cdf747a0f2eb579111cc5181a1c4f3991a1b32a9962ce8aeb41f75c3"
        }
        "industries/finance.md" => {
            "10cb7a38147ca88863e5cb7e6b18dbb1c10cd45b3b79d47a1f71315565c245cf"
        }
        "industries/professional-services.md" => {
            "de818e647d95bb53952ef0db98e9f6ad43403012b3ff253479f2890456b801bc"
        }
        "industries/logistics.md" => {
            "991883d4d291f58c7c0b5fa70a9a50bc4638a37922545e4bb9386654c7cbb96b"
        }
        "industries/media.md" => "9b1c2c9909cfc88af01a11fc01c8b905cbc3bbd4323aa2243e23f5caea5ddf89",
        "industries/research.md" => {
            "41a25b3efebbe9f54f5791a8bb38981cfc957e253146444889ee2ea4d99c62f6"
        }
        "company_roles/README.md" => {
            "6deeb2e0334a78aa4d0e174f96fb57e28a281dbdd41c3deaf227617727c11560"
        }
        _ => return None,
    })
}

fn refresh_effective_seed(path: &Path, body: &str, family: &str) -> Result<(), String> {
    if fs::symlink_metadata(path).is_ok_and(|metadata| metadata.file_type().is_file()) {
        let current = fs::read(path).map_err(|error| error.to_string())?;
        if current != body.as_bytes()
            && previous_default(family)
                .is_some_and(|expected| format!("{:x}", Sha256::digest(&current)) == expected)
        {
            return fence(path, body);
        }
    }
    seed_missing(path, body)
}

pub(super) fn seed(root: &Path) -> Result<(), String> {
    crate::industry_profile::validate_profile_paths(root)?;
    // Loading any view validates all documents and both pool members before writes.
    seed_catalog(root, &crate::industry_templates::catalog()?)?;
    for (name, body) in crate::industry_templates::references()? {
        let library = root
            .join(".ait/team-session-bootstrap/reference-templates")
            .join(name);
        fs::create_dir_all(library.parent().unwrap()).map_err(|error| error.to_string())?;
        refresh_template(&library, body)?;
        seed_missing(&root.join("docs").join(name), body)?;
    }
    seed_templates(
        root,
        &crate::industry_templates::profiles()?,
        &crate::industry_templates::roles()?,
    )
}

fn seed_catalog(root: &Path, catalog: &[(&str, &str)]) -> Result<(), String> {
    let library = root.join(".ait/team-session-bootstrap/company-role-templates");
    fs::create_dir_all(&library).map_err(|error| error.to_string())?;
    for (name, body) in catalog {
        refresh_template(&library.join(name), body)?;
        refresh_effective_seed(
            &root.join("docs/company_roles").join(name),
            body,
            &format!("company_roles/{name}"),
        )?;
    }
    Ok(())
}

fn seed_missing(path: &Path, body: &str) -> Result<(), String> {
    let parent = path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    fs::create_dir_all(parent).map_err(|error| error.to_string())?;
    match fs::symlink_metadata(path) {
        Ok(_) => return keep_existing_seed(path),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
        Err(error) => {
            return Err(format!(
                "Cannot inspect industry document {}: {error}",
                path.display()
            ));
        }
    }

    let mut builder = tempfile::Builder::new();
    builder.prefix(".ait-seed-");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        builder.permissions(fs::Permissions::from_mode(0o666));
    }
    let mut staged = builder
        .tempfile_in(parent)
        .map_err(|error| format!("Cannot stage industry document {}: {error}", path.display()))?;
    staged
        .write_all(body.as_bytes())
        .and_then(|()| staged.as_file().sync_all())
        .map_err(|error| format!("Cannot write industry document {}: {error}", path.display()))?;
    publish_seed(path, staged)
}

fn keep_existing_seed(path: &Path) -> Result<(), String> {
    if path.is_file() {
        Ok(())
    } else {
        Err(format!(
            "Industry document is not a file: {}",
            path.display()
        ))
    }
}

fn publish_seed(path: &Path, staged: tempfile::NamedTempFile) -> Result<(), String> {
    // Only the complete staged inode becomes visible; a concurrent local file wins.
    match staged.persist_noclobber(path) {
        Ok(_) => Ok(()),
        Err(error) if error.error.kind() == std::io::ErrorKind::AlreadyExists => {
            keep_existing_seed(path)
        }
        Err(error) => Err(format!(
            "Cannot publish industry document {}: {}",
            path.display(),
            error.error
        )),
    }
}

fn seed_templates(
    root: &Path,
    profiles: &[(&str, &str)],
    roles: &[(&str, &str)],
) -> Result<(), String> {
    let occupied = super::paths(root)?;
    let profile_library = root.join(".ait/team-session-bootstrap/industry-profile-templates");
    fs::create_dir_all(&profile_library).map_err(|error| error.to_string())?;
    for (name, body) in profiles {
        refresh_template(&profile_library.join(name), body)?;
        crate::industry_profile::migrate_profile(root, name)?;
        let legacy_name = if crate::industry_profile::PROFILES.contains(name) {
            name.split_once('_').unwrap().1
        } else {
            name
        };
        refresh_effective_seed(
            &root.join("docs/industries").join(name),
            body,
            &format!("industries/{legacy_name}"),
        )?;
    }
    let library = root.join(".ait/team-session-bootstrap/industry-role-templates");
    fs::create_dir_all(&library).map_err(|error| error.to_string())?;
    for (name, body) in roles {
        let index = name
            .split_once('_')
            .ok_or("Packaged industry role has no index")?
            .0
            .parse::<u32>()
            .map_err(|_| "Packaged industry role index is invalid")?;
        // The source template remains available when the default index is occupied.
        // Newton resolves any new repository index before native role assignment.
        refresh_template(&library.join(name), body)?;
        if !occupied.contains_key(&index) {
            seed_missing(&root.join("docs/roles").join(name), body)?;
        }
    }
    Ok(())
}

fn refresh_template(path: &Path, body: &str) -> Result<(), String> {
    if fs::read(path).ok().as_deref() != Some(body.as_bytes()) {
        fence(path, body)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(unix)]
    #[test]
    fn failed_seed_write_leaves_no_document_and_retry_is_complete() {
        const CHILD_PATH: &str = "AIT_INDUSTRY_SEED_WRITE_LIMIT_CHILD_PATH";
        let body = "s".repeat(8192);
        if let Some(path) = std::env::var_os(CHILD_PATH) {
            let path = std::path::PathBuf::from(path);
            // Resource limits and the signal handler affect only this dedicated child.
            unsafe {
                assert_ne!(libc::signal(libc::SIGXFSZ, libc::SIG_IGN), libc::SIG_ERR);
                let limit = libc::rlimit {
                    rlim_cur: 1024,
                    rlim_max: 1024,
                };
                assert_eq!(libc::setrlimit(libc::RLIMIT_FSIZE, &limit), 0);
            }
            assert!(seed_missing(&path, &body).is_err());
            assert!(!path.exists());
            assert_eq!(fs::read_dir(path.parent().unwrap()).unwrap().count(), 1);
            let existing = path.with_file_name("existing.md");
            seed_missing(&existing, &body).unwrap();
            assert_eq!(
                fs::read_to_string(existing).unwrap(),
                "Keep local authority.\n"
            );
            return;
        }

        let temp = tempfile::tempdir().unwrap();
        for relative in [
            "roles/82_Test Role.md",
            "industries/test.md",
            "company_roles/README.md",
        ] {
            let path = temp.path().join(relative);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            let existing = path.with_file_name("existing.md");
            fs::write(&existing, "Keep local authority.\n").unwrap();
            let output = std::process::Command::new(std::env::current_exe().unwrap())
                .args([
                    "--exact",
                    "agent_teams::roles::industries::tests::failed_seed_write_leaves_no_document_and_retry_is_complete",
                    "--nocapture",
                ])
                .env(CHILD_PATH, &path)
                .output()
                .unwrap();
            assert!(
                output.status.success()
                    && String::from_utf8_lossy(&output.stdout).contains("1 passed"),
                "child failed: {}\n{}",
                String::from_utf8_lossy(&output.stdout),
                String::from_utf8_lossy(&output.stderr)
            );
            assert!(!path.exists());
            seed_missing(&path, &body).unwrap();
            assert_eq!(fs::read_to_string(&path).unwrap(), body);
            assert_eq!(fs::read_dir(path.parent().unwrap()).unwrap().count(), 2);
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(
                path.metadata().unwrap().permissions().mode() & 0o777,
                existing.metadata().unwrap().permissions().mode() & 0o777
            );
        }
    }

    #[test]
    fn concurrent_local_document_wins_atomic_seed_publication() {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("role.md");
        let mut staged = tempfile::NamedTempFile::new_in(temp.path()).unwrap();
        staged.write_all(&[b's'; 1024]).unwrap();
        assert!(!path.exists());
        staged.write_all(&[b's'; 7168]).unwrap();
        staged.as_file().sync_all().unwrap();
        let ready = std::sync::Barrier::new(2);
        std::thread::scope(|scope| {
            scope.spawn(|| {
                let mut local = fs::OpenOptions::new()
                    .write(true)
                    .create_new(true)
                    .open(&path)
                    .unwrap();
                local
                    .write_all(b"Local role and handoff authority.\n")
                    .unwrap();
                local.sync_all().unwrap();
                ready.wait();
            });
            ready.wait();
            publish_seed(&path, staged).unwrap();
        });
        seed_missing(&path, "Newer shipped role.").unwrap();
        assert_eq!(
            fs::read_to_string(path).unwrap(),
            "Local role and handoff authority.\n"
        );
        assert_eq!(fs::read_dir(temp.path()).unwrap().count(), 1);
    }

    #[test]
    fn non_file_seed_destination_is_rejected_without_staging() {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("catalog.md");
        fs::create_dir(&path).unwrap();
        assert!(seed_missing(&path, "Shipped catalog.").is_err());
        assert!(path.is_dir());
        assert_eq!(fs::read_dir(temp.path()).unwrap().count(), 1);
    }

    #[test]
    fn industry_templates_cover_installed_profiles_and_referenced_roles() {
        let temp = tempfile::tempdir().unwrap();
        for (name, body) in crate::role_templates::current().unwrap() {
            seed_missing(&temp.path().join("docs/roles").join(name), body).unwrap();
        }
        seed(temp.path()).unwrap();
        assert_eq!(crate::industry_templates::profiles().unwrap().len(), 10);
        let mut names = crate::role_templates::current()
            .unwrap()
            .iter()
            .map(|(name, _)| *name)
            .chain(
                crate::industry_templates::roles()
                    .unwrap()
                    .iter()
                    .map(|(name, _)| *name),
            )
            .collect::<std::collections::BTreeSet<_>>();
        let installed = super::super::paths(temp.path()).unwrap();
        assert_eq!(
            installed.keys().copied().collect::<Vec<_>>(),
            (0..82).collect::<Vec<_>>()
        );
        for (name, body) in &crate::industry_templates::profiles().unwrap() {
            assert_eq!(
                fs::read_to_string(temp.path().join("docs/industries").join(name)).unwrap(),
                *body
            );
            for link in body.split("../roles/").skip(1) {
                let target = link.split(')').next().unwrap().replace("%20", " ");
                assert!(names.contains(target.as_str()), "missing role {target}");
            }
        }
        for (name, body) in &crate::industry_templates::catalog().unwrap() {
            assert_eq!(
                fs::read_to_string(temp.path().join("docs/company_roles").join(name)).unwrap(),
                *body
            );
            for link in body.split("../roles/").skip(1) {
                let target = link.split(')').next().unwrap().replace("%20", " ");
                assert!(
                    names.contains(target.as_str()),
                    "missing catalog role {target}"
                );
                let index = target.split('_').next().unwrap().parse::<u32>().unwrap();
                let text = fs::read_to_string(temp.path().join("docs/roles").join(target)).unwrap();
                assert!(text.contains(&format!("[plan-ref: agent-teams/role/{index}]")));
            }
        }
        for (directory, documents) in [
            ("industries", crate::industry_templates::profiles().unwrap()),
            (
                "company_roles",
                crate::industry_templates::catalog().unwrap(),
            ),
        ] {
            for (_, body) in documents {
                for link in body.split("](").skip(1) {
                    let target = link.split(')').next().unwrap();
                    if target.starts_with("https:") || target.starts_with('#') {
                        continue;
                    }
                    let target = target.split('#').next().unwrap().replace("%20", " ");
                    assert!(
                        temp.path()
                            .join("docs")
                            .join(directory)
                            .join(&target)
                            .is_file(),
                        "unresolved installed reference {directory}/{target}"
                    );
                }
            }
        }
        assert!(names.remove("55_Process Engineer.md"));
        assert!(names.remove("56_Production Planner.md"));
        for name in [
            "3_Product Manager.md",
            "34_Product Marketing Manager.md",
            "60_Marketing Manager.md",
            "61_Marketing Campaign Manager.md",
        ] {
            assert!(names.remove(name), "missing distinct role {name}");
        }
        let campaign = fs::read_to_string(
            temp.path()
                .join("docs/roles/61_Marketing Campaign Manager.md"),
        )
        .unwrap();
        assert!(campaign.contains("## Project Business Scope\n"));
        assert!(!campaign.contains("AIT Native"));
        assert!(!campaign.contains("## Project Assignment"));
        let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../docs");
        if source.join("industries").is_dir() {
            for (name, body) in &crate::industry_templates::references().unwrap() {
                assert_eq!(fs::read_to_string(source.join(name)).unwrap(), *body);
            }
            for (name, body) in &crate::industry_templates::catalog().unwrap() {
                let local = fs::read_to_string(source.join("company_roles").join(name)).unwrap();
                if *name == "work-orders.md" {
                    // Canonical ait-core retains its Constitution [plan.md §6] customization.
                    let constitution_paragraph = "\n\nUnder Constitution [plan.md §6](../plan.md#6-product-layers) (Multi-Agent Layer), PM governs cross-session multi-agent communication across two modes: formal work-order mode (tracked sprint/Task work orders governed below) and non-work-order mode (basic task delivery without a formal work order). Peer multi-agent mutual communication scenarios follow the active industry rules ([industries/](../industries/)).";
                    assert_eq!(local.lines().next(), body.lines().next());
                    assert!(local.contains(constitution_paragraph));
                    assert!(!body.contains("../plan.md"));
                    assert_eq!(local.replacen(constitution_paragraph, "", 1), *body);
                } else {
                    assert_eq!(local, *body);
                }
            }
            for (name, body) in &crate::industry_templates::profiles().unwrap() {
                assert_eq!(
                    fs::read_to_string(source.join("industries").join(name)).unwrap(),
                    *body
                );
            }
            for (name, body) in &crate::industry_templates::roles().unwrap() {
                let local = fs::read_to_string(source.join("roles").join(name)).unwrap();
                assert_eq!(local.lines().next(), body.lines().next());
                assert_eq!(
                    fs::read_to_string(temp.path().join("docs/roles").join(name)).unwrap(),
                    *body
                );
                for field in [
                    "**When to dispatch**",
                    "**Intake inputs**",
                    "**Authority and decisions**",
                    "**Deliverables and acceptance**",
                ] {
                    assert!(
                        body.contains(field),
                        "missing generic duty field {field}: {name}"
                    );
                }
                if *name == "61_Marketing Campaign Manager.md" {
                    // The canonical repository owns a local assignment, not a seed.
                    assert!(local.contains("AIT Native"));
                    assert!(local.contains("## Project Assignment"));
                    assert!(body.contains("## Project Business Scope\n"));
                    assert!(!body.contains("AIT Native"));
                    assert!(!body.contains("## Project Assignment"));
                }
            }
        }
    }

    #[test]
    fn embedded_team_templates_contain_zero_cjk_characters() {
        let documents = crate::team_template_resources::all_documents().unwrap();
        assert_eq!(documents.len(), 96);
        for (path, body) in documents {
            if let Some(ch) = body
                .chars()
                .find(|ch| (0x4E00..=0x9FFF).contains(&u32::from(*ch)))
            {
                panic!("embedded template {path} still contains CJK character {ch:?}");
            }
        }
    }

    #[test]
    fn repository_catalog_and_handoffs_survive_newer_template_refresh() {
        let temp = tempfile::tempdir().unwrap();
        seed(temp.path()).unwrap();
        let local = "# Local catalog [plan-ref: company-roles/catalog]\n\nKeep the local handoff authority.\n";
        let path = temp.path().join("docs/company_roles/README.md");
        fs::write(&path, local).unwrap();
        let newer = "# Company roles [plan-ref: company-roles/catalog]\n\nNew packaged handoffs.\n";
        seed_catalog(temp.path(), &[("README.md", newer)]).unwrap();
        assert_eq!(fs::read_to_string(path).unwrap(), local);
        assert_eq!(
            fs::read_to_string(
                temp.path()
                    .join(".ait/team-session-bootstrap/company-role-templates/README.md")
            )
            .unwrap(),
            newer
        );
    }

    #[test]
    fn media_starters_promote_content_without_granting_editorial_authority() {
        let profiles = crate::industry_templates::profiles().unwrap();
        let (_, media) = profiles
            .iter()
            .find(|(name, _)| *name == "7_media.md")
            .unwrap();
        let starters = media
            .lines()
            .find(|line| line.contains("Initial deployment:"))
            .unwrap();
        assert!(starters.contains("../roles/36_Content%20Marketing%20Manager.md"));
        assert!(starters.contains("../roles/38_Community%20Manager.md"));
        assert!(!starters.contains("../roles/18_Content%20Designer.md"));
        assert!(media.contains("digital product UI copy and error messages"));
        assert!(media.contains("../roles/18_Content%20Designer.md"));
        assert!(
            media.contains("News reporting, editorial commissioning, and final publication require an assigned managing editor.")
        );
    }

    #[test]
    fn customized_marketing_roles_survive_newer_template_refresh() {
        let temp = tempfile::tempdir().unwrap();
        seed(temp.path()).unwrap();
        for (index, name) in [
            (60, "60_Marketing Manager.md"),
            (61, "61_Marketing Campaign Manager.md"),
        ] {
            let path = temp.path().join("docs/roles").join(name);
            let local = format!("# Local marketing [plan-ref: agent-teams/role/{index}]\n\nLOCAL-MARKETING-ONLY: use approved factory channels.\n");
            fs::write(&path, &local).unwrap();
            let newer = format!("# Marketing [plan-ref: agent-teams/role/{index}]\n\nNew shipped channel guidance.\n");
            seed_templates(temp.path(), &[], &[(name, &newer)]).unwrap();
            seed_templates(temp.path(), &[], &[(name, &newer)]).unwrap();
            assert_eq!(fs::read_to_string(path).unwrap(), local);
            assert_eq!(
                fs::read_to_string(
                    temp.path()
                        .join(".ait/team-session-bootstrap/industry-role-templates")
                        .join(name)
                )
                .unwrap(),
                newer
            );
        }
        let roles = super::super::paths(temp.path()).unwrap();
        assert_eq!(roles[&34].0, "docs/roles/34_Product Marketing Manager.md");
        assert_eq!(roles[&60].0, "docs/roles/60_Marketing Manager.md");
        assert_eq!(roles[&61].0, "docs/roles/61_Marketing Campaign Manager.md");
    }

    #[test]
    fn effective_industry_and_role_overrides_survive_newer_template_refresh() {
        let temp = tempfile::tempdir().unwrap();
        seed(temp.path()).unwrap();
        let profile = temp.path().join("docs/industries/1_manufacturing.md");
        let role = temp
            .path()
            .join("docs/roles/54_Supplier Quality Engineer.md");
        let industry_override = "# Local manufacturing [plan-ref: industries/manufacturing]\n\nStarter: [54 Supplier Quality Engineer](../roles/54_Supplier%20Quality%20Engineer.md)\n";
        let role_override = "# Local supplier quality [plan-ref: agent-teams/role/54]\n\nLOCAL-QUALITY-ONLY: require lot traceability.\n";
        fs::write(&profile, industry_override).unwrap();
        fs::write(&role, role_override).unwrap();
        let new_profile = "# New shipped manufacturing [plan-ref: industries/manufacturing]\n\nNew package instructions.\n";
        let new_role =
            "# Supplier Quality Engineer [plan-ref: agent-teams/role/54]\n\nNew shipped role.\n";
        let profiles = [("1_manufacturing.md", new_profile)];
        let roles = [("54_Supplier Quality Engineer.md", new_role)];
        seed_templates(temp.path(), &profiles, &roles).unwrap();
        seed_templates(temp.path(), &profiles, &roles).unwrap();
        assert_eq!(fs::read_to_string(profile).unwrap(), industry_override);
        assert_eq!(fs::read_to_string(role).unwrap(), role_override);
        assert_eq!(
            fs::read_to_string(
                temp.path().join(
                    ".ait/team-session-bootstrap/industry-profile-templates/1_manufacturing.md"
                )
            )
            .unwrap(),
            new_profile
        );
        assert_eq!(fs::read_to_string(temp.path().join(".ait/team-session-bootstrap/industry-role-templates/54_Supplier Quality Engineer.md")).unwrap(), new_role);
        let clean = tempfile::tempdir().unwrap();
        seed_templates(clean.path(), &profiles, &roles).unwrap();
        assert_eq!(
            fs::read_to_string(clean.path().join("docs/industries/1_manufacturing.md")).unwrap(),
            new_profile
        );
        assert_eq!(
            fs::read_to_string(
                clean
                    .path()
                    .join("docs/roles/54_Supplier Quality Engineer.md")
            )
            .unwrap(),
            new_role
        );
    }

    #[test]
    fn occupied_custom_role_index_is_preserved_and_source_role_remains_available() {
        let temp = tempfile::tempdir().unwrap();
        let roles = temp.path().join("docs/roles");
        fs::create_dir_all(&roles).unwrap();
        let custom = roles.join("55_Custom Warehouse Role.md");
        let body = "# Custom warehouse [plan-ref: agent-teams/role/55]\n\nKeep the existing warehouse binding.\n";
        fs::write(&custom, body).unwrap();
        seed(temp.path()).unwrap();
        seed(temp.path()).unwrap();
        assert_eq!(fs::read_to_string(custom).unwrap(), body);
        assert!(!roles.join("55_Process Engineer.md").exists());
        assert_eq!(
            super::super::paths(temp.path()).unwrap()[&55].0,
            "docs/roles/55_Custom Warehouse Role.md"
        );
        assert!(temp
            .path()
            .join(".ait/team-session-bootstrap/industry-role-templates/55_Process Engineer.md")
            .is_file());
    }
}
