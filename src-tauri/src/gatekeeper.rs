use chrono::{DateTime, Duration as ChronoDuration, Utc};
use serde_json::json;
use uuid::Uuid;

use crate::models::{
    ApprovalDecision, ClaimRequest, ClaimResponse, ClaimStatus, HubEvent, LeaseMode,
    PendingApproval, PulseAction, ResourceLease,
};
use crate::state::HubState;

const KNOWN_RESOURCE_PREFIXES: &[&str] = &[
    "file:",
    "dir:",
    "port:",
    "build:",
    "gpu:",
    "budget:",
    "action:",
];

fn clean_rel_path(raw: &str) -> String {
    let replaced = raw.trim().replace('\\', "/");
    let stripped = replaced.strip_prefix("./").unwrap_or(&replaced);
    let mut out = String::with_capacity(stripped.len());
    let mut prev_slash = false;
    for ch in stripped.chars() {
        if ch == '/' {
            if !prev_slash {
                out.push(ch);
            }
            prev_slash = true;
        } else {
            prev_slash = false;
            out.push(ch);
        }
    }
    out.trim_end_matches('/').to_string()
}

pub fn normalize_resource(state: &HubState, raw: &str) -> String {
    let trimmed = raw.trim();
    if let Some(rest) = trimmed.strip_prefix("file:") {
        let norm = clean_rel_path(&state.normalize_path(rest.trim()));
        return format!("file:{norm}");
    }
    if let Some(rest) = trimmed.strip_prefix("dir:") {
        let norm = clean_rel_path(&state.normalize_path(rest.trim()));
        return format!("dir:{norm}");
    }
    if KNOWN_RESOURCE_PREFIXES.iter().any(|p| trimmed.starts_with(p)) {
        return trimmed.to_string();
    }
    trimmed.to_string()
}

pub fn extract_resource_path(norm_resource: &str) -> Option<&str> {
    norm_resource
        .strip_prefix("file:")
        .or_else(|| norm_resource.strip_prefix("dir:"))
        .filter(|s| !s.is_empty())
}

fn glob_match(pattern: &str, text: &str) -> bool {
    let p: Vec<char> = pattern.chars().collect();
    let t: Vec<char> = text.chars().collect();
    let mut dp = vec![vec![false; t.len() + 1]; p.len() + 1];
    dp[0][0] = true;
    for i in 1..=p.len() {
        if p[i - 1] == '*' {
            dp[i][0] = dp[i - 1][0];
        }
    }
    for i in 1..=p.len() {
        for j in 1..=t.len() {
            if p[i - 1] == '*' {
                dp[i][j] = dp[i - 1][j] || dp[i][j - 1];
            } else if p[i - 1] == '?' || p[i - 1] == t[j - 1] {
                dp[i][j] = dp[i - 1][j - 1];
            }
        }
    }
    dp[p.len()][t.len()]
}

pub fn path_matches_pattern(path: &str, pattern: &str) -> bool {
    let clean_path = clean_rel_path(path);
    let clean_pat = clean_rel_path(pattern);
    if clean_pat.is_empty() || clean_path.is_empty() {
        return false;
    }
    if clean_pat.contains('*') || clean_pat.contains('?') {
        return glob_match(&clean_pat, &clean_path);
    }
    if clean_path == clean_pat {
        return true;
    }
    if pattern.trim().ends_with('/') {
        return clean_path.starts_with(&format!("{clean_pat}/"));
    }
    if !clean_pat.contains('/') {
        return clean_path.ends_with(&format!("/{clean_pat}"));
    }
    clean_path.starts_with(&format!("{clean_pat}/"))
}

fn resolve_agent_identity(state: &HubState, raw_agent_id: Option<&str>) -> (String, String, String, String) {
    let agent_id = raw_agent_id
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("mcp-agent")
        .to_string();
    if let Some(session) = state.agents.get(&agent_id) {
        (
            agent_id,
            session.name.clone(),
            session.avatar.clone(),
            session.color.clone(),
        )
    } else {
        (
            agent_id.clone(),
            agent_id.clone(),
            HubState::avatar_for_agent(&agent_id),
            HubState::color_for_agent(&agent_id),
        )
    }
}

fn active_leases_sorted(state: &HubState, now: DateTime<Utc>) -> Vec<ResourceLease> {
    let mut leases: Vec<ResourceLease> = state
        .leases
        .iter()
        .map(|e| e.value().clone())
        .filter(|l| l.expires_at > now)
        .collect();
    leases.sort_by(|a, b| b.acquired_at.cmp(&a.acquired_at));
    leases
}

pub fn list_pending_approvals(state: &HubState) -> Vec<PendingApproval> {
    let mut approvals: Vec<PendingApproval> = state
        .pending_approvals
        .iter()
        .map(|e| e.value().clone())
        .collect();
    approvals.sort_by(|a, b| b.created_at.cmp(&a.created_at));
    approvals
}

