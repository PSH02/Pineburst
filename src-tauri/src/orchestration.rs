use std::collections::HashSet;
use std::path::Path;

use crate::models::{
    BurstComponent, BurstWidget, BurstWidgetKind, PineburstConfig, PlaybookConfig, WorkerStatus,
    WorkerTier, WorkerView,
};
use crate::state::HubState;

fn tier_label(tier: WorkerTier) -> &'static str {
    match tier {
        WorkerTier::Heavy => "heavy",
        WorkerTier::Standard => "standard",
        WorkerTier::Fast => "fast",
    }
}

fn worker_status_label(status: WorkerStatus) -> &'static str {
    match status {
        WorkerStatus::Standby => "standby",
        WorkerStatus::Running => "running",
        WorkerStatus::Verifying => "verifying",
        WorkerStatus::Disabled => "disabled",
        WorkerStatus::Exhausted => "exhausted",
    }
}

fn collect_levers(state: &HubState, cfg: &PineburstConfig) -> Vec<BurstWidget> {
    let mut seen = HashSet::new();
    let mut levers: Vec<BurstWidget> = Vec::new();

    for entry in state.widgets.iter() {
        let w = entry.value();
        if w.kind == BurstWidgetKind::Lever {
            seen.insert(w.widget_id.clone());
            levers.push(w.clone());
        }
    }

    for preset in &cfg.presets {
        if preset.kind == BurstWidgetKind::Lever {
            let wid = preset
                .id
                .strip_prefix("lever:")
                .unwrap_or(&preset.id)
                .to_string();
            if !seen.contains(&wid) {
                seen.insert(wid);
                levers.push(crate::config::lever_widget_from_preset(preset));
            }
        }
    }

    levers.sort_by(|a, b| a.widget_id.cmp(&b.widget_id));
    levers
}

fn load_external_skill(workspace_root: &Path, raw_path: Option<&str>) -> Option<(String, String)> {
    let raw = raw_path?.trim();
    if raw.is_empty() {
        return None;
    }
    let candidate = Path::new(raw);
    let resolved = if candidate.is_absolute() {
        candidate.to_path_buf()
    } else {
        workspace_root.join(candidate)
    };
    let content = std::fs::read_to_string(&resolved).ok()?;
    if content.trim().is_empty() {
        return None;
    }
    Some((raw.to_string(), content))
}

fn resolve_playbook<'a>(
    cfg: &'a PineburstConfig,
    name: Option<&str>,
) -> Option<(&'a String, &'a PlaybookConfig)> {
    let target = name?.trim();
    if target.is_empty() {
        return None;
    }
    cfg.orchestration
        .playbooks
        .get_key_value(target)
        .or_else(|| {
            cfg.orchestration
                .playbooks
                .iter()
                .find(|(k, _)| k.eq_ignore_ascii_case(target))
        })
}

fn format_workers_section(workers: &[WorkerView], pool_enabled: bool, default_verify: Option<&str>) -> String {
    let mut out = String::new();
    out.push_str("## Standby Workers\n");
    out.push_str(&format!(
        "- Pool enabled: `{}` | Default verify_cmd: `{}`\n",
        pool_enabled,
        default_verify.unwrap_or("none")
    ));
    if workers.is_empty() {
        out.push_str("- (none registered; register workers via `pine_register_worker` or `.pineburst.json`)\n");
        return out;
    }
    for w in workers {
        out.push_str(&format!(
            "- `{}` ({}): role={}, tier=`{}`, auto_worktree=`{}`, verify_cmd=`{}`, status=`{}`\n",
            w.id,
            w.display_name,
            w.role,
            tier_label(w.tier),
            w.auto_worktree,
            w.verify_cmd.as_deref().unwrap_or("default"),
            worker_status_label(w.status),
        ));
    }
    out
}

fn format_levers_section(levers: &[BurstWidget]) -> String {
    let mut out = String::new();
    out.push_str("## Verification Levers\n");
    out.push_str("- Built-in deterministic levers: `lever:doc-lint`, `lever:repo-audit`, `lever:arch-guard`\n");
    if levers.is_empty() {
        out.push_str("- Custom workspace levers: (none registered)\n");
        return out;
    }
    for lever in levers {
        let buttons: Vec<String> = lever
            .components
            .iter()
            .filter_map(|c| match c {
                BurstComponent::Button {
                    id, label, command, ..
                } => Some(format!("`{id}` (\"{label}\": `{command}`)")) ,
                _ => None,
            })
            .collect();
        let detail = if buttons.is_empty() {
            "no buttons".to_string()
        } else {
            buttons.join(", ")
        };
        out.push_str(&format!("- `{}` ({}): {}\n", lever.widget_id, lever.title, detail));
    }
    out
}

