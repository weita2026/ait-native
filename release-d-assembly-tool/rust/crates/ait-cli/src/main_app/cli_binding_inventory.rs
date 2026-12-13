//! Verify packaged frontend metadata against the actual parser, without execution.
use ait_core::json_support::JsonCodec;

mod request_inventory {
    include!("cli_request_inventory.rs");
}

#[test]
fn result_descriptor_inputs_resolve_to_current_parser_operations() {
    use clap::Parser;

    let inventory = super::cli_metadata::command_inventory();
    let commands = inventory["commands"].as_array().unwrap();
    let descriptors = inventory["result_descriptors"].as_array().unwrap();
    let mut vcs_count = 0;
    for descriptor in descriptors {
        let operation = descriptor["operation"].as_str().unwrap();
        let compatibility = descriptor["compatibility_inputs"].as_array().unwrap();
        let vcs = operation.starts_with("commit.") || operation.starts_with("branch.");
        if !vcs && compatibility.is_empty() {
            continue;
        }
        vcs_count += usize::from(vcs);
        let canonical = descriptor["canonical_input"]
            .as_str()
            .unwrap()
            .trim_end_matches(" <TASK_ID>");
        let canonical_path = std::iter::once("ait")
            .chain(canonical.split_whitespace())
            .collect::<Vec<_>>();
        assert!(
            commands.iter().any(|row| {
                row["path"] == ait_core::json_support::json!(canonical_path)
                    && row["canonical_command"] == operation
            }),
            "{operation}: canonical input must select the same parser operation"
        );
        for input in std::iter::once(canonical)
            .chain(compatibility.iter().map(|input| input.as_str().unwrap()))
        {
            let argv = std::iter::once("ait")
                .chain(input.split_whitespace())
                .chain(std::iter::once("--help"));
            let error = super::Cli::try_parse_from(argv)
                .err()
                .expect("Executable descriptor input must expose parser help");
            assert_eq!(
                error.kind(),
                clap::error::ErrorKind::DisplayHelp,
                "{operation}: advertised input {input:?} is not executable: {error}"
            );
        }
    }
    assert_eq!(vcs_count, 19);
}

#[test]
fn executable_commit_resume_uses_public_identity_in_all_metadata() {
    let inventory = super::cli_metadata::command_inventory();
    {
        let path = ["commit"].as_slice();
        let expected = std::iter::once("ait")
            .chain(path.iter().copied())
            .collect::<Vec<_>>();
        let command = inventory["commands"]
            .as_array()
            .unwrap()
            .iter()
            .find(|c| c["path"] == ait_core::json_support::json!(expected))
            .unwrap();
        let resume = command["args"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["long"] == "resume")
            .unwrap();
        assert_eq!(resume["id"], "resume_commit_id");
        let help = &inventory["controls"]["help"][path.join(".")]["result"]["data"];
        let encoded = crate::json_support::encode_value(help, "commit help").unwrap();
        assert!(!encoded.contains("resume_snapshot_id"), "{encoded}");
        assert!(help["usage"]["parameters"]
            .as_array()
            .unwrap()
            .iter()
            .any(|id| id == "resume_commit_id"));
        assert!(help["constraints"]
            .as_array()
            .unwrap()
            .iter()
            .any(|group| group["args"]
                .as_array()
                .unwrap()
                .iter()
                .any(|id| id == "resume_commit_id")));
    }
}