pub fn list_resources(state: &HubState) -> Vec<ResourceLease> {
    reap_expired_leases(state);
    active_leases_sorted(state, Utc::now())
}

pub fn reap_expired_leases(state: &HubState) -> usize {
    let now = Utc::now();
    let expired_ids: Vec<String> = state
        .leases
        .iter()
        .filter(|e| e.value().expires_at <= now)
        .map(|e| e.key().clone())
        .collect();
    let mut removed = 0;
    for id in expired_ids {
        if state.leases.remove(&id).is_some() {
            removed += 1;
        }
    }
    if removed > 0 {
        state.emit(HubEvent::LeasesUpdated(active_leases_sorted(state, now)));
    }
    removed
}

pub fn extend_agent_leases(
    state: &HubState,
    agent_id: &str,
    extra_ttl_sec: Option<u64>,
) -> usize {
    let trimmed = agent_id.trim();
    if trimmed.is_empty() {
        return 0;
    }
    reap_expired_leases(state);
    let default_ttl = state
        .config
        .read()
        .expect("config lock poisoned")
        .gatekeeper
        .default_lease_ttl_sec;
    let ttl = extra_ttl_sec.unwrap_or(default_ttl).max(1);
    let now = Utc::now();
    let new_expires = now + ChronoDuration::seconds(ttl as i64);

    let mut extended = 0;
    for mut entry in state.leases.iter_mut() {
        if entry.agent_id == trimmed && entry.expires_at > now && entry.expires_at < new_expires {
            entry.expires_at = new_expires;
            extended += 1;
        }
    }
    if extended > 0 {
        state.emit(HubEvent::LeasesUpdated(active_leases_sorted(state, now)));
    }
    extended
}

fn approval_key_once(agent_id: &str, norm_resource: &str) -> String {
    format!("once:{agent_id}::{norm_resource}")
}

fn approval_key_agent(agent_id: &str, norm_resource: &str) -> String {
    format!("{agent_id}::{norm_resource}")
}

fn is_resource_approved(state: &HubState, agent_id: &str, norm_resource: &str) -> bool {
    if state.approved_once.contains_key(norm_resource)
        || state
            .approved_once
            .contains_key(&approval_key_agent(agent_id, norm_resource))
    {
        return true;
    }
    let once_agent_key = approval_key_once(agent_id, norm_resource);
    if state.approved_once.remove(&once_agent_key).is_some() {
        return true;
    }
    let once_global_key = format!("once:{norm_resource}");
    state.approved_once.remove(&once_global_key).is_some()
}

fn detect_approval_action_kind(
    state: &HubState,
    norm_resource: &str,
    mode: LeaseMode,
) -> Option<String> {
    let gk = &state
        .config
        .read()
        .expect("config lock poisoned")
        .gatekeeper
        .clone();

    if let Some(action_name) = norm_resource.strip_prefix("action:") {
        let action_name = action_name.trim();
        if action_name == "git_push" || action_name == "folder_tidy" {
            if gk.require_approval_for.is_empty()
                || gk.require_approval_for.iter().any(|r| r == action_name)
            {
                return Some(action_name.to_string());
            }
        }
        if gk.require_approval_for.iter().any(|r| r == action_name) {
            return Some(action_name.to_string());
        }
        return None;
    }

    if mode == LeaseMode::Read {
        return None;
    }

    let protected_enabled = gk
        .require_approval_for
        .iter()
        .any(|r| r == "protected_paths" || r == "protected_path");
    if protected_enabled {
        if let Some(path) = extract_resource_path(norm_resource) {
            if gk
                .protected_paths
                .iter()
                .any(|pat| path_matches_pattern(path, pat))
            {
                return Some("protected_path".to_string());
            }
        }
    }
    None
}

struct ReconsiderMatch {
    reason: String,
    prefer_instead: Option<String>,
    reconsider_prompts: Vec<String>,
}

