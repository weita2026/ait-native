#[cfg(not(unix))]
#[path = "support/cli_binary.rs"]
mod cli_binary;
#[path = "support/native_home.rs"]
mod native_home;
#[cfg(not(unix))]
#[path = "support/cli_result.rs"]
mod result_reader;
#[cfg(unix)]
#[path = "support/agent_teams_cli.rs"]
mod team_fixture;
use assert_cmd::prelude::*;
use std::process::Command;
#[cfg(unix)]
use team_fixture::{cli_binary, cli_result as result_reader};
use tempfile::TempDir;

fn cargo_bin() -> Command {
    let mut c = Command::new(cli_binary::selected(env!("CARGO_BIN_EXE_ait-cli")));
    c.env("CODEX_HOME", native_home::path())
        .env_remove("CODEX_THREAD_ID")
        .env_remove("CODEX_SESSION_ID")
        .env_remove("CLAUDE_CODE_HOST_SESSION_ID")
        .env_remove("OPENCODE_SESSION_ID")
        .env_remove("OPENCODE")
        .env_remove("ANTIGRAVITY_CONVERSATION_ID")
        .env_remove("ANTIGRAVITY_AGENT")
        .env_remove("ANTIGRAVITY_LS_ADDRESS")
        .env_remove("ANTIGRAVITY_CSRF_TOKEN")
        .env_remove("ANTIGRAVITY_PROJECT_ID")
        .env_remove("ANTIGRAVITY_APP_DATA_DIR")
        .env_remove("ANTIGRAVITY_EXECUTABLE_DATA_DIR");
    c
}