#[test]
fn language_cli_command_and_option_inventory_matches_frozen_source() {
    let native_requests = request_inventory::generate();
    let actual = super::cli_metadata::command_inventory_with_requests(&native_requests);
    let actual_commands = actual["commands"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|row| row["canonical_command"].as_str())
        .filter(|id| !["help", "version"].contains(id))
        .collect::<std::collections::BTreeSet<_>>();
    let registered_commands = crate::cli_registry::COMMANDS
        .iter()
        .map(|entry| entry.id.as_str())
        .collect::<std::collections::BTreeSet<_>>();
    assert_eq!(
        actual_commands, registered_commands,
        "Parser and native CLI registry must agree in both directions."
    );
    if std::env::var_os("AIT_UPDATE_CLI_METADATA").as_deref() == Some(std::ffi::OsStr::new("1")) {
        let fixtures = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures");
        let mut frozen_inventory = actual.clone();
        frozen_inventory["controls"]["version"]["result"]["data"]["version"] =
            ait_core::json_support::json!(crate::cli_metadata_asset::CARGO_PKG_VERSION_PLACEHOLDER);
        for (name, inventory) in [
            ("native_cli_requests.json", &actual["native_requests"]),
            ("language_cli_inventory.json", &frozen_inventory),
        ] {
            let text =
                crate::json_support::encode_value_pretty_with_newline(inventory, name).unwrap();
            std::fs::write(fixtures.join(name), text).unwrap();
        }
        return;
    }
    assert_eq!(
        actual["native_requests"],
        *crate::cli_registry::request_catalog(),
        "Packaged native requests must match the current typed binding declarations."
    );
    let mut expected = JsonCodec::parse_slice_with_error_prefix(
        include_bytes!("../../tests/fixtures/language_cli_inventory.json"),
        "frozen CLI inventory",
    )
    .unwrap();
    crate::cli_metadata_asset::resolve_version_placeholder(&mut expected);
    assert_eq!(
        actual, expected,
        "Regenerate and review Core and frontend metadata together."
    );
    assert_eq!(
        crate::cli_metadata_asset::packaged_inventory().unwrap(),
        actual,
        "Packaged runtime inventory must resolve the current crate version."
    );
}

#[test]
fn commit_and_branch_value_names_match_packaged_controls() {
    use ait_core::json_support::json;
    use clap::Parser;

    let actual = super::cli_metadata::command_inventory();
    let packaged = crate::cli_metadata_asset::packaged_inventory_ref().unwrap();
    for inventory in [&actual, packaged] {
        for command in inventory["commands"].as_array().unwrap() {
            for arg in command["args"].as_array().unwrap() {
                for field in ["aliases", "visible_aliases"] {
                    if let Some(aliases) = arg[field].as_array() {
                        assert!(
                            aliases.iter().all(|alias| ![
                                "snapshot",
                                "line",
                                "from-snapshot",
                                "fork-snapshot",
                                "snapshot-message",
                                "target-line",
                                "base-line",
                            ]
                            .iter()
                            .any(|retired| alias == retired)),
                            "{command}"
                        );
                    }
                }
            }
        }
        for (command, id, expected) in [
            ("blame", "commit_id", "COMMIT_ID"),
            ("blame", "via_parent_commit_id", "VIA_PARENT_COMMIT_ID"),
            ("workflow.ready", "commit_message", "COMMIT_MESSAGE"),
            ("commit.replay", "onto", "BRANCH"),
            ("change.replay", "onto", "BRANCH"),
            ("worktree.rebase", "onto_branch", "BRANCH_NAME"),
            ("pull", "branch", "BRANCH"),
            ("push", "branch", "BRANCH"),
            ("release.adapter.check", "branch_name", "BRANCH_NAME"),
            ("release.adapter.build", "branch_name", "BRANCH_NAME"),
            ("release.candidate.create", "branch_name", "BRANCH_NAME"),
            ("blame", "line", "LINE"),
        ] {
            let row = inventory["commands"]
                .as_array()
                .unwrap()
                .iter()
                .find(|row| row["canonical_command"] == command)
                .unwrap();
            let argument = row["args"]
                .as_array()
                .unwrap()
                .iter()
                .find(|argument| argument["id"] == id)
                .unwrap();
            assert_eq!(argument["value_names"], json!([expected]), "{command}.{id}");
        }
    }
    {
        let command = "commit";
        let error =
            super::Cli::try_parse_from(["ait", command, "replay", "CMT-000000000001", "--onto"])
                .err()
                .expect("replay --onto requires a branch value")
                .to_string();
        assert!(error.contains("--onto <BRANCH>"), "{error}");
    }
}