fn detect_reconsider_match(
    state: &HubState,
    norm_resource: &str,
    mode: LeaseMode,
) -> Option<ReconsiderMatch> {
    if mode == LeaseMode::Read {
        return None;
    }
    let path = extract_resource_path(norm_resource)?;
    let arch = state
        .config
        .read()
        .expect("config lock poisoned")
        .architecture_guard
        .clone();
    if !arch.enabled {
        return None;
    }

    if let Some(rule) = arch
        .do_not_mimic
        .iter()
        .find(|r| path_matches_pattern(path, &r.pattern))
    {
        let prefer = if rule.prefer_instead.trim().is_empty() {
            arch.canonical.first().map(|c| c.path.clone())
        } else {
            Some(rule.prefer_instead.clone())
        };
        let mut prompts = vec![
            "Can the new logic live in the canonical module with only a thin adapter here?"
                .to_string(),
        ];
        if let Some(ref pref) = prefer {
            prompts.push(format!(
                "Prefer `{pref}` instead of duplicating patterns from `{path}`."
            ));
        }
        prompts.push(format!(
            "If an edit here is strictly required, re-claim with a non-empty `justification` (capped at {} diff lines).",
            arch.reconsider_max_diff_lines
        ));
        return Some(ReconsiderMatch {
            reason: rule.reason.clone(),
            prefer_instead: prefer,
            reconsider_prompts: prompts,
        });
    }

    if arch
        .frozen_paths
        .iter()
        .any(|pat| path_matches_pattern(path, pat))
    {
        let prefer = arch.canonical.first().map(|c| c.path.clone());
        let mut prompts = vec![
            "Can the new logic live in the canonical module with only a thin adapter here?"
                .to_string(),
        ];
        if let Some(ref pref) = prefer {
            prompts.push(format!(
                "Consider placing new logic in `{pref}` instead of frozen path `{path}`."
            ));
        }
        prompts.push(format!(
            "If this frozen file must change, re-claim with a non-empty `justification` (capped at {} diff lines).",
            arch.reconsider_max_diff_lines
        ));
        return Some(ReconsiderMatch {
            reason: format!("Path `{path}` is frozen by architecture_guard.frozen_paths"),
            prefer_instead: prefer,
            reconsider_prompts: prompts,
        });
    }

    None
}

fn resource_matches_limit_key(norm_resource: &str, limit_key: &str) -> bool {
    let key = limit_key.trim();
    if key.is_empty() {
        return false;
    }
    if norm_resource == key {
        return true;
    }
    if let Some(prefix) = key.strip_suffix('*') {
        return norm_resource.starts_with(prefix);
    }
    if !key.contains(':') {
        return norm_resource.starts_with(&format!("{key}:"));
    }
    norm_resource.starts_with(&format!("{key}:"))
}

pub fn try_acquire_semaphore(
    state: &HubState,
    norm_resource: &str,
    agent_id: &str,
    now: DateTime<Utc>,
) -> Result<(), (String, Option<String>, Option<i64>)> {
    let limits = state
        .config
        .read()
        .expect("config lock poisoned")
        .gatekeeper
        .resource_limits
        .clone();

    for (key, limit) in limits {
        if !resource_matches_limit_key(norm_resource, &key) {
            continue;
        }
        let matching_others: Vec<ResourceLease> = state
            .leases
            .iter()
            .map(|e| e.value().clone())
            .filter(|l| {
                l.expires_at > now
                    && resource_matches_limit_key(&l.resource, &key)
                    && !(l.agent_id == agent_id && l.resource == norm_resource)
            })
            .collect();

        if matching_others.len() >= limit.max_concurrency as usize {
            let holder = matching_others.first();
            let held_by = holder.map(|h| h.agent_id.clone());
            let expires_in_sec = holder.map(|h| (h.expires_at - now).num_seconds().max(0));
            return Err((
                format!(
                    "Resource concurrency limit reached for `{key}` ({}/{})",
                    matching_others.len(),
                    limit.max_concurrency
                ),
                held_by,
                expires_in_sec,
            ));
        }
    }
    Ok(())
}

fn leases_conflict(existing: LeaseMode, requested: LeaseMode) -> bool {
    !(existing == LeaseMode::Read && requested == LeaseMode::Read)
}

