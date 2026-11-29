//! Pure metadata from the actual parser, shared by every native frontend.
use super::Cli;
#[cfg(test)]
use crate::cli_result::RESULT_CONTRACT;
use crate::cli_result::{CliCompletion, CliOutcome, CliUsageFailure};
use ait_core::json_support::{json, JsonValue};
use clap::CommandFactory;
#[cfg(test)]
use sha2::{Digest, Sha256};

fn command_prefix(args: &[std::ffi::OsString]) -> (Vec<String>, clap::Command, usize) {
    let root = parser();
    let mut command = &root;
    let mut path = Vec::new();
    let mut index = 1;
    while let Some(segment) = args.get(index).and_then(|arg| arg.to_str()) {
        if segment == "help"
            && command
                .get_subcommands()
                .any(|child| child.get_name() == "help")
        {
            if args
                .get(index + 1)
                .is_some_and(|arg| arg == "--help" || arg == "-h")
            {
                path.push("help".into());
                command = command.find_subcommand("help").unwrap();
                index += 1;
                break;
            }
            index += 1;
            continue;
        }
        let Some(child) = command.get_subcommands().find(|child| {
            child.get_name() != "help"
                && (child.get_name() == segment
                    || child.get_all_aliases().any(|alias| alias == segment))
        }) else {
            break;
        };
        path.push(child.get_name().to_string());
        command = child;
        index += 1;
    }
    (path, command.clone(), index)
}

pub(crate) fn parse_failure(args: &[std::ffi::OsString], error: &clap::Error) -> CliCompletion {
    use clap::error::{ContextKind, ErrorKind};
    let (path, command, consumed) = command_prefix(args);
    if error.kind() == ErrorKind::DisplayVersion {
        return crate::cli_result::cli_version();
    }
    let namespace_only = consumed == args.len()
        && command
            .get_subcommands()
            .any(|child| child.get_name() != "help");
    if error.kind() == ErrorKind::DisplayHelp || namespace_only {
        return help(&path);
    }
    let argument = error.get(ContextKind::InvalidArg).map(ToString::to_string);
    let removed = argument.as_deref().is_some_and(|arg| {
        ["--json", "--full", "--include-text"].contains(&arg.split('=').next().unwrap_or(arg))
    });
    let kind = if removed {
        "removed_output_option"
    } else {
        match error.kind() {
            ErrorKind::InvalidSubcommand => "unknown_command",
            ErrorKind::UnknownArgument => "unknown_option",
            ErrorKind::MissingRequiredArgument
            | ErrorKind::MissingSubcommand
            | ErrorKind::TooFewValues => "missing_argument",
            ErrorKind::ArgumentConflict => "conflicting_arguments",
            _ => "invalid_value",
        }
    };
    let corrected_invocation = removed.then(|| corrected_invocation(args));
    crate::cli_result::cli_usage_error(CliUsageFailure {
        kind: kind.into(),
        target_path: canonical_path(&path),
        message: if removed {
            "AIT emits one compact JSON result. Remove the retired output option and invoke the command explicitly.".into()
        } else {
            crate::cli_result::redact_text(&error.to_string())
        },
        argument,
        value: error
            .get(ContextKind::InvalidValue)
            .map(|value| crate::cli_result::redact_text(&value.to_string())),
        constraints: Some(json!(constraints(&command))),
        corrected_invocation,
    })
}

fn corrected_invocation(args: &[std::ffi::OsString]) -> Vec<String> {
    let root = parser();
    let mut command = &root;
    let mut result = vec!["ait".to_string()];
    let mut index = 1;
    while index < args.len() {
        let token = args[index].to_string_lossy();
        if token == "--" {
            result.extend(
                args[index..]
                    .iter()
                    .map(|value| value.to_string_lossy().into_owned()),
            );
            break;
        }
        let name = token.split('=').next().unwrap_or(&token);
        if ["--json", "--full", "--include-text"].contains(&name) {
            index += 1;
            continue;
        }
        if let Some(child) = command.get_subcommands().find(|child| {
            child.get_name() == token || child.get_all_aliases().any(|alias| alias == token)
        }) {
            command = child;
            result.push(token.into_owned());
            index += 1;
            continue;
        }
        let argument = command.get_arguments().find(|arg| {
            arg.get_long()
                .is_some_and(|long| name == format!("--{long}"))
                || arg
                    .get_short()
                    .is_some_and(|short| name == format!("-{short}"))
                || arg
                    .get_all_aliases()
                    .unwrap_or_default()
                    .iter()
                    .any(|alias| name == format!("--{alias}"))
        });
        result.push(token.to_string());
        if let Some(arg) = argument.filter(|arg| arg.get_action().takes_values()) {
            let inline = usize::from(token.contains('='));
            let count = arg
                .get_num_args()
                .map_or(1, |range| range.max_values())
                .saturating_sub(inline);
            for _ in 0..count {
                let Some(next) = args.get(index + 1) else {
                    break;
                };
                let value = next.to_string_lossy();
                if value == "--"
                    || (value.starts_with('-')
                        && !arg.is_allow_hyphen_values_set()
                        && !(arg.is_allow_negative_numbers_set() && value.parse::<f64>().is_ok()))
                {
                    break;
                }
                index += 1;
                result.push(value.into_owned());
            }
        }
        index += 1;
    }
    crate::cli_result::redact_invocation(&result)
}

