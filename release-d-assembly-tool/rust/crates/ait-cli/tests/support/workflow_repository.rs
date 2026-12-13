//! Real workflow authority without unrelated industry bootstrap. Tests of init,
//! shipped defaults and supplied CLI binaries keep the full CLI setup path.
use ait_cli::init_surface::{init_repo, InitRequest};
use ait_cli::runtime::RepoRuntime;
use ait_core::agent_binary_db::single_team;
use ait_core::json_support::json;
use ait_core::plan_sync_execution::execute_plan_sync_command_request_json;
use std::{fs, io::Write, path::Path};

#[allow(dead_code)]
pub fn has_cli_override() -> bool {
    let present = std::env::var_os("AIT_TEST_CLI_BIN").is_some();
    static OBSERVED: std::sync::Once = std::sync::Once::new();
    OBSERVED.call_once(|| {
        // Write to the existing CI stderr stream even when libtest captures
        // passing tests. This observes the fixture's own effective environment.
        let _ = writeln!(
            std::io::stderr().lock(),
            "workflow_fixture AIT_TEST_CLI_BIN={}",
            if present { "set" } else { "unset" }
        );
    });
    present
}

pub fn initialize(root: &Path) -> Result<(), String> {
    init_repo(&InitRequest {
        root: root.to_path_buf(),
        name: None,
        default_line: "main".into(),
        policy_profile: "prototype".into(),
        default_author_mode: "ai_with_human_review".into(),
        default_model: None,
        repair_existing: false,
    })?;
    let repo = RepoRuntime::discover_from_path(root)?;
    let root = repo.authoritative_repo_root();
    let roles = root.join("docs/roles");
    fs::create_dir_all(&roles).map_err(|error| error.to_string())?;
    for (name, body) in [
        (
            "0_Project Manager.md",
            include_str!("../../resources/team_templates/roles/0_Project Manager.md.in"),
        ),
        (
            "1_Developer.md",
            include_str!("../../resources/team_templates/roles/1_Developer.md.in"),
        ),
        (
            "2_Reviewer.md",
            include_str!("../../resources/team_templates/roles/2_Reviewer.md.in"),
        ),
        (
            "3_Product Manager.md",
            include_str!("../../resources/team_templates/roles/3_Product Manager.md.in"),
        ),
    ] {
        let path = roles.join(name);
        let mut file = fs::File::create(path).map_err(|error| error.to_string())?;
        file.write_all(body.as_bytes())
            .and_then(|()| file.sync_all())
            .map_err(|error| error.to_string())?;
    }
    let request = json!({"root_path":root,"repo_name":repo.repo_name(),"target":"docs/roles","local":true,
        "created_by":repo.actor_identity(),"plan_storage":repo.plan_binary_db_storage_request::<1>()?});
    let result = execute_plan_sync_command_request_json(&request.to_string())?;
    if result["status"] != "ok" {
        return Err(result.to_string());
    }
    single_team::ensure_pool(&repo.binary_db_stores::<1>().local_db())
        .map_err(|error| error.to_string())?;
    Ok(())
}