fn run_portable_config_fixture(temp: &TempDir, args: &[&str]) -> serde_json::Value {
    let mut command = cargo_bin();
    command
        .current_dir(temp.path())
        .args(args)
        .env("CODEX_HOME", temp.path().join("native-home"));
    let output = command.output().unwrap();
    cli_binary::capture(&command, &output);
    assert!(
        output.status.success(),
        "{} {}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    result_reader::output_data(&output)
}

#[test]
fn portable_config_fixture_reads_data_from_the_cli_result() {
    let temp = TempDir::new().unwrap();
    std::fs::create_dir(temp.path().join("native-home")).unwrap();
    run_portable_config_fixture(&temp, &["init"]);
    run_portable_config_fixture(&temp, &["config", "set", "--agent-teams", "disabled"]);
    for policy in ["automatic", "required"] {
        run_portable_config_fixture(&temp, &["config", "set", "--task-review", policy]);
        let shown = run_portable_config_fixture(&temp, &["config", "show"]);
        assert_eq!(shown["task_review"]["value"], policy);
        assert!(shown["user_name"].is_null());
        assert!(shown["user_email"].is_null());
    }
}

#[test]
fn plan_language_and_style_cli_keep_both_agent_contracts_english() {
    let temp = TempDir::new().unwrap();
    cargo_bin()
        .current_dir(temp.path())
        .arg("init")
        .assert()
        .success();
    for language in ["zh-Hant-TW", "zh-CN", "en", "ja-JP", "ko-KR"] {
        cargo_bin()
            .current_dir(temp.path())
            .args([
                "config",
                "set",
                "--plan-language",
                language,
                "--plan-style",
                "concise",
            ])
            .assert()
            .success()
            .stdout(result_reader::data_field("/plan_language/value", language));
        for name in ["AGENTS.md", "CLAUDE.md"] {
            let text = std::fs::read_to_string(temp.path().join(name)).unwrap();
            assert!(text.is_ascii(), "{language}/{name}");
            assert!(text.contains(&format!("language=`{language}` (BCP 47); style=`concise`")));
            assert!(text.contains("acceptance criteria, and verification"));
        }
    }
    cargo_bin()
        .current_dir(temp.path())
        .args(["config", "show"])
        .assert()
        .success()
        .stdout(result_reader::data_field("/plan_language/value", "ko-KR"))
        .stdout(result_reader::data_field(
            "/plan_language/source",
            "repo_config",
        ))
        .stdout(result_reader::data_field("/plan_style/value", "concise"))
        .stdout(result_reader::data_field(
            "/plan_style/source",
            "repo_config",
        ));
    cargo_bin()
        .current_dir(temp.path())
        .args(["config", "set", "--plan-style", "detailed"])
        .assert()
        .success();
    for key in ["plan-language", "plan-style"] {
        cargo_bin()
            .current_dir(temp.path())
            .args(["config", "unset", key])
            .assert()
            .success();
    }
    cargo_bin()
        .current_dir(temp.path())
        .args(["config", "show"])
        .assert()
        .success()
        .stdout(result_reader::data_field("/plan_language/value", "en"))
        .stdout(result_reader::data_field(
            "/plan_language/source",
            "built_in",
        ))
        .stdout(result_reader::data_field("/plan_style/value", "concise"))
        .stdout(result_reader::data_field("/plan_style/source", "built_in"));
    cargo_bin()
        .current_dir(temp.path())
        .arg("init")
        .assert()
        .success()
        .stdout(result_reader::data_field("/plan_language/value", "en"))
        .stdout(result_reader::data_field("/plan_style/value", "concise"));
}

#[test]
fn invalid_plan_preference_cli_options_preserve_files() {
    let temp = TempDir::new().unwrap();
    cargo_bin()
        .current_dir(temp.path())
        .arg("init")
        .assert()
        .success();
    let paths = [".ait/config.json", "AGENTS.md", "CLAUDE.md"];
    let before = paths.map(|path| std::fs::read(temp.path().join(path)).unwrap());
    for args in [
        vec!["--plan-language", "zh_TW.UTF-8"],
        vec!["--plan-language", "ja-JP", "--plan-style", "verbose"],
        vec!["--plan-language", ""],
        vec!["--plan-language", "en", "--plan-style", "Concise"],
    ] {
        cargo_bin()
            .current_dir(temp.path())
            .args(["config", "set"])
            .args(args)
            .assert()
            .failure();
        assert_eq!(
            paths.map(|path| std::fs::read(temp.path().join(path)).unwrap()),
            before
        );
    }
}

#[test]
fn compact_config_show_exposes_automatic_task_review_policy_and_reviewer() {
    let temp = TempDir::new().unwrap();
    cargo_bin()
        .current_dir(temp.path())
        .args(["init"])
        .assert()
        .success();
    cargo_bin()
        .current_dir(temp.path())
        .args(["config", "set", "--user-name", "Alice Example"])
        .assert()
        .success();

    cargo_bin()
        .current_dir(temp.path())
        .args(["config", "show"])
        .assert()
        .success()
        .stdout(result_reader::data_field("/task_review/value", "automatic"))
        .stdout(result_reader::data_field("/task_review/source", "built_in"))
        .stdout(result_reader::data_field(
            "/task_review/automatic_reviewer",
            "Alice Example",
        ));
}

#[test]
fn compact_config_show_exposes_missing_automatic_task_reviewer() {
    let temp = TempDir::new().unwrap();
    cargo_bin()
        .current_dir(temp.path())
        .args(["init"])
        .assert()
        .success();

    cargo_bin()
        .current_dir(temp.path())
        .args(["config", "show"])
        .assert()
        .success()
        .stdout(result_reader::data_field("/task_review/value", "automatic"))
        .stdout(result_reader::data_field(
            "/task_review/automatic_reviewer",
            serde_json::Value::Null,
        ));
}

#[test]
fn config_show_json_keeps_required_mode_explicit_without_automatic_reviewer() {
    let temp = TempDir::new().unwrap();
    cargo_bin()
        .current_dir(temp.path())
        .args(["init"])
        .assert()
        .success();
    cargo_bin()
        .current_dir(temp.path())
        .args([
            "config",
            "set",
            "--user-name",
            "Alice Example",
            "--task-review",
            "required",
        ])
        .assert()
        .success();

    cargo_bin()
        .current_dir(temp.path())
        .args(["config", "show"])
        .assert()
        .success()
        .stdout(result_reader::data_field("/task_review/value", "required"))
        .stdout(result_reader::data_field(
            "/task_review/automatic_reviewer",
            serde_json::Value::Null,
        ));
}

#[test]
fn init_and_config_regenerate_stale_identity_reminders_without_configuring_identity() {
    use std::fs;
    for policy in ["automatic", "required"] {
        #[cfg(unix)]
        let temp = team_fixture::fixture();
        #[cfg(not(unix))]
        let temp = {
            let temp = TempDir::new().unwrap();
            fs::create_dir(temp.path().join("native-home")).unwrap();
            temp
        };
        let run_fixture = |args: &[&str]| {
            #[cfg(unix)]
            {
                team_fixture::run(&temp, args, true)
            }
            #[cfg(not(unix))]
            {
                run_portable_config_fixture(&temp, args)
            }
        };
        #[cfg(not(unix))]
        {
            // Preserve config regeneration coverage without the POSIX RPC mock.
            run_fixture(&["init"]);
            run_fixture(&["config", "set", "--agent-teams", "disabled"]);
        }
        run_fixture(&["config", "set", "--task-review", policy]);
        for command in [
            &["init"][..],
            &["config", "set", "--plan-style", "concise"][..],
        ] {
            for name in ["AGENTS.md", "CLAUDE.md"] {
                // Seed old generated output in this isolated fixture. Only the
                // native init/config convergence removes the obsolete reminder.
                let current = fs::read_to_string(temp.path().join(name)).unwrap();
                let stale=current.replacen("### Code-change path",&format!("Action required before mutation:\n\n- review=`{policy}`; reviewer=`unset` (configure user-name)\n\n### Code-change path"),1);
                assert!(stale.contains("configure user-name"));
                fs::write(
                    temp.path().join(name),
                    stale + "\nRepository-specific guidance is preserved.\n",
                )
                .unwrap();
            }
            run_fixture(command);
            for name in ["AGENTS.md", "CLAUDE.md"] {
                let updated = fs::read_to_string(temp.path().join(name)).unwrap();
                assert!(
                    updated.contains("Admission: ready."),
                    "{policy}/{name}: {updated}"
                );
                assert!(
                    !updated.contains("Action required before mutation:"),
                    "{policy}/{name}: {updated}"
                );
                assert!(
                    !updated.contains("configure user-name"),
                    "{policy}/{name}: {updated}"
                );
                assert!(
                    !updated.contains("reviewer=`unset`"),
                    "{policy}/{name}: {updated}"
                );
                assert!(updated.contains("Repository-specific guidance is preserved."));
            }
            let shown = run_fixture(&["config", "show"]);
            assert_eq!(shown["task_review"]["value"], policy);
            assert!(shown["user_name"].is_null());
            assert!(shown["user_email"].is_null());
        }
    }
}