fn format_policies_section(cfg: &PineburstConfig) -> String {
    let guard = &cfg.architecture_guard;
    let gk = &cfg.gatekeeper;
    let mut out = String::new();
    out.push_str("## Architecture Guard & Gatekeeper Policies\n");
    out.push_str(&format!(
        "- Architecture Guard: enabled=`{}`, ratchet_diff_only=`{}`, reconsider_max_diff_lines=`{}`, max_file_lines_on_growth=`{}`\n",
        guard.enabled,
        guard.ratchet_diff_only,
        guard.reconsider_max_diff_lines,
        guard.max_file_lines_on_growth
    ));
    if !guard.canonical.is_empty() {
        let items: Vec<String> = guard
            .canonical
            .iter()
            .map(|c| format!("{} -> `{}`", c.topic, c.path))
            .collect();
        out.push_str(&format!("- Canonical paths: {}\n", items.join("; ")));
    }
    if !guard.do_not_mimic.is_empty() {
        let items: Vec<String> = guard
            .do_not_mimic
            .iter()
            .map(|d| format!("`{}` (prefer `{}`: {})", d.pattern, d.prefer_instead, d.reason))
            .collect();
        out.push_str(&format!("- Do not mimic: {}\n", items.join("; ")));
    }
    if !guard.frozen_paths.is_empty() {
        out.push_str(&format!(
            "- Frozen paths: {}\n",
            guard.frozen_paths.join(", ")
        ));
    }
    if !guard.forbidden_imports.is_empty() {
        let items: Vec<String> = guard
            .forbidden_imports
            .iter()
            .map(|f| format!("`{}` -> `{}`", f.from, f.to))
            .collect();
        out.push_str(&format!("- Forbidden imports: {}\n", items.join(", ")));
    }
    out.push_str(&format!(
        "- Gatekeeper: enabled=`{}`, default_lease_ttl_sec=`{}`, soft_lock_warning=`{}`\n",
        gk.enabled, gk.default_lease_ttl_sec, gk.soft_lock_warning
    ));
    if !gk.protected_paths.is_empty() {
        out.push_str(&format!(
            "- Protected paths (approval gated): {}\n",
            gk.protected_paths.join(", ")
        ));
    }
    if !gk.require_approval_for.is_empty() {
        out.push_str(&format!(
            "- Actions requiring approval: {}\n",
            gk.require_approval_for.join(", ")
        ));
    }
    out
}

fn format_playbook_line(name: &str, pb: &PlaybookConfig, is_active: bool) -> String {
    let marker = if is_active { " [ACTIVE]" } else { "" };
    format!(
        "- `{}`{}: preferred_impl_tier={}, preferred_review_worker={}, require_doc_sync={}, prefer_minimal_diff={}",
        name,
        marker,
        pb.preferred_impl_tier.map(tier_label).unwrap_or("any"),
        pb.preferred_review_worker.as_deref().unwrap_or("any"),
        pb.require_doc_sync
            .map(|v| v.to_string())
            .unwrap_or_else(|| "default".to_string()),
        pb.prefer_minimal_diff
            .map(|v| v.to_string())
            .unwrap_or_else(|| "default".to_string()),
    )
}

/// Render all configured playbooks and the currently active playbook.
pub fn render_playbooks(state: &HubState) -> String {
    let cfg = state.config.read().expect("config lock poisoned").clone();
    let active = state
        .active_playbook
        .read()
        .expect("active_playbook lock poisoned")
        .clone();

    let mut out = String::from("## Playbooks\n");
    if let Some(ref act) = active {
        out.push_str(&format!("- Active playbook: `{act}`\n"));
    } else {
        out.push_str("- Active playbook: `none`\n");
    }

    if cfg.orchestration.playbooks.is_empty() {
        out.push_str("- Configured playbooks: (none; define under `orchestration.playbooks` in `.pineburst.json`)\n");
        return out;
    }

    let mut keys: Vec<&String> = cfg.orchestration.playbooks.keys().collect();
    keys.sort();
    for key in keys {
        let pb = &cfg.orchestration.playbooks[key];
        let is_active = active
            .as_deref()
            .is_some_and(|a| a.eq_ignore_ascii_case(key));
        out.push_str(&format_playbook_line(key, pb, is_active));
        out.push('\n');
    }
    out
}

