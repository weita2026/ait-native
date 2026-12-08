//! Native sidebar project identity follows the authoritative repository directory.
use ait_core::json_support::{json, JsonValue};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, HashSet},
    path::Path,
};

pub(super) const AMBIGUOUS_ROOTS: &str =
    "Ambiguous native project roots; no project created or renamed";

pub(crate) fn project_folder_name(root: &Path) -> Result<&str, String> {
    if !root.is_absolute() {
        return Err("Team project directory must be absolute".into());
    }
    root.file_name()
        .and_then(|s| s.to_str())
        .filter(|s| !s.is_empty())
        .ok_or_else(|| "Team project directory must have a UTF-8 folder name".into())
}

pub(super) fn ensure_project(
    root: &Path,
    rpc: impl FnMut(&str, JsonValue) -> Result<JsonValue, String>,
) -> Result<String, String> {
    resolve_project(root, None, rpc).map(|selection| selection.id)
}

pub(super) struct ProjectSelection {
    pub id: String,
    pub caller_verified: bool,
}

pub(super) fn resolve_project(
    root: &Path,
    caller: Option<&str>,
    rpc: impl FnMut(&str, JsonValue) -> Result<JsonValue, String>,
) -> Result<ProjectSelection, String> {
    select_project(root, caller, true, rpc)?.ok_or("Missing native project ID".into())
}

pub(super) fn inspect_project(
    root: &Path,
    caller: Option<&str>,
    rpc: impl FnMut(&str, JsonValue) -> Result<JsonValue, String>,
) -> Result<Option<ProjectSelection>, String> {
    select_project(root, caller, false, rpc)
}

