const TASK_TERMINAL_STATUSES: &[&str] = &[
    "completed",
    "abandoned",
    "canceled",
    "later_promotion_excluded",
];

const CHANGE_TERMINAL_STATUSES: &[&str] = &["landed", "archived", "abandoned", "canceled"];

pub(crate) fn project_change_inventory(payload: &JsonValue, all: bool) -> JsonValue {
    agent_list_json_payload(payload, all, CHANGE_TERMINAL_STATUSES)
}

pub(crate) fn format_change_inventory(
    payload: &JsonValue,
    all: bool,
    scope: &crate::binding_services::PlanScope,
) -> Result<String, String> {
    let rows = payload
        .as_array()
        .ok_or("Change list payload must decode to an array.")?;
    let columns: &[&str] = if rows
        .iter()
        .any(|row| row.get("publication_state").is_some())
    {
        &["task_id", "status", "publication_state", "title"]
    } else {
        &["task_id", "status", "title"]
    };
    Ok(agent_list_text(
        rows,
        columns,
        all,
        CHANGE_TERMINAL_STATUSES,
        Some("open"),
        &scoped_all_command("ait change list", scope.local, scope.remote_name.as_deref()),
    ))
}

pub(crate) fn project_commit_inventory(payload: &JsonValue, all: bool) -> JsonValue {
    bounded_ordered_json_payload(payload, all, DEFAULT_AGENT_TEXT_LIST_LIMIT)
}

pub(crate) fn format_commit_inventory(payload: &JsonValue, all: bool) -> Result<String, String> {
    let public = crate::cli_result::project_owned_data(
        crate::cli_result::CliCommandId::CommitList,
        &json!({"items":payload}),
    )?;
    let rows = public["items"]
        .as_array()
        .ok_or("Commit list payload must decode to an array.")?;
    Ok(bounded_evidence_text(
        rows,
        &["commit_id", "branch_name", "message"],
        all,
        DEFAULT_AGENT_TEXT_LIST_LIMIT,
        "ait commit list --all",
    ))
}

pub(crate) fn project_task_inventory(payload: &JsonValue, all: bool) -> JsonValue {
    agent_list_json_payload(payload, all, TASK_TERMINAL_STATUSES)
}

pub(crate) fn task_inventory_result_data(
    payload: &JsonValue,
    all: bool,
    local: bool,
    remote: Option<&str>,
) -> Result<JsonValue, String> {
    scoped_inventory_result_data(
        payload,
        all,
        local,
        remote,
        "ait task list",
        TASK_TERMINAL_STATUSES,
    )
}

pub(crate) fn change_inventory_result_data(
    payload: &JsonValue,
    all: bool,
    local: bool,
    remote: Option<&str>,
) -> Result<JsonValue, String> {
    scoped_inventory_result_data(
        payload,
        all,
        local,
        remote,
        "ait change list",
        CHANGE_TERMINAL_STATUSES,
    )
}

fn scoped_inventory_result_data(
    payload: &JsonValue,
    all: bool,
    local: bool,
    remote: Option<&str>,
    command: &str,
    terminal_statuses: &[&str],
) -> Result<JsonValue, String> {
    let rows = payload
        .as_array()
        .ok_or("Native inventory must be an array")?;
    let (items, total, inventory_total) = select_agent_list_rows(rows, all, terminal_statuses);
    let shown = items.len();
    let selection = if all { "all" } else { "open" };
    let remote = remote.map(str::trim).filter(|name| !name.is_empty());
    let mut result = json!({"items":items,"shown":shown,"total":total,"inventory_total":inventory_total,
        "selection":selection,"completeness":if shown==total {"complete"} else {"bounded"},
        "scope":{"local":local,"remote_name":remote,"all":all}});
    if shown < total {
        result["omitted_scope"] = json!({"selection":selection,"remaining":total-shown});
        result["next_action"] =
            json!({"code":"list_remaining","command":scoped_all_command(command, local, remote)});
    }
    Ok(result)
}

pub(crate) fn format_task_inventory(
    payload: &JsonValue,
    all: bool,
    scope: &crate::binding_services::PlanScope,
) -> Result<String, String> {
    let rows = payload
        .as_array()
        .ok_or("task list payload must decode to a JSON array.")?;
    let columns: &[&str] = if rows
        .iter()
        .any(|row| row.get("publication_state").is_some())
    {
        &["task_id", "status", "publication_state", "title"]
    } else {
        &["task_id", "status", "title"]
    };
    Ok(agent_list_text(
        rows,
        columns,
        all,
        TASK_TERMINAL_STATUSES,
        Some("open"),
        &scoped_all_command("ait task list", scope.local, scope.remote_name.as_deref()),
    ))
}