pub(crate) fn parser() -> clap::Command {
    let mut command = Cli::command().color(clap::ColorChoice::Never);
    command.build();
    command
}

pub(crate) fn canonical_path(path: &[String]) -> Vec<String> {
    let mut path = path.to_vec();
    if path.first().is_some_and(|segment| segment == "snapshot") {
        path[0] = "commit".into();
        if path.get(1).is_some_and(|segment| segment == "create") {
            path.remove(1);
        }
    }
    if path.first().is_some_and(|segment| segment == "line") {
        path[0] = "branch".into();
    }
    path
}

pub(crate) fn canonical_matches(matches: &clap::ArgMatches) -> String {
    let mut current = matches;
    let mut path = Vec::new();
    while let Some((name, child)) = current.subcommand() {
        path.push(name.to_string());
        current = child;
    }
    if path == ["commit"] || path == ["snapshot", "create"] {
        "commit.create".into()
    } else {
        canonical_path(&path).join(".")
    }
}

#[cfg(test)]
fn arguments(command: &clap::Command) -> Vec<JsonValue> {
    command.get_arguments().map(|arg| {
        let mut value = json!({
            "id":arg.get_id().as_str(), "short":arg.get_short().map(|c| c.to_string()), "long":arg.get_long(),
            "aliases":arg.get_all_aliases().unwrap_or_default(),
            "visible_aliases":arg.get_visible_aliases().unwrap_or_default(),
            "short_aliases":arg.get_all_short_aliases().unwrap_or_default().into_iter().map(|c| c.to_string()).collect::<Vec<_>>(),
            "required":arg.is_required_set(), "hidden":arg.is_hide_set(), "index":arg.get_index(),
            "action":format!("{:?}",arg.get_action()), "num_args":arg.get_num_args().map(|n| n.to_string()),
            "default_values":arg.get_default_values().iter().map(|v| v.to_string_lossy().into_owned()).collect::<Vec<_>>(),
            "possible_values":arg.get_possible_values().iter().map(|v| v.get_name()).collect::<Vec<_>>(),
            "conflicts":command.get_arg_conflicts_with(arg).iter().map(|a| a.get_id().as_str()).collect::<Vec<_>>(),
            "exclusive":arg.is_exclusive_set(), "require_equals":arg.is_require_equals_set(),
            "allow_hyphen_values":arg.is_allow_hyphen_values_set(), "allow_negative_numbers":arg.is_allow_negative_numbers_set(),
            "trailing_var_arg":arg.is_trailing_var_arg_set(), "last":arg.is_last_set(), "ignore_case":arg.is_ignore_case_set(),
            "value_delimiter":arg.get_value_delimiter().map(|c| c.to_string()),
            "value_terminator":arg.get_value_terminator().map(|v| v.as_str()),
            "help":arg.get_help().map(ToString::to_string), "long_help":arg.get_long_help().map(ToString::to_string),
            "value_names":arg.get_value_names().unwrap_or_default().iter().map(|v| v.as_str()).collect::<Vec<_>>(),
            "value_hint":format!("{:?}",arg.get_value_hint()), "global":arg.is_global_set(),
        });
        let source=source_argument(command,arg.get_id().as_str());
        value["value_type"]=json!(source.as_ref().and_then(|source|source.get("value_type")).and_then(JsonValue::as_str).unwrap_or(if arg.get_action().takes_values() {"string"} else {"boolean"}));
        if let Some(source)=source {
            for field in ["requires","requires_all","required_unless_present"] {
                if let Some(constraint)=source.get(field) {value[field]=constraint.clone();}
            }
        }
        value.as_object_mut().unwrap().retain(|_, field| {
            !field.is_null() && field != &JsonValue::Bool(false) && !field.as_array().is_some_and(Vec::is_empty)
        });
        value
    }).collect()
}

