//! Current defaults are decoded from the shared packaged resource.

pub(crate) fn current() -> Result<[(&'static str, &'static str); 4], String> {
    let resource = crate::team_template_resources::templates()?;
    Ok(std::array::from_fn(|index| resource.role(index as u32)))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn built_in_roles_own_context_recovery_solo_boundaries_and_guarded_delivery() {
        for (_, body) in current().unwrap() {
            assert!(
                body.contains("Reuse complete role and applicable repository guidance (AGENTS.md; CLAUDE.md for Claude Agents) already in context")
            );
            assert!(body.contains("A new Task in the same session/repository/scope"));
            assert!(body.contains("a new round needs findings and candidate differences"));
            assert!(body.contains("After compaction re-read applicable repository guidance"));
            assert!(body.contains("it does not prove retained context"));
            assert!(body.contains("new solo work follows repository guidance without a team role"));
            assert!(body.contains("until explicit handoff"));
            assert!(body.contains("this full role and current card"));
        }
        let coordinator = current().unwrap()[0].1;
        for rule in [
            "Every Developer order names local or the configured remote",
            "other sessions may work locally without your dispatch",
            "Determine each action's owner from assignments, never file type",
            "Define only applicable contracts before dependent work",
            "Reopen decisions only for new conflicting evidence",
            "define requirement start/end and participating work",
            "separate uncached input, cached input and output",
            "Compare total cost, calls and context volume",
            "when the assigned Reviewer is busy, first reuse a suitable idle Reviewer with a verified session.",
            "Local assignment and review need no ait-server registration.",
            "Do not block on a native wait for other sessions (Codex `wait_threads`) unless the owner explicitly re-enables it",
            "recover sessions proven missing in their original native store",
        ] {
            assert!(coordinator.contains(rule), "missing PM rule: {rule}");
        }
        let developer = current().unwrap()[1].1;
        assert!(developer.contains("--remote <remote-name>"));
        assert!(developer.contains("unscoped shortcut"));
        assert!(developer.contains("Implement, run focused checks"));
        assert!(developer.contains("not round count"));
        assert!(developer.contains(
            "Reuse results only with valid candidate/inputs, relevant environment and coverage"
        ));
        assert!(developer
            .contains("query `ait team contacts` only for missing, stale or conflicting bindings"));
        let reviewer = current().unwrap()[2].1;
        for rule in [
            "fresh candidates default to `ai_only_experimental`",
            "A valid explicit author mode takes precedence",
            "A stored default alone is not mandatory Policy",
            "Missing Reviewer assignment requires action",
            "Sealed candidates retain their original mode, hash, Job and evidence",
            "reject a conflicting explicit mode without relabeling or replacement CI",
            "Use your own verified session and current Reviewer role.",
            "Local review needs no ait-server registration.",
            "Local approval cannot replace remote sign-off.",
            "resolve the configured default through AIT",
            "ait workflow ready <task-id> --apply --remote <remote-name>",
            "four-field identity",
            "never authored implementation or an unannounced replacement",
            "ait workflow finish <task-id> --apply --remote <remote-name>",
            "required CI/attestation/Policy",
            "retry failed recipients only",
            "open findings, immutable delta from your reviewed candidate",
            "expand for new risk/gaps, not round count",
            "Developer results replace no independent review, required check or aggregate gate",
            "explicit immediate-CI/delivery requests may override five",
            "never bypass Workflow finish with a direct finalizer",
            "Own failed-CI investigation and finding closure",
            "keep the original CI cause UNKNOWN",
        ] {
            assert!(reviewer.contains(rule), "missing Reviewer rule: {rule}");
        }
    }

    #[test]
    fn bundled_duties_preserve_complete_current_workflow_rules() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../docs/roles");
        for (index, (name, body)) in current().unwrap().into_iter().enumerate() {
            for removed in [
                "Read this complete role at startup",
                "read pinned role, AGENTS",
            ] {
                assert!(
                    !body.contains(removed),
                    "redundant AGENTS reading rule: {name}"
                );
            }
            assert!(
                body.contains("[plan-ref:"),
                "missing role Plan identity: {name}"
            );
            assert!(body.ends_with('\n'), "missing trailing newline: {name}");
            for field in [
                "## Role responsibilities",
                "**When to assign**",
                "**Inputs**",
                "**Decisions**",
                "**Acceptance and handoff**",
            ] {
                assert!(
                    body.contains(field),
                    "missing generic duty field {field}: {name}"
                );
            }
            // Native code Snapshot CI intentionally has no Plan-managed Markdown.
            if root.is_dir() {
                let local = std::fs::read_to_string(root.join(name)).unwrap();
                assert_eq!(local.lines().next(), body.lines().next());
                if index < 3 {
                    let duty = local.split("\n\n").nth(1).unwrap();
                    assert_eq!(body.split("\n\n").nth(1), Some(duty), "{name}");
                    assert_eq!(body.matches(duty).count(), 1, "{name}");
                }
                let workflow = "\n\nHandoffs contain only";
                assert_eq!(
                    local.split_once(workflow).unwrap().1,
                    body.split_once(workflow).unwrap().1,
                    "workflow drift: {name}"
                );
            }
        }
    }
}