pub fn claim_resource(state: &HubState, req: ClaimRequest) -> ClaimResponse {
    let _claims = state.lease_claims.lock().unwrap();
    let now = Utc::now();
    reap_expired_leases(state);

    let (agent_id, agent_name, agent_avatar, agent_color) =
        resolve_agent_identity(state, req.agent_id.as_deref());
    let norm_resource = normalize_resource(state, &req.resource);

    let (gk_enabled, default_ttl) = {
        let cfg = state.config.read().expect("config lock poisoned");
        (cfg.gatekeeper.enabled, cfg.gatekeeper.default_lease_ttl_sec)
    };

    if !gk_enabled {
        let ttl = req.ttl_sec.unwrap_or(default_ttl).max(1);
        let lease = ResourceLease {
            lease_id: Uuid::new_v4().to_string(),
            resource: norm_resource.clone(),
            agent_id,
            agent_name,
            agent_avatar,
            agent_color,
            mode: req.mode,
            acquired_at: now,
            expires_at: now + ChronoDuration::seconds(ttl as i64),
            reason: req.reason.clone(),
            constrained: false,
            max_diff_lines: None,
        };
        state.leases.insert(lease.lease_id.clone(), lease.clone());
        state.emit(HubEvent::LeasesUpdated(active_leases_sorted(state, now)));
        return ClaimResponse {
            status: ClaimStatus::Granted,
            lease: Some(lease),
            held_by: None,
            expires_in_sec: None,
            reason: None,
            prefer_instead: None,
            reconsider_prompts: Vec::new(),
            approval_id: None,
        };
    }

    // 1. Approval Gate for protected_paths and sensitive actions (git_push, folder_tidy)
    if let Some(action_kind) = detect_approval_action_kind(state, &norm_resource, req.mode) {
        if !is_resource_approved(state, &agent_id, &norm_resource) {
            let existing_pending = state
                .pending_approvals
                .iter()
                .find(|e| {
                    e.value().status == "pending"
                        && e.value().agent_id == agent_id
                        && e.value().resource == norm_resource
                })
                .map(|e| e.value().clone());

            let approval = if let Some(existing) = existing_pending {
                existing
            } else {
                let created = PendingApproval {
                    approval_id: Uuid::new_v4().to_string(),
                    agent_id: agent_id.clone(),
                    action_kind: action_kind.clone(),
                    resource: norm_resource.clone(),
                    reason: req.reason.clone(),
                    created_at: now,
                    status: "pending".to_string(),
                };
                state
                    .pending_approvals
                    .insert(created.approval_id.clone(), created.clone());
                state.emit(HubEvent::ApprovalsUpdated(list_pending_approvals(state)));
                state.post_board_message_with_meta(
                    "system",
                    None,
                    format!(
                        "Approval required for `{agent_id}` to access `{norm_resource}` ({action_kind})"
                    ),
                    extract_resource_path(&norm_resource).map(str::to_string),
                    Some(json!({
                        "kind": "approval_request",
                        "approval_id": created.approval_id,
                        "agent_id": created.agent_id,
                        "action_kind": created.action_kind,
                        "resource": created.resource,
                        "reason": created.reason,
                        "status": created.status,
                    })),
                );
                created
            };

            return ClaimResponse {
                status: ClaimStatus::PendingApproval,
                lease: None,
                held_by: None,
                expires_in_sec: None,
                reason: Some(format!(
                    "Approval required ({action_kind}) for `{norm_resource}`"
                )),
                prefer_instead: None,
                reconsider_prompts: Vec::new(),
                approval_id: Some(approval.approval_id),
            };
        }
    }

    // 2. Two-step reconsider self-check protocol for frozen_paths / do_not_mimic
    let reconsider_match = detect_reconsider_match(state, &norm_resource, req.mode);
    let justification = req
        .justification
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string);

    if let Some(ref rm) = reconsider_match {
        if justification.is_none() {
            state
                .reconsider_history
                .insert((agent_id, norm_resource), now);
            return ClaimResponse {
                status: ClaimStatus::Reconsider,
                lease: None,
                held_by: None,
                expires_in_sec: None,
                reason: Some(rm.reason.clone()),
                prefer_instead: rm.prefer_instead.clone(),
                reconsider_prompts: rm.reconsider_prompts.clone(),
                approval_id: None,
            };
        }
    }

    // 3. Conflict check against other agents' active leases on the same resource
    let conflict = state
        .leases
        .iter()
        .map(|e| e.value().clone())
        .find(|l| {
            l.expires_at > now
                && l.resource == norm_resource
                && l.agent_id != agent_id
                && leases_conflict(l.mode, req.mode)
        });
    if let Some(other) = conflict {
        let expires_in = (other.expires_at - now).num_seconds().max(0);
        return ClaimResponse {
            status: ClaimStatus::Denied,
            lease: None,
            held_by: Some(other.agent_id.clone()),
            expires_in_sec: Some(expires_in),
            reason: Some(format!(
                "Resource `{norm_resource}` is currently held ({:?}) by `{}`",
                other.mode, other.agent_id
            )),
            prefer_instead: None,
            reconsider_prompts: Vec::new(),
            approval_id: None,
        };
    }

    // 4. Concurrency semaphore check (`resource_limits`)
    if let Err((reason, held_by, expires_in_sec)) =
        try_acquire_semaphore(state, &norm_resource, &agent_id, now)
    {
        return ClaimResponse {
            status: ClaimStatus::Denied,
            lease: None,
            held_by,
            expires_in_sec,
            reason: Some(reason),
            prefer_instead: None,
            reconsider_prompts: Vec::new(),
            approval_id: None,
        };
    }

    // Replace same agent's prior lease on the same resource (idempotent renewal / upgrade)
    let prior_ids: Vec<String> = state
        .leases
        .iter()
        .filter(|e| e.value().agent_id == agent_id && e.value().resource == norm_resource)
        .map(|e| e.key().clone())
        .collect();
    for id in prior_ids {
        state.leases.remove(&id);
    }

    let ttl = req.ttl_sec.unwrap_or(default_ttl).max(1);
    let expires_at = now + ChronoDuration::seconds(ttl as i64);

    if let (Some(rm), Some(just_text)) = (reconsider_match, justification) {
        let max_diff = state
            .config
            .read()
            .expect("config lock poisoned")
            .architecture_guard
            .reconsider_max_diff_lines;
        let lease = ResourceLease {
            lease_id: Uuid::new_v4().to_string(),
            resource: norm_resource.clone(),
            agent_id: agent_id.clone(),
            agent_name,
            agent_avatar,
            agent_color,
            mode: req.mode,
            acquired_at: now,
            expires_at,
            reason: req.reason.clone().or_else(|| Some(just_text.clone())),
            constrained: true,
            max_diff_lines: Some(max_diff),
        };
        state.leases.insert(lease.lease_id.clone(), lease.clone());
        state.emit(HubEvent::LeasesUpdated(active_leases_sorted(state, now)));

        state.post_board_message_with_meta(
            "system",
            None,
            format!(
                "Reconsider audit: `{agent_id}` claimed `{norm_resource}` (max_diff_lines={max_diff}) — justification: {just_text}"
            ),
            extract_resource_path(&norm_resource).map(str::to_string),
            Some(json!({
                "kind": "reconsider_audit",
                "agent_id": agent_id,
                "resource": norm_resource,
                "reason": rm.reason,
                "prefer_instead": rm.prefer_instead,
                "justification": just_text,
                "max_diff_lines": max_diff,
                "lease_id": lease.lease_id,
            })),
        );

        return ClaimResponse {
            status: ClaimStatus::GrantedWithConstraints,
            lease: Some(lease),
            held_by: None,
            expires_in_sec: None,
            reason: Some(rm.reason),
            prefer_instead: rm.prefer_instead,
            reconsider_prompts: Vec::new(),
            approval_id: None,
        };
    }

    let lease = ResourceLease {
        lease_id: Uuid::new_v4().to_string(),
        resource: norm_resource,
        agent_id,
        agent_name,
        agent_avatar,
        agent_color,
        mode: req.mode,
        acquired_at: now,
        expires_at,
        reason: req.reason,
        constrained: false,
        max_diff_lines: None,
    };
    state.leases.insert(lease.lease_id.clone(), lease.clone());
    state.emit(HubEvent::LeasesUpdated(active_leases_sorted(state, now)));

    ClaimResponse {
        status: ClaimStatus::Granted,
        lease: Some(lease),
        held_by: None,
        expires_in_sec: None,
        reason: None,
        prefer_instead: None,
        reconsider_prompts: Vec::new(),
        approval_id: None,
    }
}