/// Dynamically synthesize the 5-step Pineburst orchestration skill from live state & config.
/// Returns `(content, source, active_playbook)`.
pub fn render_orchestration_skill(state: &HubState) -> (String, String, Option<String>) {
    let cfg = state.config.read().expect("config lock poisoned").clone();
    let pool = state.worker_pool_snapshot();
    let levers = collect_levers(state, &cfg);
    let active_playbook = state
        .active_playbook
        .read()
        .expect("active_playbook lock poisoned")
        .clone();
    let workspace_root = state.workspace_root();
    let external = load_external_skill(&workspace_root, cfg.orchestration.external_skill_path.as_deref());

    let source = if external.is_some() {
        "external".to_string()
    } else if !cfg.orchestration.custom_rules.is_empty() {
        "generated+custom".to_string()
    } else {
        "generated".to_string()
    };

    let mut out = String::new();
    out.push_str("# Pineburst Orchestration Protocol\n");
    out.push_str(&format!(
        "Enabled: `{}` | Escalation Policy: `{}` | Active Playbook: `{}`\n\n",
        cfg.orchestration.enabled,
        cfg.orchestration.default_escalation_policy,
        active_playbook.as_deref().unwrap_or("none")
    ));

    out.push_str("## 5-Step Protocol (Orient -> Claim & Reconsider -> Tiered Delegation -> Verify & Escalate -> Closeout)\n");
    out.push_str(&format!(
        "1. **Orient**: Run `pine_brief` (or `pine_catalog` / `pine_branch`) before opening raw files. Inspect `excluded_candidates` & `top_dirs` to avoid Silent Omission, heed `[STALE]` research warnings, and never copy `[DO NOT MIMIC — LEGACY]` patterns (consult `canonical_refs`).\n\
         2. **Claim & Reconsider**: Call `pine_claim` before editing shared or protected paths (`{}`). If diff exceeds `reconsider_max_diff_lines` ({} lines) or touches `frozen_paths`, stop and reconsider scope before expanding.\n\
         3. **Tiered Delegation**: Delegate sub-tasks to Standby Workers matching task complexity (`fast` -> `standard` -> `heavy`) or `{}` for context/docs/audits. Prefer `auto_worktree` isolation when multiple edits run concurrently.\n\
         4. **Verify & Escalate**: Run registered Verification Levers (`pine_run_lever`) and built-in checks (`lever:arch-guard`, `lever:doc-lint`, `lever:repo-audit`). On failure, follow escalation policy `{}`.\n\
         5. **Closeout**: Release resource leases (`pine_release`), persist non-trivial findings via `pine_research_save` (or clean up via `pine_audit` + 2-phase tidy), and post a verified summary to the Board (`pine_board_post`).\n\n",
        if cfg.gatekeeper.protected_paths.is_empty() {
            "none".to_string()
        } else {
            cfg.gatekeeper.protected_paths.join(", ")
        },
        cfg.architecture_guard.reconsider_max_diff_lines,
        cfg.librarian.worker_id,
        cfg.orchestration.default_escalation_policy,
    ));

    out.push_str(&format_workers_section(
        &pool.workers,
        pool.enabled,
        pool.default_verify_cmd.as_deref(),
    ));
    out.push('\n');
    out.push_str(&format_levers_section(&levers));
    out.push('\n');
    out.push_str(&format_policies_section(&cfg));
    out.push('\n');

    if let Some((ext_path, ext_content)) = external {
        out.push_str(&format!("## External Skill ({ext_path})\n"));
        out.push_str(ext_content.trim());
        out.push_str("\n\n");
    }

    if !cfg.orchestration.custom_rules.is_empty() {
        out.push_str("## Custom Rules\n");
        for rule in &cfg.orchestration.custom_rules {
            out.push_str(&format!("- {rule}\n"));
        }
        out.push('\n');
    }

    out.push_str(&render_playbooks(state));

    (out, source, active_playbook)
}