fn select_project(
    root: &Path,
    caller: Option<&str>,
    reconcile: bool,
    mut rpc: impl FnMut(&str, JsonValue) -> Result<JsonValue, String>,
) -> Result<Option<ProjectSelection>, String> {
    let name = project_folder_name(root)?;
    let exact_roots = json!([{"path":root}]);
    let mut cursor = JsonValue::Null;
    let mut seen = HashSet::new();
    let mut projects_by_id = BTreeMap::<String, Vec<JsonValue>>::new();
    let mut shared_root = false;
    let mut complete = false;
    for _ in 0..64 {
        let page = rpc("project/list", json!({"cursor":cursor,"limit":100}))?;
        let projects = page["data"]
            .as_array()
            .ok_or("Invalid native project inventory")?;
        for project in projects {
            let roots = project["roots"]
                .as_array()
                .ok_or("Invalid native project roots")?;
            if roots.iter().any(|entry| entry["path"] == json!(root)) {
                if roots.len() != 1 {
                    shared_root = true;
                } else {
                    if project["roots"] != exact_roots {
                        return Err("Invalid native exact-root project entry".into());
                    }
                    project["id"]
                        .as_str()
                        .filter(|s| !s.is_empty())
                        .ok_or("Missing native project ID")?;
                }
            }
            if let Some(id) = project["id"].as_str().filter(|s| !s.is_empty()) {
                projects_by_id
                    .entry(id.to_owned())
                    .or_default()
                    .push(project.clone());
            }
        }
        match page.get("nextCursor") {
            Some(JsonValue::Null) => {
                complete = true;
                break;
            }
            Some(value) if value.as_str().is_some_and(|s| !s.is_empty()) => {
                if !seen.insert(value.as_str().unwrap().to_owned()) {
                    return Err("Native project inventory cursor repeated".into());
                }
                cursor = value.clone();
            }
            _ => return Err("Invalid native project cursor".into()),
        }
    }
    if !complete {
        return Err("Native project inventory incomplete".into());
    }
    let matching = projects_by_id
        .iter()
        .filter(|(_, rows)| rows.iter().any(|project| project["roots"] == exact_roots))
        .map(|(id, rows)| {
            let first = &rows[0];
            if rows
                .iter()
                .any(|row| row["roots"] != exact_roots || row["name"] != first["name"])
            {
                return Err(
                    "Inconsistent native project rows; no project created or renamed".to_string(),
                );
            }
            Ok((id, first, rows.len() > 1))
        })
        .collect::<Result<Vec<_>, _>>()?;
    if matching.len() > 1 {
        let ambiguity = AMBIGUOUS_ROOTS;
        let caller = caller.ok_or(ambiguity)?;
        let evidence = rpc(
            "thread/read",
            json!({"threadId":caller,"includeTurns":false}),
        )?;
        let thread = &evidence["thread"];
        let id = thread["projectId"].as_str().ok_or(ambiguity)?;
        if thread["id"] != caller
            || thread["cwd"] != json!(root)
            || thread["archived"] == true
            || !matching
                .iter()
                .any(|(matched, _, _)| matched.as_str() == id)
        {
            return Err(ambiguity.into());
        }
        let verified = rpc("project/read", json!({"projectId":id}))?;
        if verified["project"]["id"] != id || verified["project"]["roots"] != exact_roots {
            return Err(ambiguity.into());
        }
        return Ok(Some(ProjectSelection {
            id: id.to_owned(),
            caller_verified: true,
        }));
    }
    if matching.is_empty() && shared_root {
        return Err(
            "Only a shared multi-root project matches; reconcile without renaming it".into(),
        );
    }
    let project = if let Some((id, project, duplicate)) = matching.into_iter().next() {
        if duplicate {
            let read = rpc("project/read", json!({"projectId":id}))?;
            if read["project"]["id"] != id.as_str()
                || read["project"]["roots"] != exact_roots
                || read["project"]["name"] != project["name"]
            {
                return Err(
                    "Repeated native project does not match readback; no project renamed".into(),
                );
            }
        }
        if duplicate || !reconcile {
            return Ok(Some(ProjectSelection {
                id: id.to_owned(),
                caller_verified: false,
            }));
        }
        if project["name"] != json!(name) {
            rpc("project/update", json!({"projectId":id,"name":name}))?;
            {
                let verified = rpc("project/read", json!({"projectId":id}))?["project"].clone();
                if verified["id"] != json!(id) {
                    return Err("Native project identity changed during readback".into());
                }
                verified
            }
        } else {
            project.clone()
        }
    } else {
        if !reconcile {
            return Ok(None);
        }
        // A lost create reply must reuse the same native project on retry.
        let key = format!(
            "ait-team-project-v1:{:x}",
            Sha256::digest(root.as_os_str().as_encoded_bytes())
        );
        let created = rpc(
            "project/create",
            json!({"name":name,"roots":[{"path":root}],"idempotencyKey":key}),
        )?;
        let id = created["project"]["id"]
            .as_str()
            .filter(|s| !s.is_empty())
            .ok_or("Missing created project ID")?;
        {
            let verified = rpc("project/read", json!({"projectId":id}))?["project"].clone();
            if verified["id"] != json!(id) {
                return Err("Native project identity changed during readback".into());
            }
            verified
        }
    };
    if project["name"] != json!(name) || project["roots"] != json!([{"path":root}]) {
        return Err("Native project directory/name readback did not match".into());
    }
    project["id"]
        .as_str()
        .filter(|s| !s.is_empty())
        .map(|id| {
            Some(ProjectSelection {
                id: id.to_owned(),
                caller_verified: false,
            })
        })
        .ok_or("Missing native project ID".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn project_root(name: &str) -> std::path::PathBuf {
        std::env::temp_dir()
            .join("ait-native-project-tests")
            .join(name)
    }
    #[test]
    fn existing_directory_wins_over_names_and_pagination() {
        let root = project_root("my-app");
        let mut methods = vec![];
        let result=ensure_project(&root, |method, params| {
            methods.push(method.to_owned());
            Ok(match method {
                "project/list" if params["cursor"].is_null() => json!({"data":[{"id":"wrong","name":"my-app","roots":[{"path":project_root("other/my-app")}]}],"nextCursor":"next"}),
                "project/list" => json!({"data":[{"id":"right","name":"old-name","roots":[{"path":root}]}],"nextCursor":null}),
                "project/update" => {assert_eq!(params,json!({"projectId":"right","name":"my-app"}));json!({})},
                "project/read" => json!({"project":{"id":"right","name":"my-app","roots":[{"path":root}]}}),
                _=>panic!("unexpected {method}"),
            })
        }).unwrap();
        assert_eq!(result, "right");
        assert_eq!(
            methods,
            [
                "project/list",
                "project/list",
                "project/update",
                "project/read"
            ]
        );
    }
    #[test]
    fn create_retry_uses_stable_key_and_checks_readback() {
        let root = project_root("my-app");
        let mut keys = vec![];
        for _ in 0..2 {
            assert!(ensure_project(&root, |method, p| {
                Ok(match method {
                    "project/list" => json!({"data":[],"nextCursor":null}),
                    "project/create" => {
                        keys.push(p["idempotencyKey"].clone());
                        json!({"project":{"id":"saved"}})
                    }
                    "project/read" => json!({"project":{"id":"saved","name":"wrong","roots":[]}}),
                    _ => panic!("unexpected mutation"),
                })
            })
            .is_err());
        }
        assert_eq!(keys[0], keys[1]);
    }
    #[test]
    fn ambiguous_roots_and_cursor_loops_never_mutate() {
        let root = project_root("repo");
        let other = project_root("other");
        for page in [
            json!({"data":[{"id":"multi","roots":[{"path":root},{"path":other}]}],"nextCursor":null}),
            json!({"data":[{"id":"a","roots":[{"path":root}]},{"id":"b","roots":[{"path":root}]}],"nextCursor":null}),
            json!({"data":[],"nextCursor":"loop"}),
        ] {
            assert!(ensure_project(&root, |m, _| {
                assert_eq!(m, "project/list");
                Ok(page.clone())
            })
            .is_err());
        }
    }
    #[test]
    fn duplicate_exact_row_requires_native_identity_and_root_readback() {
        let root = project_root("my-app");
        let listed = json!({"id":"same","name":"saved-name","roots":[{"path":root}]});
        let foreign = project_root("elsewhere");
        for (second, read, expected) in [
            (listed.clone(), listed.clone(), Ok("same".to_owned())),
            (
                listed.clone(),
                json!({"id":"other","name":"saved-name","roots":[{"path":root}]}),
                Err("Repeated native project does not match readback; no project renamed".into()),
            ),
            (
                json!({"id":"same","name":"saved-name","roots":[{"path":foreign}]}),
                JsonValue::Null,
                Err("Inconsistent native project rows; no project created or renamed".into()),
            ),
        ] {
            let result = ensure_project(&root, |method, params| {
                Ok(match method {
                    "project/list" => json!({"data":[listed,second],"nextCursor":null}),
                    "project/read" if !read.is_null() => {
                        assert_eq!(params["projectId"], "same");
                        json!({"project":read})
                    }
                    _ => panic!("unexpected {method}"),
                })
            });
            assert_eq!(result, expected);
        }
    }

    #[test]
    fn inspection_never_creates_or_renames_a_project() {
        let root = project_root("my-app");
        for (projects, expected) in [
            (json!([]), None),
            (
                json!([{"id":"exact","name":"old-name","roots":[{"path":root}]}]),
                Some("exact"),
            ),
        ] {
            let selection = inspect_project(&root, None, |method, _| {
                assert_eq!(method, "project/list");
                Ok(json!({"data":projects,"nextCursor":null}))
            })
            .unwrap();
            assert_eq!(
                selection.as_ref().map(|project| project.id.as_str()),
                expected
            );
        }
    }

    #[test]
    fn bound_caller_must_match_the_exact_native_project_and_directory() {
        let root = project_root("my-app");
        let foreign = project_root("elsewhere");
        for (caller_project, caller_root, read_root, expected) in [
            ("right", &root, &root, Some("right")),
            ("foreign", &root, &root, None),
            ("right", &foreign, &root, None),
            ("right", &root, &foreign, None),
        ] {
            let selection = resolve_project(&root, Some("bound"), |method, params| {
                Ok(match method {
                    "project/list" => json!({"data":[
                        {"id":"other","name":"my-app","roots":[{"path":root}]},
                        {"id":"right","name":"my-app","roots":[{"path":root}]}
                    ],"nextCursor":null}),
                    "thread/read" => {
                        assert_eq!(params["threadId"], "bound");
                        json!({"thread":{"id":"bound","cwd":caller_root,"projectId":caller_project}})
                    }
                    "project/read" => {
                        assert_eq!(params["projectId"], "right");
                        json!({"project":{"id":"right","roots":[{"path":read_root}]}})
                    }
                    _ => panic!("unexpected {method}"),
                })
            });
            match expected {
                Some(id) => {
                    let selection = selection.unwrap();
                    assert_eq!(selection.id, id);
                    assert!(selection.caller_verified);
                }
                None => assert!(selection.is_err()),
            }
        }
    }

    #[test]
    fn exact_project_reuse_is_read_only_and_unnamed_root_is_rejected() {
        let root = project_root("repo");
        assert_eq!(ensure_project(&root, |m,_| {
            assert_eq!(m,"project/list");Ok(json!({"data":[{"id":"same","name":"repo","roots":[{"path":root}]}],"nextCursor":null}))
        }).unwrap(), "same");
        assert!(project_folder_name(root.ancestors().last().unwrap()).is_err());
        assert!(project_folder_name(Path::new("relative")).is_err());
    }
    #[test]
    fn dedicated_root_takes_precedence_over_shared_project() {
        let root = project_root("repo");
        let other = project_root("other");
        assert_eq!(
            ensure_project(&root, |m, _| {
                assert_eq!(m, "project/list");
                Ok(json!({"data":[
                {"id":"shared","name":"other","roots":[{"path":other},{"path":root}]},
                {"id":"dedicated","name":"repo","roots":[{"path":root}]}
            ],"nextCursor":null}))
            })
            .unwrap(),
            "dedicated"
        );
    }
}