pub fn release_resource(
    state: &HubState,
    lease_id: Option<&str>,
    agent_id: Option<&str>,
    resource: Option<&str>,
) -> usize {
    let now = Utc::now();
    let clean_lease_id = lease_id.map(str::trim).filter(|s| !s.is_empty());
    let clean_agent_id = agent_id.map(str::trim).filter(|s| !s.is_empty());
    let clean_resource = resource
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|r| normalize_resource(state, r));

    let mut removed = 0;
    if let Some(lid) = clean_lease_id {
        if let Some(existing) = state.leases.get(lid) {
            let agent_ok = clean_agent_id.is_none_or(|a| existing.agent_id == a);
            if agent_ok {
                drop(existing);
                if state.leases.remove(lid).is_some() {
                    removed += 1;
                }
            }
        }
    } else if clean_resource.is_some() || clean_agent_id.is_some() {
        let targets: Vec<String> = state
            .leases
            .iter()
            .filter(|e| {
                let l = e.value();
                let res_ok = clean_resource.as_deref().is_none_or(|r| l.resource == r);
                let agent_ok = clean_agent_id.is_none_or(|a| l.agent_id == a);
                res_ok && agent_ok
            })
            .map(|e| e.key().clone())
            .collect();
        for id in targets {
            if state.leases.remove(&id).is_some() {
                removed += 1;
            }
        }
    }

    if removed > 0 {
        state.emit(HubEvent::LeasesUpdated(active_leases_sorted(state, now)));
    }
    removed
}

pub fn resolve_approval(
    state: &HubState,
    approval_id: &str,
    decision: ApprovalDecision,
) -> Result<PendingApproval, String> {
    let mut entry = state
        .pending_approvals
        .get_mut(approval_id)
        .ok_or_else(|| format!("approval not found: {approval_id}"))?;

    let status_str = match decision {
        ApprovalDecision::Approve => {
            state
                .approved_once
                .insert(entry.resource.clone(), ());
            state.approved_once.insert(
                approval_key_agent(&entry.agent_id, &entry.resource),
                (),
            );
            "approved"
        }
        ApprovalDecision::ApproveOnce => {
            state.approved_once.insert(
                approval_key_once(&entry.agent_id, &entry.resource),
                (),
            );
            "approved_once"
        }
        ApprovalDecision::Deny => "denied",
    };

    entry.status = status_str.to_string();
    let updated = entry.clone();
    drop(entry);

    state.emit(HubEvent::ApprovalsUpdated(list_pending_approvals(state)));
    state.post_board_message_with_meta(
        "system",
        Some(updated.agent_id.clone()),
        format!(
            "Approval `{}` for `{}` ({}) -> {}",
            updated.approval_id, updated.resource, updated.action_kind, updated.status
        ),
        extract_resource_path(&updated.resource).map(str::to_string),
        Some(json!({
            "kind": "approval_resolution",
            "approval_id": updated.approval_id,
            "agent_id": updated.agent_id,
            "action_kind": updated.action_kind,
            "resource": updated.resource,
            "decision": decision,
            "status": updated.status,
        })),
    );
    Ok(updated)
}