/// Render an orchestration prompt for MCP `pine_orchestrate`, updating `state.active_playbook`
/// when `task_type` is provided.
pub fn render_orchestrate_prompt(
    state: &HubState,
    task_type: Option<&str>,
    goal: Option<&str>,
) -> String {
    if let Some(tt) = task_type.map(str::trim).filter(|s| !s.is_empty()) {
        let canonical_name = {
            let cfg = state.config.read().expect("config lock poisoned");
            resolve_playbook(&cfg, Some(tt))
                .map(|(k, _)| k.clone())
                .unwrap_or_else(|| tt.to_string())
        };
        *state
            .active_playbook
            .write()
            .expect("active_playbook lock poisoned") = Some(canonical_name);
    }

    let (skill_content, source, active_playbook) = render_orchestration_skill(state);
    let cfg = state.config.read().expect("config lock poisoned").clone();

    let mut out = String::new();
    out.push_str("# Pineburst Orchestration Session\n");
    if let Some(g) = goal.map(str::trim).filter(|s| !s.is_empty()) {
        out.push_str(&format!("- **Goal**: {g}\n"));
    }
    if let Some(ref pb_name) = active_playbook {
        if let Some((_, pb_cfg)) = resolve_playbook(&cfg, Some(pb_name)) {
            out.push_str(&format!(
                "- **Active Playbook**: `{}` (impl_tier={}, review_worker={}, doc_sync={}, minimal_diff={})\n",
                pb_name,
                pb_cfg.preferred_impl_tier.map(tier_label).unwrap_or("any"),
                pb_cfg.preferred_review_worker.as_deref().unwrap_or("any"),
                pb_cfg
                    .require_doc_sync
                    .map(|v| v.to_string())
                    .unwrap_or_else(|| "default".to_string()),
                pb_cfg
                    .prefer_minimal_diff
                    .map(|v| v.to_string())
                    .unwrap_or_else(|| "default".to_string()),
            ));
        } else {
            out.push_str(&format!("- **Active Playbook**: `{pb_name}` (ad-hoc task type)\n"));
        }
    }
    out.push_str(&format!("- **Skill Source**: `{source}`\n\n"));
    if cfg.git.auto_branch {
        out.push_str(&format!(
            "- **Git Auto-Branch**: `enabled` (prefix=`{}`, base={}). Call `pine_ensure_branch` before editing if the workspace is on a base branch.\n\n",
            cfg.git.branch_prefix,
            cfg.git.base_branches.join("/")
        ));
    }
    out.push_str(&skill_content);
    out
}