// Clap exposes conflicts and groups, but does not expose Arg::requires. Read
// those declarations from this executable's included Rust parser source. Group
// names identify both flattened Args structs and inline subcommand variants.
#[cfg(test)]
fn source_argument(command: &clap::Command, id: &str) -> Option<JsonValue> {
    use quote::ToTokens;
    use std::collections::BTreeMap;
    static SOURCE: std::sync::OnceLock<BTreeMap<(String, String), JsonValue>> =
        std::sync::OnceLock::new();
    let source = SOURCE.get_or_init(|| {
        let mut result = BTreeMap::new();
        let mut add_fields = |scope: String, fields: syn::Fields| {
            for field in fields {
                let Some(name) = field.ident.as_ref().map(ToString::to_string) else {
                    continue;
                };
                let ty = field.ty.to_token_stream().to_string();
                let attributes = field
                    .attrs
                    .iter()
                    .filter(|attribute| attribute.path().is_ident("arg"))
                    .map(|attribute| attribute.meta.to_token_stream().to_string())
                    .collect::<Vec<_>>()
                    .join(" ");
                let value_type = if ty == "bool" {
                    "boolean"
                } else if ty.contains("usize")
                    || ty.contains("u32")
                    || ty.contains("u64")
                    || ty.contains("i64")
                {
                    "integer"
                } else if ty.contains("f64") {
                    "number"
                } else if ty.contains("PathBuf") {
                    "path"
                } else {
                    "string"
                };
                let mut spec = json!({"value_type":value_type});
                for key in ["requires", "required_unless_present"] {
                    let pattern = format!("{key} = \"");
                    if let Some(start) = attributes.find(&pattern) {
                        let rest = &attributes[start + pattern.len()..];
                        if let Some(end) = rest.find('"') {
                            spec[key] = json!(&rest[..end]);
                        }
                    }
                }
                if let Some(start) = attributes.find("requires_all = [") {
                    let rest = &attributes[start + "requires_all = [".len()..];
                    if let Some(end) = rest.find(']') {
                        spec["requires_all"] = json!(rest[..end]
                            .split('"')
                            .enumerate()
                            .filter_map(|(index, value)| (index % 2 == 1).then_some(value))
                            .collect::<Vec<_>>());
                    }
                }
                let key = (scope.clone(), name);
                if let Some(previous) = result.insert(key.clone(), spec.clone()) {
                    assert_eq!(previous, spec, "Ambiguous parser metadata group {key:?}");
                }
            }
        };
        let source = syn::parse_file(include_str!("cli_args.rs"))
            .expect("The compiled CLI parser source must parse");
        for item in source.items {
            match item {
                syn::Item::Struct(item) => add_fields(item.ident.to_string(), item.fields),
                syn::Item::Enum(item) => {
                    for variant in item.variants {
                        add_fields(variant.ident.to_string(), variant.fields);
                    }
                }
                _ => {}
            }
        }
        result
    });
    command.get_groups().find_map(|group| {
        source
            .get(&(group.get_id().as_str().to_string(), id.to_string()))
            .cloned()
    })
}

fn constraints(command: &clap::Command) -> Vec<JsonValue> {
    command
        .get_groups()
        .map(|group| {
            json!({
                "id":group.get_id().as_str(), "required":group.is_required_set(),
                "args":group.get_args().map(|v| v.as_str()).collect::<Vec<_>>(),
            })
        })
        .collect()
}

#[cfg(test)]
fn summary(command: &clap::Command, path: &[String]) -> JsonValue {
    let control = command.get_name() == "help";
    let leaf = command
        .get_subcommands()
        .all(|child| child.get_name() == "help");
    let mut value = json!({
        "name":command.get_name(), "path":path, "kind":if control {"control"} else if leaf {"command"} else {"namespace"},
        "aliases":command.get_all_aliases().collect::<Vec<_>>(), "hidden":command.is_hide_set(),
        "visible_aliases":command.get_visible_aliases().collect::<Vec<_>>(),
        "about":command.get_about().map(ToString::to_string), "long_about":command.get_long_about().map(ToString::to_string),
        "subcommand_negates_reqs":command.is_subcommand_negates_reqs_set(),
        "args_conflicts_with_subcommands":command.is_args_conflicts_with_subcommands_set(),
    });
    if leaf || path == ["commit"] {
        value["canonical_command"] = json!(if control {
            "help".into()
        } else if path == ["commit"] || path == ["snapshot", "create"] {
            "commit.create".into()
        } else {
            canonical_path(path).join(".")
        });
    }
    value
}

#[cfg(test)]
fn help_data(command: &clap::Command, path: &[String]) -> JsonValue {
    let arguments = arguments(command)
        .into_iter()
        .filter(|argument| argument["hidden"] != true)
        .collect::<Vec<_>>();
    let children = command
        .get_subcommands()
        .filter(|child| !child.is_hide_set())
        .map(|child| {
            let mut child_path = path.to_vec();
            child_path.push(child.get_name().to_string());
            summary(child, &child_path)
        })
        .collect::<Vec<_>>();
    json!({
        "target_path":path,
        "usage":{"program":"ait", "parameters":arguments.iter().filter_map(|arg| arg["id"].as_str()).collect::<Vec<_>>()},
        "arguments":arguments, "constraints":constraints(command), "children":children,
        "description":command.get_long_about().or(command.get_about()).map(ToString::to_string),
    })
}