pub fn check_soft_lock_on_pulse(
    state: &HubState,
    agent_id: &str,
    path: &str,
    action: PulseAction,
) -> Option<ResourceLease> {
    extend_agent_leases(state, agent_id, None);

    if action != PulseAction::Edit {
        return None;
    }

    let (enabled, soft_lock_warning) = {
        let cfg = state.config.read().expect("config lock poisoned");
        (cfg.gatekeeper.enabled, cfg.gatekeeper.soft_lock_warning)
    };
    if !enabled || !soft_lock_warning {
        return None;
    }

    let norm_path = clean_rel_path(&state.normalize_path(path));
    if norm_path.is_empty() {
        return None;
    }
    let resource = format!("file:{norm_path}");
    let now = Utc::now();

    let holder = state
        .leases
        .iter()
        .map(|e| e.value().clone())
        .find(|l| {
            l.expires_at > now
                && l.resource == resource
                && l.agent_id != agent_id
                && matches!(l.mode, LeaseMode::Write | LeaseMode::Exclusive)
        })?;

    state.post_board_message_with_meta(
        "system",
        Some(agent_id.to_string()),
        format!(
            "Soft lock warning: `{agent_id}` edited `{norm_path}` while `{}` holds {:?} lease `{}`",
            holder.agent_id, holder.mode, holder.lease_id
        ),
        Some(norm_path.clone()),
        Some(json!({
            "kind": "lease_conflict",
            "path": norm_path,
            "resource": resource,
            "pulsing_agent_id": agent_id,
            "held_by": holder.agent_id,
            "held_by_name": holder.agent_name,
            "lease_id": holder.lease_id,
            "mode": holder.mode,
            "expires_at": holder.expires_at,
        })),
    );

    Some(holder)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::{CanonicalRule, DoNotMimicRule, PineburstConfig, ResourceLimitConfig};
    use std::path::PathBuf;

    fn test_state(cfg: PineburstConfig) -> HubState {
        HubState::new(PathBuf::from("/tmp"), 0, cfg)
    }

    #[test]
    fn conflict_denied_and_read_sharing() {
        let state = test_state(PineburstConfig::default());

        // Read + Read shares cleanly
        let r1 = claim_resource(
            &state,
            ClaimRequest {
                agent_id: Some("claude".to_string()),
                resource: "file:src/main.rs".to_string(),
                mode: LeaseMode::Read,
                ttl_sec: Some(60),
                reason: None,
                justification: None,
            },
        );
        assert_eq!(r1.status, ClaimStatus::Granted);

        let r2 = claim_resource(
            &state,
            ClaimRequest {
                agent_id: Some("codex".to_string()),
                resource: "file:./src/main.rs".to_string(),
                mode: LeaseMode::Read,
                ttl_sec: Some(60),
                reason: None,
                justification: None,
            },
        );
        assert_eq!(r2.status, ClaimStatus::Granted);

        // Write conflicts with existing Read by another agent
        let w_conflict = claim_resource(
            &state,
            ClaimRequest {
                agent_id: Some("gemini".to_string()),
                resource: "file:src/main.rs".to_string(),
                mode: LeaseMode::Write,
                ttl_sec: Some(60),
                reason: None,
                justification: None,
            },
        );
        assert_eq!(w_conflict.status, ClaimStatus::Denied);
        assert!(w_conflict.held_by.is_some());
        assert!(w_conflict.expires_in_sec.is_some());

        // Release claude and codex, then gemini gets Write; claude is denied Write
        release_resource(&state, None, Some("claude"), Some("file:src/main.rs"));
        release_resource(&state, None, Some("codex"), Some("file:src/main.rs"));

        let w_ok = claim_resource(
            &state,
            ClaimRequest {
                agent_id: Some("gemini".to_string()),
                resource: "file:src/main.rs".to_string(),
                mode: LeaseMode::Write,
                ttl_sec: Some(120),
                reason: Some("refactor".to_string()),
                justification: None,
            },
        );
        assert_eq!(w_ok.status, ClaimStatus::Granted);

        let w_denied = claim_resource(
            &state,
            ClaimRequest {
                agent_id: Some("claude".to_string()),
                resource: "file:src/main.rs".to_string(),
                mode: LeaseMode::Exclusive,
                ttl_sec: Some(60),
                reason: None,
                justification: None,
            },
        );
        assert_eq!(w_denied.status, ClaimStatus::Denied);
        assert_eq!(w_denied.held_by.as_deref(), Some("gemini"));
        assert!(w_denied.expires_in_sec.unwrap() > 0);
    }

    #[test]
    fn reconsider_two_step_protocol_and_audit_card() {
        let mut cfg = PineburstConfig::default();
        cfg.architecture_guard.reconsider_max_diff_lines = 25;
        cfg.architecture_guard.canonical.push(CanonicalRule {
            topic: "hub".to_string(),
            path: "src-tauri/src/core/hub.rs".to_string(),
            note: Some("Use core hub".to_string()),
        });
        cfg.architecture_guard.do_not_mimic.push(DoNotMimicRule {
            pattern: "src-tauri/src/legacy/*".to_string(),
            reason: "Legacy shim is frozen for new features".to_string(),
            prefer_instead: "src-tauri/src/core/hub.rs".to_string(),
        });
        let state = test_state(cfg);

        // Read mode bypasses reconsider
        let read_res = claim_resource(
            &state,
            ClaimRequest {
                agent_id: Some("claude".to_string()),
                resource: "file:src-tauri/src/legacy/old.rs".to_string(),
                mode: LeaseMode::Read,
                ttl_sec: None,
                reason: None,
                justification: None,
            },
        );
        assert_eq!(read_res.status, ClaimStatus::Granted);
        release_resource(&state, None, Some("claude"), None);

        // Step 1: Write without justification -> Reconsider (NOT PendingApproval)
        let step1 = claim_resource(
            &state,
            ClaimRequest {
                agent_id: Some("claude".to_string()),
                resource: "file:src-tauri/src/legacy/old.rs".to_string(),
                mode: LeaseMode::Write,
                ttl_sec: None,
                reason: None,
                justification: Some("   ".to_string()),
            },
        );
        assert_eq!(step1.status, ClaimStatus::Reconsider);
        assert!(step1.lease.is_none());
        assert_eq!(
            step1.prefer_instead.as_deref(),
            Some("src-tauri/src/core/hub.rs")
        );
        assert!(!step1.reconsider_prompts.is_empty());
        assert!(state.pending_approvals.is_empty());

        // Step 2: Write WITH justification -> GrantedWithConstraints + reconsider_audit board card
        let step2 = claim_resource(
            &state,
            ClaimRequest {
                agent_id: Some("claude".to_string()),
                resource: "file:src-tauri/src/legacy/old.rs".to_string(),
                mode: LeaseMode::Write,
                ttl_sec: None,
                reason: None,
                justification: Some("Thin 5-line adapter forwarding to core/hub.rs".to_string()),
            },
        );
        assert_eq!(step2.status, ClaimStatus::GrantedWithConstraints);
        let lease = step2.lease.expect("constrained lease must be granted");
        assert!(lease.constrained);
        assert_eq!(lease.max_diff_lines, Some(25));

        let board = state.board.read().unwrap();
        let audit_msg = board
            .iter()
            .find(|m| {
                m.metadata
                    .as_ref()
                    .and_then(|v| v.get("kind"))
                    .and_then(|k| k.as_str())
                    == Some("reconsider_audit")
            })
            .expect("reconsider_audit board card must be posted");
        assert_eq!(
            audit_msg.metadata.as_ref().unwrap()["max_diff_lines"],
            json!(25)
        );
    }

    #[test]
    fn pending_approval_and_approve_once_flow() {
        let state = test_state(PineburstConfig::default());

        // Protected path requires approval
        let req1 = claim_resource(
            &state,
            ClaimRequest {
                agent_id: Some("codex".to_string()),
                resource: "file:src-tauri/Cargo.toml".to_string(),
                mode: LeaseMode::Write,
                ttl_sec: None,
                reason: Some("add dep".to_string()),
                justification: None,
            },
        );
        assert_eq!(req1.status, ClaimStatus::PendingApproval);
        let approval_id = req1.approval_id.expect("approval_id expected");
        assert!(state.pending_approvals.contains_key(&approval_id));

        // Board card exists for approval_request
        {
            let board = state.board.read().unwrap();
            assert!(board.iter().any(|m| {
                m.metadata
                    .as_ref()
                    .and_then(|v| v.get("kind"))
                    .and_then(|k| k.as_str())
                    == Some("approval_request")
            }));
        }

        // ApproveOnce lets codex claim once, then subsequent claim requires approval again
        let resolved = resolve_approval(&state, &approval_id, ApprovalDecision::ApproveOnce).unwrap();
        assert_eq!(resolved.status, "approved_once");

        let req2 = claim_resource(
            &state,
            ClaimRequest {
                agent_id: Some("codex".to_string()),
                resource: "file:src-tauri/Cargo.toml".to_string(),
                mode: LeaseMode::Write,
                ttl_sec: None,
                reason: Some("add dep".to_string()),
                justification: None,
            },
        );
        assert_eq!(req2.status, ClaimStatus::Granted);
        release_resource(&state, None, Some("codex"), Some("file:src-tauri/Cargo.toml"));

        let req3 = claim_resource(
            &state,
            ClaimRequest {
                agent_id: Some("codex".to_string()),
                resource: "file:src-tauri/Cargo.toml".to_string(),
                mode: LeaseMode::Write,
                ttl_sec: None,
                reason: None,
                justification: None,
            },
        );
        assert_eq!(req3.status, ClaimStatus::PendingApproval);

        // Action git_push + persistent Approve
        let push_req = claim_resource(
            &state,
            ClaimRequest {
                agent_id: Some("codex".to_string()),
                resource: "action:git_push".to_string(),
                mode: LeaseMode::Exclusive,
                ttl_sec: None,
                reason: Some("push feature".to_string()),
                justification: None,
            },
        );
        assert_eq!(push_req.status, ClaimStatus::PendingApproval);
        let push_id = push_req.approval_id.unwrap();
        resolve_approval(&state, &push_id, ApprovalDecision::Approve).unwrap();

        let push_ok = claim_resource(
            &state,
            ClaimRequest {
                agent_id: Some("codex".to_string()),
                resource: "action:git_push".to_string(),
                mode: LeaseMode::Exclusive,
                ttl_sec: None,
                reason: None,
                justification: None,
            },
        );
        assert_eq!(push_ok.status, ClaimStatus::Granted);
    }

    #[test]
    fn soft_lock_warning_emits_board_card_and_extends_leases() {
        let state = test_state(PineburstConfig::default());

        let holder_res = claim_resource(
            &state,
            ClaimRequest {
                agent_id: Some("claude".to_string()),
                resource: "file:src/app.rs".to_string(),
                mode: LeaseMode::Exclusive,
                ttl_sec: Some(60),
                reason: None,
                justification: None,
            },
        );
        assert_eq!(holder_res.status, ClaimStatus::Granted);

        // Reading does NOT trigger soft lock warning
        assert!(check_soft_lock_on_pulse(&state, "codex", "src/app.rs", PulseAction::Read).is_none());

        // Editing by another agent emits lease_conflict without blocking
        let conflict = check_soft_lock_on_pulse(&state, "codex", "src/app.rs", PulseAction::Edit);
        assert!(conflict.is_some());
        assert_eq!(conflict.unwrap().agent_id, "claude");

        let board = state.board.read().unwrap();
        assert!(board.iter().any(|m| {
            m.metadata
                .as_ref()
                .and_then(|v| v.get("kind"))
                .and_then(|k| k.as_str())
                == Some("lease_conflict")
        }));
    }

    #[test]
    fn semaphore_limit_and_ttl_expiry_reaper() {
        let mut cfg = PineburstConfig::default();
        cfg.gatekeeper.resource_limits.insert(
            "build:cargo".to_string(),
            ResourceLimitConfig { max_concurrency: 1 },
        );
        let state = test_state(cfg);

        let b1 = claim_resource(
            &state,
            ClaimRequest {
                agent_id: Some("claude".to_string()),
                resource: "build:cargo".to_string(),
                mode: LeaseMode::Exclusive,
                ttl_sec: Some(60),
                reason: None,
                justification: None,
            },
        );
        assert_eq!(b1.status, ClaimStatus::Granted);

        // Even with Read mode, semaphore max_concurrency = 1 blocks a second agent
        let b2 = claim_resource(
            &state,
            ClaimRequest {
                agent_id: Some("codex".to_string()),
                resource: "build:cargo".to_string(),
                mode: LeaseMode::Read,
                ttl_sec: Some(60),
                reason: None,
                justification: None,
            },
        );
        assert_eq!(b2.status, ClaimStatus::Denied);

        // Force-expire claude's lease and verify reaper cleans it and emits LeasesUpdated
        let mut rx = state.subscribe();
        let lease_id = b1.lease.unwrap().lease_id;
        {
            let mut entry = state.leases.get_mut(&lease_id).unwrap();
            entry.expires_at = Utc::now() - ChronoDuration::seconds(5);
        }
        let reaped = reap_expired_leases(&state);
        assert_eq!(reaped, 1);
        assert!(list_resources(&state).is_empty());

        let mut saw_leases_updated = false;
        while let Ok(ev) = rx.try_recv() {
            if matches!(ev, HubEvent::LeasesUpdated(ref list) if list.is_empty()) {
                saw_leases_updated = true;
            }
        }
        assert!(saw_leases_updated);

        // Now codex can acquire build:cargo
        let b3 = claim_resource(
            &state,
            ClaimRequest {
                agent_id: Some("codex".to_string()),
                resource: "build:cargo".to_string(),
                mode: LeaseMode::Exclusive,
                ttl_sec: Some(60),
                reason: None,
                justification: None,
            },
        );
        assert_eq!(b3.status, ClaimStatus::Granted);
    }
}