#[test]
fn task_target_request_metadata_matches_native_decoders() {
    use crate::cli_result::requests::TaskStartRequest;
    use ait_core::json_support::json;

    let packaged = crate::cli_metadata_asset::packaged_inventory_ref().unwrap();
    let name = "cli_task_start";
    for language in ["napi", "python"] {
        let schema =
            &packaged["native_requests"][language][name]["request_schema"]["properties"]["request"];
        assert_eq!(
            schema["properties"]["target_branch"],
            json!({
                "anyOf": [{"type": "string", "default": null}, {"type": "null"}],
                "default": null
            }),
            "{language}.{name}"
        );
        assert_eq!(schema["required"], json!(["intent"]));
        assert_eq!(schema["additionalProperties"], false);
    }
    for (value, target) in [
        (json!({"intent": "Task target parity"}), None),
        (
            json!({"intent": "Task target parity", "target_branch": null}),
            None,
        ),
        (
            json!({"intent": "Task target parity", "target_branch": "A"}),
            Some("A"),
        ),
    ] {
        let start = TaskStartRequest::from_value(&value).unwrap();
        assert_eq!(start.target_branch.as_deref(), target);
    }
    for target in [json!(false), json!(1), json!([]), json!({})] {
        let value = json!({"intent": "Task target parity", "target_branch": target});
        assert!(TaskStartRequest::from_value(&value).is_err());
    }
}

#[test]
fn inline_team_session_numbers_match_parser_and_packaged_controls() {
    use clap::Parser;

    let actual = super::cli_metadata::command_inventory();
    let packaged = crate::cli_metadata_asset::packaged_inventory_ref().unwrap();
    let path = ["team", "session", "ensure"].map(str::to_string);
    let help = super::cli_metadata::help(&path).to_value();
    for inventory in [&actual, packaged] {
        let ensure = inventory["commands"]
            .as_array()
            .unwrap()
            .iter()
            .find(|row| row["canonical_command"] == "team.session.ensure")
            .unwrap();
        for args in [&ensure["args"], &help["result"]["data"]["arguments"]] {
            for id in ["agent", "role"] {
                let argument = args
                    .as_array()
                    .unwrap()
                    .iter()
                    .find(|arg| arg["id"] == id)
                    .unwrap();
                assert_eq!(argument["value_type"], "integer", "{id}");
            }
        }
    }
    for (agent, role) in [
        ("0", None),
        ("1", Some("0")),
        ("4294967295", Some("4294967295")),
    ] {
        let mut argv = vec!["ait", "team", "session", "ensure", "--agent", agent];
        if let Some(role) = role {
            argv.extend(["--role", role]);
        }
        let parsed = super::Cli::try_parse_from(argv).unwrap();
        match parsed.command {
            super::Commands::Team {
                command:
                    super::TeamCommand::Session {
                        command:
                            super::TeamSessionCommand::Ensure {
                                agent: actual_agent,
                                role: actual_role,
                                ..
                            },
                    },
            } => {
                assert_eq!(actual_agent, agent.parse::<u32>().unwrap());
                assert_eq!(actual_role, role.map(|value| value.parse::<u32>().unwrap()));
            }
            _ => panic!("Expected the typed team session ensure parser"),
        }
    }
    for id in ["agent", "role"] {
        for value in ["not-an-integer", "1.5", "", "-1", "4294967296"] {
            for equals in [false, true] {
                let mut argv = vec!["ait", "team", "session", "ensure"]
                    .into_iter()
                    .map(str::to_string)
                    .collect::<Vec<_>>();
                if id == "role" {
                    argv.extend(["--agent".into(), "1".into()]);
                }
                if equals {
                    argv.push(format!("--{id}={value}"));
                } else {
                    argv.extend([format!("--{id}"), value.into()]);
                }
                let error = super::Cli::try_parse_from(&argv)
                    .err()
                    .expect("Invalid u32 must fail before operation entry");
                let completion = super::cli_metadata::parse_failure(
                    &argv.iter().map(Into::into).collect::<Vec<_>>(),
                    &error,
                )
                .to_value();
                assert_eq!(completion["exit_code"], 2);
                assert_eq!(completion["result"]["outcome"], "error");
                assert_eq!(completion["result"]["error"]["code"], "cli.invalid_usage");
                assert_eq!(
                    completion["result"]["error"]["details"]["target_path"],
                    help["result"]["data"]["target_path"]
                );
                assert_eq!(completion["result"]["data"]["operation_started"], false);
            }
        }
    }
    let argv = ["ait", "team", "session", "ensure", "--help"];
    let error = super::Cli::try_parse_from(argv).err().unwrap();
    assert_eq!(
        super::cli_metadata::parse_failure(&argv.map(Into::into), &error).to_value(),
        help
    );
}