fn resolve_help_command<'a>(
    root: &'a clap::Command,
    path: &[String],
) -> (&'a clap::Command, Vec<String>) {
    let mut command = root;
    let mut resolved = Vec::new();
    for segment in path {
        let Some(child) = command.get_subcommands().find(|child| {
            child.get_name() == segment || child.get_all_aliases().any(|alias| alias == segment)
        }) else {
            break;
        };
        resolved.push(child.get_name().to_string());
        command = child;
    }
    (command, resolved)
}

pub(crate) fn help(path: &[String]) -> CliCompletion {
    let path = canonical_path(path);
    let root = parser();
    let (_, resolved) = resolve_help_command(&root, &path);
    if let Some(segment) = path.get(resolved.len()) {
        return crate::cli_result::cli_usage_error(CliUsageFailure {
            kind: "unknown_command".into(),
            target_path: resolved,
            message: format!("Unknown command path segment `{segment}`."),
            argument: Some(segment.clone()),
            value: None,
            constraints: None,
            corrected_invocation: None,
        });
    }
    let inventory = match crate::cli_metadata_asset::packaged_inventory_ref() {
        Ok(inventory) => inventory,
        Err(error) => {
            return CliCompletion::failure(
                Some("help"),
                "cli.control_metadata_unavailable",
                error,
                1,
            )
        }
    };
    let data = &inventory["controls"]["help"][resolved.join(".")]["result"]["data"];
    if !data.is_object() {
        return CliCompletion::failure(
            Some("help"),
            "cli.control_metadata_unavailable",
            "Packaged help target is missing.".into(),
            1,
        );
    }
    CliCompletion::new(Some("help"), CliOutcome::Ok, data.clone(), 0)
}

#[cfg(test)]
fn inventory(
    root: &clap::Command,
    command: &clap::Command,
    parents: &[String],
    requests: &JsonValue,
    rows: &mut Vec<JsonValue>,
    help: &mut JsonValue,
) {
    let mut source_path = parents.to_vec();
    source_path.push(command.get_name().to_string());
    let path = &source_path[1..];
    let canonical = canonical_path(path);
    let (help_command, resolved) = resolve_help_command(root, &canonical);
    assert_eq!(
        resolved.len(),
        canonical.len(),
        "Packaged help path {path:?}"
    );
    help[path.join(".")] = CliCompletion::new(
        Some("help"),
        CliOutcome::Ok,
        help_data(help_command, &resolved),
        0,
    )
    .to_value();
    if command.get_name() == "help" {
        return;
    }
    let mut value = summary(command, path);
    value["parser_path"] = json!(source_path);
    value["path"] = json!(source_path);
    value["args"] = json!(arguments(command));
    value["groups"] = json!(constraints(command));
    if let Some(id) = value["canonical_command"].as_str().map(str::to_owned) {
        value["facade"] = crate::cli_registry::metadata_with_requests(&id, requests)
            .expect("Every actual parser leaf needs a registered native completion policy.");
    }
    rows.push(value);
    for child in command.get_subcommands() {
        inventory(root, child, &source_path, requests, rows, help);
    }
}

#[cfg(test)]
pub(crate) fn command_inventory() -> JsonValue {
    command_inventory_with_requests(crate::cli_registry::request_catalog())
}

#[cfg(test)]
pub(crate) fn command_inventory_with_requests(requests: &JsonValue) -> JsonValue {
    let command = parser();
    let mut rows = Vec::new();
    let mut help = json!({});
    inventory(&command, &command, &[], requests, &mut rows, &mut help);
    json!({
        "schema":"ait.language-cli-inventory/v1", "source_path":"rust/crates/ait-cli/src/main_app/cli_args.rs",
        "source_sha256":format!("{:x}",Sha256::digest(include_bytes!("cli_args.rs"))), "result_contract":RESULT_CONTRACT, "commands":rows,
        "result_descriptors":crate::cli_result::command_descriptors(),
        "result_schemas":crate::cli_schemas::catalog(), "native_requests":requests,
        "controls":{
            "help":help, "version":crate::cli_result::cli_version().to_value(),
            "usage":{
                "exit_code":2, "command":null,
                "kinds":crate::cli_result::USAGE_FAILURE_KINDS,
                "codes":{"default":"cli.invalid_usage","removed_output_option":"cli.removed_output_option","unavailable_frontend_operation":"cli.unavailable_frontend_operation"},
                "removed_output_options":["--json","--full","--include-text"],
                "redaction":{"replacement":"[REDACTED]","sensitive_option_names":["token","password","secret","authorization","api-key","access-token","refresh-token"]},
            },
        },
    })
}