/// Concise 5-line orchestration hint embedded in `BriefingPackage.orchestration_hint`
/// for non-prompt MCP clients.
pub fn render_hint(state: &HubState) -> String {
    let cfg = state.config.read().expect("config lock poisoned").clone();
    let pool = state.worker_pool_snapshot();
    let levers = collect_levers(state, &cfg);
    let active_playbook = state
        .active_playbook
        .read()
        .expect("active_playbook lock poisoned")
        .clone();

    let worker_summary = if pool.workers.is_empty() {
        format!("none (librarian={})", cfg.librarian.worker_id)
    } else {
        pool.workers
            .iter()
            .map(|w| format!("{}:{}:{}", w.id, tier_label(w.tier), worker_status_label(w.status)))
            .collect::<Vec<_>>()
            .join(", ")
    };

    let mut lever_ids: Vec<String> = vec![
        "lever:arch-guard".to_string(),
        "lever:doc-lint".to_string(),
        "lever:repo-audit".to_string(),
    ];
    for l in levers {
        if !lever_ids.contains(&l.widget_id) {
            lever_ids.push(l.widget_id);
        }
    }

    let line1 = format!(
        "1. Protocol: Orient(pine_brief) -> Claim(pine_claim) -> Delegate -> Verify -> Closeout [playbook={}]",
        active_playbook.as_deref().unwrap_or("none")
    );
    let line2 = format!("2. Workers (pool_enabled={}): {}", pool.enabled, worker_summary);
    let line3 = format!(
        "3. Levers: {} | default_verify_cmd={}",
        lever_ids.join(", "),
        pool.default_verify_cmd.as_deref().unwrap_or("none")
    );
    let line4 = format!(
        "4. Guard: reconsider_diff>{} lines, max_growth={} lines, protected={}, escalation={}",
        cfg.architecture_guard.reconsider_max_diff_lines,
        cfg.architecture_guard.max_file_lines_on_growth,
        cfg.gatekeeper.protected_paths.len(),
        cfg.orchestration.default_escalation_policy
    );
    let line5 = if cfg.git.auto_branch {
        format!(
            "5. Git & Closeout: call pine_ensure_branch before editing on {}; release leases (pine_release), save findings (pine_research_save), post summary (pine_board_post)",
            cfg.git.base_branches.join("/")
        )
    } else {
        "5. Closeout: release leases (pine_release), save findings (pine_research_save), post summary (pine_board_post)".to_string()
    };

    format!("{line1}\n{line2}\n{line3}\n{line4}\n{line5}")
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;
    use uuid::Uuid;

    use crate::models::{
        BurstScope, CanonicalRule, DoNotMimicRule, WorkerConfig, WorkerRunnerConfig,
    };

    fn make_test_state(root: PathBuf, mut cfg: PineburstConfig) -> HubState {
        cfg.worker_pool.default_verify_cmd = Some("cargo test --lib".to_string());
        cfg.worker_pool.workers.push(WorkerConfig {
            id: "coder-fast".to_string(),
            display_name: "Fast Coder".to_string(),
            role: "Implementation".to_string(),
            fruit_icon: None,
            enabled: true,
            auto_worktree: true,
            fallback_worker_id: None,
            tier: WorkerTier::Fast,
            verify_cmd: Some("cargo check".to_string()),
            max_verify_retries: 1,
            max_diff_lines: Some(120),
            runner: WorkerRunnerConfig::Cli {
                command: "echo".to_string(),
                args: vec!["ok".to_string()],
                cwd: None,
            },
        });
        cfg.architecture_guard.canonical.push(CanonicalRule {
            topic: "hub".to_string(),
            path: "src/hub.rs".to_string(),
            note: Some("Primary hub".to_string()),
        });
        cfg.architecture_guard.do_not_mimic.push(DoNotMimicRule {
            pattern: "src/legacy/*".to_string(),
            reason: "Deprecated".to_string(),
            prefer_instead: "src/hub.rs".to_string(),
        });
        cfg.orchestration
            .custom_rules
            .push("Always run arch-guard before merge".to_string());
        cfg.orchestration.playbooks.insert(
            "feature".to_string(),
            PlaybookConfig {
                preferred_impl_tier: Some(WorkerTier::Standard),
                preferred_review_worker: Some("reviewer".to_string()),
                require_doc_sync: Some(true),
                prefer_minimal_diff: Some(false),
            },
        );

        let state = HubState::new(root, 0, cfg);
        state.upsert_burst(BurstWidget {
            widget_id: "unit-tests".to_string(),
            scope: BurstScope::Global,
            agent_id: None,
            agent_name: None,
            title: "Unit Tests".to_string(),
            components: vec![BurstComponent::Button {
                id: "run".to_string(),
                label: "Run Tests".to_string(),
                command: "cargo test".to_string(),
                destructive: false,
                variant: None,
                cwd: None,
            }],
            ui_uri: None,
            ui_html: None,
            kind: BurstWidgetKind::Lever,
            updated_at: chrono::Utc::now(),
        });
        state
    }

    #[test]
    fn render_skill_includes_protocol_workers_levers_policies_and_custom_rules() {
        let tmp = std::env::temp_dir().join(format!("pineburst-orch-test-{}", Uuid::new_v4()));
        std::fs::create_dir_all(&tmp).unwrap();

        let state = make_test_state(tmp.clone(), PineburstConfig::default());
        let (content, source, active) = render_orchestration_skill(&state);

        assert_eq!(source, "generated+custom");
        assert!(active.is_none());
        assert!(content.contains("Orient -> Claim & Reconsider -> Tiered Delegation -> Verify & Escalate -> Closeout"));
        assert!(content.contains("coder-fast"));
        assert!(content.contains("tier=`fast`"));
        assert!(content.contains("unit-tests"));
        assert!(content.contains("lever:arch-guard"));
        assert!(content.contains("src/legacy/*"));
        assert!(content.contains("Always run arch-guard before merge"));
        assert!(content.contains("`feature`"));

        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn render_orchestrate_prompt_sets_active_playbook_and_loads_external_skill() {
        let tmp = std::env::temp_dir().join(format!("pineburst-orch-ext-{}", Uuid::new_v4()));
        std::fs::create_dir_all(&tmp).unwrap();
        std::fs::write(tmp.join("SKILL.md"), "# Custom Team Skill\nNever push to main directly.\n")
            .unwrap();

        let mut cfg = PineburstConfig::default();
        cfg.orchestration.external_skill_path = Some("SKILL.md".to_string());
        let state = make_test_state(tmp.clone(), cfg);

        let prompt = render_orchestrate_prompt(&state, Some("feature"), Some("Add librarian"));
        assert_eq!(
            state.active_playbook.read().unwrap().as_deref(),
            Some("feature")
        );
        assert!(prompt.contains("Add librarian"));
        assert!(prompt.contains("Active Playbook**: `feature`"));
        assert!(prompt.contains("Skill Source**: `external`"));
        assert!(prompt.contains("Never push to main directly."));

        let playbooks_md = render_playbooks(&state);
        assert!(playbooks_md.contains("`feature` [ACTIVE]"));

        let hint = render_hint(&state);
        assert_eq!(hint.lines().count(), 5);
        assert!(hint.contains("playbook=feature"));
        assert!(hint.contains("coder-fast:fast:standby"));

        let _ = std::fs::remove_dir_all(&tmp);
    }
}
