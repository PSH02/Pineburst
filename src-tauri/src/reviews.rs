use std::collections::HashMap;
use std::path::{Component, Path, PathBuf};
use std::process::Command;

use chrono::Utc;
use uuid::Uuid;

use crate::models::{
    BehaviorProof, CreateReviewRequest, DecisionCardRequest, DecisionSeverity, DecisionSummary,
    DiffStat, HubEvent, KeyDecision, PrReceiptConfig, ProofArtifactKind, ReviewFilter, ReviewItem,
    ReviewQuery, ReviewStatus, TasteSignalKind, WorkerJob,
};
use crate::state::HubState;

const REVIEW_FILE: &str = ".pineburst/reviews.json";

pub(crate) fn load(root: &Path) -> Result<Vec<ReviewItem>, String> {
    let path = root.join(REVIEW_FILE);
    match std::fs::read_to_string(&path) {
        Ok(json) => {
            serde_json::from_str(&json).map_err(|error| format!("{}: {error}", path.display()))
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(Vec::new()),
        Err(error) => Err(format!("{}: {error}", path.display())),
    }
}

fn edit<T>(
    state: &HubState,
    change: impl FnOnce(&mut Vec<ReviewItem>) -> Result<T, String>,
) -> Result<T, String> {
    let _workspace = state.worktree_operations.lock().unwrap();
    let root = state.workspace_root();
    let mut reviews = state.reviews.write().unwrap();
    let mut next = reviews.as_ref().map_err(Clone::clone)?.clone();
    let result = change(&mut next)?;
    let json = serde_json::to_string_pretty(&next).map_err(|error| error.to_string())?;
    crate::setup::write_atomic(&root.join(REVIEW_FILE), &json)?;
    state.emit(HubEvent::ReviewsUpdated(next.clone()));
    *reviews = Ok(next);
    Ok(result)
}

pub fn list(state: &HubState, query: ReviewQuery) -> Result<Vec<ReviewItem>, String> {
    let filter_path = query.path.as_deref().map(|path| state.normalize_path(path));
    let reviews = state.reviews.read().unwrap();
    Ok(reviews
        .as_ref()
        .map_err(Clone::clone)?
        .iter()
        .rev()
        .filter(|item| {
            matches!(query.status, ReviewFilter::All) || item.status == ReviewStatus::Open
        })
        .filter(|item| filter_path.as_ref().is_none_or(|path| item.path == *path))
        .filter(|item| {
            query
                .job_id
                .as_ref()
                .is_none_or(|id| item.job_id.as_ref() == Some(id))
        })
        .cloned()
        .collect())
}

pub fn create(state: &HubState, request: CreateReviewRequest) -> Result<ReviewItem, String> {
    if request.start_line == 0 || request.end_line < request.start_line {
        return Err("Review lines must form a valid 1-based range".into());
    }
    let comment = request.comment.trim();
    if comment.is_empty() {
        return Err("Enter a review comment".into());
    }
    edit(state, |items| {
        let root = state
            .workspace_root()
            .canonicalize()
            .map_err(|e| e.to_string())?;
        let worktree = request
            .worktree_path
            .as_ref()
            .map(|path| {
                let path = root.join(path).canonicalize().map_err(|e| e.to_string())?;
                if path != root && !crate::worktree::shares_repository(&root, &path) {
                    return Err("Review worktree belongs to a different repository".into());
                }
                Ok::<_, String>(path)
            })
            .transpose()?;
        let scope = worktree.as_deref().unwrap_or(&root);
        let absolute = scope.join(request.path.trim());
        let path = absolute
            .strip_prefix(scope)
            .map_err(|_| "Review file is outside the workspace")?;
        if path.as_os_str().is_empty()
            || path
                .components()
                .any(|part| !matches!(part, Component::Normal(_)))
        {
            return Err("Review requires a workspace-relative file path".into());
        }
        // Changed or deleted diff paths need not exist. Their nearest existing parent
        // must still resolve inside the selected worktree.
        let ancestor = absolute
            .ancestors()
            .find_map(|part| part.canonicalize().ok());
        if ancestor.is_none_or(|part| !part.starts_with(scope)) {
            return Err("Review file resolves outside the workspace".into());
        }
        let branch = crate::worktree::detect_worktree(scope).branch_name;
        let item = ReviewItem {
            id: Uuid::new_v4().to_string(),
            path: path.to_string_lossy().into_owned(),
            start_line: request.start_line,
            end_line: request.end_line,
            snippet: request.snippet,
            comment: comment.into(),
            branch_name: request.branch_name.or(branch),
            worktree_path: worktree.map(|path| path.to_string_lossy().into_owned()),
            job_id: request.job_id,
            status: ReviewStatus::Open,
            created_at: Utc::now(),
            resolved_at: None,
            resolved_by: None,
            resolution_note: None,
        };
        items.push(item.clone());
        Ok(item)
    })
    .inspect(|item| {
        if state
            .config
            .read()
            .expect("config lock poisoned")
            .taste_compiler
            .auto_extract_from_reviews
        {
            crate::taste_compiler::record_signal_silent(
                state,
                TasteSignalKind::ReviewComment,
                item.comment.clone(),
                Some(item.path.clone()),
                item.snippet.clone(),
                vec!["review".to_string()],
            );
        }
    })
}

pub fn resolve(
    state: &HubState,
    ids: &[String],
    by: &str,
    note: Option<&str>,
) -> Result<Vec<ReviewItem>, String> {
    if ids.is_empty() {
        return Err("At least one review ID is required".into());
    }
    edit(state, |items| {
        let mut result = Vec::new();
        for id in ids {
            let item = items
                .iter_mut()
                .find(|item| &item.id == id)
                .ok_or_else(|| format!("Unknown review {id}"))?;
            if item.status == ReviewStatus::Open {
                item.status = ReviewStatus::Resolved;
                item.resolved_at = Some(Utc::now());
                item.resolved_by = Some(by.into());
                item.resolution_note = note.map(str::to_owned);
            }
            result.push(item.clone());
        }
        Ok(result)
    })
}

pub fn delete(state: &HubState, id: &str) -> Result<bool, String> {
    edit(state, |items| {
        let before = items.len();
        items.retain(|item| item.id != id);
        Ok(items.len() != before)
    })
}

// ============================================================================
// Engine 1: Behavioral Proof & Decision Surface (10-Second Executive Review)
// ============================================================================

fn run_git_readonly(cwd: &Path, args: &[&str]) -> Option<String> {
    let out = Command::new("git")
        .args(args)
        .current_dir(cwd)
        .output()
        .ok()?;
    if out.status.success() {
        Some(String::from_utf8_lossy(&out.stdout).to_string())
    } else {
        None
    }
}

fn collect_diff_bundle(cwd: &Path, max_diff_lines: Option<u32>) -> (Vec<String>, DiffStat, String) {
    let mut changed_files: Vec<String> = Vec::new();
    if let Some(status) = run_git_readonly(cwd, &["status", "--porcelain"]) {
        for line in status.lines() {
            if line.len() > 3 {
                let path = line[3..].trim();
                let clean = path.rsplit(" -> ").next().unwrap_or(path).trim_matches('"');
                if !clean.is_empty() && !changed_files.iter().any(|p| p == clean) {
                    changed_files.push(clean.to_string());
                }
            }
        }
    }

    // Also include commits ahead of HEAD~1 / main if working tree is clean on a worktree branch
    let base_ref = ["main", "master", "HEAD~1"]
        .into_iter()
        .find(|candidate| run_git_readonly(cwd, &["rev-parse", "--verify", candidate]).is_some());

    let diff_text = {
        let working = run_git_readonly(cwd, &["diff", "--unified=2"]).unwrap_or_default();
        if !working.trim().is_empty() {
            working
        } else if let Some(base) = base_ref {
            let range = format!("{base}...HEAD");
            if let Some(names) = run_git_readonly(cwd, &["diff", "--name-only", &range]) {
                for line in names.lines().map(str::trim).filter(|l| !l.is_empty()) {
                    if !changed_files.iter().any(|p| p == line) {
                        changed_files.push(line.to_string());
                    }
                }
            }
            run_git_readonly(cwd, &["diff", "--unified=2", &range]).unwrap_or_default()
        } else {
            String::new()
        }
    };

    let mut stat = crate::worker_pool::compute_diff_stat(cwd, max_diff_lines);
    if stat.total_lines == 0 && !diff_text.trim().is_empty() {
        if let Some(base) = base_ref {
            let range = format!("{base}...HEAD");
            if let Some(shortstat) = run_git_readonly(cwd, &["diff", "--shortstat", &range]) {
                stat = crate::worker_pool::parse_git_shortstat(&shortstat, max_diff_lines);
            }
        }
    }
    if stat.files_changed == 0 && !changed_files.is_empty() {
        stat.files_changed = changed_files.len() as u32;
    }

    (changed_files, stat, diff_text)
}

fn first_matching_added_line(diff_text: &str, needles: &[&str]) -> Option<String> {
    for line in diff_text.lines() {
        if !line.starts_with('+') || line.starts_with("+++") {
            continue;
        }
        let lower = line.to_ascii_lowercase();
        if needles.iter().any(|n| lower.contains(n)) {
            let trimmed = line[1..].trim();
            if !trimmed.is_empty() {
                return Some(trimmed.chars().take(120).collect());
            }
        }
    }
    None
}

fn extract_before_after_snippet(diff_text: &str) -> (Option<String>, Option<String>) {
    let mut before = Vec::new();
    let mut after = Vec::new();
    for line in diff_text.lines() {
        if line.starts_with("---") || line.starts_with("+++") || line.starts_with("@@") {
            continue;
        }
        if line.starts_with('-') && before.len() < 4 {
            before.push(line[1..].trim_end().to_string());
        } else if line.starts_with('+') && after.len() < 4 {
            after.push(line[1..].trim_end().to_string());
        }
        if before.len() >= 4 && after.len() >= 4 {
            break;
        }
    }
    (
        (!before.is_empty()).then(|| before.join("\n")),
        (!after.is_empty()).then(|| after.join("\n")),
    )
}

pub fn extract_top_decisions(
    changed_files: &[String],
    diff_text: &str,
    diff_stat: &DiffStat,
    protected_paths: &[String],
) -> Vec<KeyDecision> {
    let mut candidates: Vec<(u8, KeyDecision)> = Vec::new();

    // 1. DB Schema / Migration changes
    if let Some(path) = changed_files.iter().find(|p| {
        let l = p.to_ascii_lowercase();
        l.contains("migration") || l.ends_with(".sql") || l.contains("schema.prisma")
    }) {
        candidates.push((
            100,
            KeyDecision {
                id: "dec-schema".to_string(),
                title: "Database schema or migration modified".to_string(),
                category: "schema".to_string(),
                impact: format!("Persistent data model changed in `{path}`"),
                severity: DecisionSeverity::High,
                path: Some(path.clone()),
                detail: first_matching_added_line(
                    diff_text,
                    &["create table", "alter table", "drop ", "add column"],
                ),
                irreversible: true,
            },
        ));
    }

    // 2. External dependency manifest changes
    if let Some(path) = changed_files.iter().find(|p| {
        let base = p.rsplit('/').next().unwrap_or(p);
        matches!(
            base,
            "Cargo.toml"
                | "package.json"
                | "pyproject.toml"
                | "go.mod"
                | "requirements.txt"
                | "pnpm-lock.yaml"
                | "Cargo.lock"
        )
    }) {
        candidates.push((
            95,
            KeyDecision {
                id: "dec-deps".to_string(),
                title: "External dependencies or manifest updated".to_string(),
                category: "dependency".to_string(),
                impact: format!("Dependency graph or build manifest touched in `{path}`"),
                severity: DecisionSeverity::High,
                path: Some(path.clone()),
                detail: first_matching_added_line(diff_text, &["=", "\":", "dependencies"]),
                irreversible: true,
            },
        ));
    }

    // 3. Protected paths / Security / Auth / Permissions
    let protected_hit = changed_files.iter().find(|p| {
        protected_paths
            .iter()
            .any(|pat| crate::gatekeeper::path_matches_pattern(p, pat))
    });
    if let Some(path) = protected_hit {
        candidates.push((
            92,
            KeyDecision {
                id: "dec-protected".to_string(),
                title: "Protected workspace file modified".to_string(),
                category: "security".to_string(),
                impact: format!("Protected path `{path}` requires explicit review before landing"),
                severity: DecisionSeverity::High,
                path: Some(path.clone()),
                detail: None,
                irreversible: true,
            },
        ));
    } else if let Some(path) = changed_files.iter().find(|p| {
        let l = p.to_ascii_lowercase();
        l.contains("auth")
            || l.contains("security")
            || l.contains("permission")
            || l.contains("gatekeeper")
    }) {
        candidates.push((
            88,
            KeyDecision {
                id: "dec-security".to_string(),
                title: "Auth, access-control, or guard logic changed".to_string(),
                category: "security".to_string(),
                impact: format!("Trust boundary updated in `{path}`"),
                severity: DecisionSeverity::High,
                path: Some(path.clone()),
                detail: first_matching_added_line(
                    diff_text,
                    &["token", "auth", "secret", "lease", "allow", "deny"],
                ),
                irreversible: true,
            },
        ));
    }

    // 4. Timeouts, budgets, retries, or runtime config tuning
    if let Some(line) = first_matching_added_line(
        diff_text,
        &["timeout", "ttl", "budget", "max_retries", "rate_limit", "max_adversarial"],
    ) {
        candidates.push((
            82,
            KeyDecision {
                id: "dec-runtime-limit".to_string(),
                title: "Runtime timeout, budget, or retry threshold changed".to_string(),
                category: "config".to_string(),
                impact: "Changes operational latency, cost ceiling, or retry behavior".to_string(),
                severity: DecisionSeverity::Medium,
                path: changed_files.first().cloned(),
                detail: Some(line),
                irreversible: false,
            },
        ));
    }

    // 5. Public API / HTTP routes / MCP tools / UI contract
    if let Some(line) = first_matching_added_line(
        diff_text,
        &[".route(", "#[tool(", "#[tauri::command]", "export interface", "pub struct "],
    ) {
        let api_path = changed_files
            .iter()
            .find(|p| {
                p.contains("hub.rs")
                    || p.contains("mcp.rs")
                    || p.contains("api.ts")
                    || p.contains("models.rs")
                    || p.contains("types/")
            })
            .cloned()
            .or_else(|| changed_files.first().cloned());
        candidates.push((
            78,
            KeyDecision {
                id: "dec-api".to_string(),
                title: "Public API, MCP tool, or schema contract updated".to_string(),
                category: "api".to_string(),
                impact: "External callers, IPC commands, or serialized payloads are affected"
                    .to_string(),
                severity: DecisionSeverity::Medium,
                path: api_path,
                detail: Some(line),
                irreversible: true,
            },
        ));
    }

    // 6. Large blast radius warning
    if diff_stat.blast_radius_warning || diff_stat.total_lines >= 120 {
        candidates.push((
            70,
            KeyDecision {
                id: "dec-blast".to_string(),
                title: format!(
                    "Large diff footprint (+{} / -{} lines)",
                    diff_stat.insertions, diff_stat.deletions
                ),
                category: "blast_radius".to_string(),
                impact: format!(
                    "Spans {} file(s); consider verifying edge cases before landing",
                    diff_stat.files_changed.max(changed_files.len() as u32)
                ),
                severity: if diff_stat.blast_radius_warning {
                    DecisionSeverity::High
                } else {
                    DecisionSeverity::Medium
                },
                path: changed_files.first().cloned(),
                detail: None,
                irreversible: false,
            },
        ));
    }

    // Fallback decision if diff has changes but no specialized trigger matched
    if candidates.is_empty() && !changed_files.is_empty() {
        let sample = changed_files
            .iter()
            .take(3)
            .cloned()
            .collect::<Vec<_>>()
            .join(", ");
        candidates.push((
            40,
            KeyDecision {
                id: "dec-scope".to_string(),
                title: format!("Scoped code change across {} file(s)", changed_files.len()),
                category: "code".to_string(),
                impact: format!("Modified: {sample}"),
                severity: DecisionSeverity::Low,
                path: changed_files.first().cloned(),
                detail: None,
                irreversible: false,
            },
        ));
    }

    candidates.sort_by(|a, b| b.0.cmp(&a.0));
    candidates.into_iter().take(3).map(|(_, d)| d).collect()
}

fn summarize_verify_output(output: &str) -> String {
    for line in output.lines().rev() {
        let trimmed = line.trim();
        if trimmed.contains("test result:")
            || trimmed.contains("passed")
            || trimmed.contains("failed")
            || trimmed.contains("error[")
        {
            return trimmed.chars().take(180).collect();
        }
    }
    output
        .lines()
        .rev()
        .find(|l| !l.trim().is_empty())
        .map(|l| l.trim().chars().take(180).collect())
        .unwrap_or_else(|| "Command completed.".to_string())
}

pub fn build_decision_summary(
    state: &HubState,
    req: &DecisionCardRequest,
) -> Result<DecisionSummary, String> {
    let job: Option<WorkerJob> = if let Some(jid) = req.job_id.as_deref() {
        state.worker_jobs.get(jid).map(|e| e.value().clone())
    } else if let Some(wt) = req.worktree_path.as_deref() {
        state
            .worker_jobs
            .iter()
            .map(|e| e.value().clone())
            .filter(|j| j.worktree_path.as_deref() == Some(wt))
            .max_by_key(|j| j.started_at)
    } else {
        None
    };

    let target_path: PathBuf = req
        .worktree_path
        .as_deref()
        .or_else(|| job.as_ref().and_then(|j| j.worktree_path.as_deref()))
        .map(PathBuf::from)
        .unwrap_or_else(|| state.workspace_root());

    if !target_path.exists() {
        return Err(format!(
            "Target directory does not exist: {}",
            target_path.display()
        ));
    }

    let cfg = state.config.read().expect("config lock poisoned").clone();
    let max_diff_lines = job
        .as_ref()
        .and_then(|j| j.diff_stat.as_ref().and_then(|d| d.max_diff_lines))
        .or_else(|| {
            req.worker_id
                .as_deref()
                .or_else(|| job.as_ref().map(|j| j.worker_id.as_str()))
                .and_then(|wid| state.workers.get(wid).and_then(|w| w.max_diff_lines))
        });

    let (mut changed_files, mut diff_stat, diff_text) =
        collect_diff_bundle(&target_path, max_diff_lines);
    if changed_files.is_empty() {
        if let Some(ref j) = job {
            changed_files = j.changed_files.clone();
            if let Some(ref ds) = j.diff_stat {
                diff_stat = ds.clone();
            }
        }
    }

    let top_decisions = extract_top_decisions(
        &changed_files,
        &diff_text,
        &diff_stat,
        &cfg.gatekeeper.protected_paths,
    );

    let mut proofs: Vec<BehaviorProof> = Vec::new();
    let verified = job.as_ref().is_some_and(|j| j.verified);
    let adversarial_result = job.as_ref().and_then(|j| j.adversarial_result.clone());
    let battle_tested = job.as_ref().is_some_and(|j| j.battle_tested)
        || adversarial_result.as_ref().is_some_and(|r| r.survived);

    // Proof 1: Verification Command / Test Run
    if let Some(ref j) = job {
        if j.verify_cmd.is_some() || j.verify_attempts > 0 {
            let mut metrics = HashMap::new();
            metrics.insert("attempts".to_string(), j.verify_attempts.to_string());
            let summary = j
                .verify_output
                .as_deref()
                .map(summarize_verify_output)
                .unwrap_or_else(|| {
                    if j.verified {
                        "Verification passed (exit 0)".to_string()
                    } else {
                        "Verification did not pass".to_string()
                    }
                });
            proofs.push(BehaviorProof {
                kind: ProofArtifactKind::TestRun,
                title: if j.verified {
                    "Verification passed".to_string()
                } else {
                    "Verification failed".to_string()
                },
                passed: j.verified,
                command: j.verify_cmd.clone(),
                summary,
                duration_ms: j
                    .finished_at
                    .map(|fin| (fin - j.started_at).num_milliseconds().max(0) as u64),
                exit_code: Some(if j.verified { 0 } else { 1 }),
                before_snapshot: None,
                after_snapshot: None,
                metrics,
            });
        }
    }

    // Proof 2: Cross-Model Adversarial Gate
    if let Some(ref adv) = adversarial_result {
        let mut metrics = HashMap::new();
        metrics.insert(
            "survival_score".to_string(),
            format!("{}/100", adv.survival_score),
        );
        metrics.insert("rounds".to_string(), adv.rounds_executed.to_string());
        metrics.insert("builder_family".to_string(), adv.builder_family.clone());
        if let Some(ref bf) = adv.breaker_family {
            metrics.insert("breaker_family".to_string(), bf.clone());
        }
        proofs.push(BehaviorProof {
            kind: ProofArtifactKind::AdversarialGate,
            title: if adv.survived {
                "Battle-Tested ✓ (Cross-Model Breaker)".to_string()
            } else {
                format!("Breaker found {} issue(s)", adv.findings.len())
            },
            passed: adv.survived,
            command: adv.breaker_worker_id.clone(),
            summary: adv.summary.clone(),
            duration_ms: None,
            exit_code: None,
            before_snapshot: None,
            after_snapshot: None,
            metrics,
        });
    }

    // Proof 3: Architecture Guard
    let arch_report = crate::librarian::run_arch_guard(state, Some(&target_path));
    let arch_violations = arch_report.violations.len() as u32;
    {
        let mut metrics = HashMap::new();
        metrics.insert("violations".to_string(), arch_violations.to_string());
        proofs.push(BehaviorProof {
            kind: ProofArtifactKind::ArchitectureGuard,
            title: if arch_report.passed {
                "Architecture Guard clean".to_string()
            } else {
                format!("Architecture Guard: {arch_violations} violation(s)")
            },
            passed: arch_report.passed,
            command: Some("lever:arch-guard".to_string()),
            summary: arch_report.summary,
            duration_ms: None,
            exit_code: Some(if arch_report.passed { 0 } else { 1 }),
            before_snapshot: None,
            after_snapshot: None,
            metrics,
        });
    }

    // Proof 4: Diff Snapshot & Blast Radius
    let (before_snapshot, after_snapshot) = extract_before_after_snippet(&diff_text);
    {
        let mut metrics = HashMap::new();
        metrics.insert(
            "files".to_string(),
            diff_stat.files_changed.max(changed_files.len() as u32).to_string(),
        );
        metrics.insert("insertions".to_string(), format!("+{}", diff_stat.insertions));
        metrics.insert("deletions".to_string(), format!("-{}", diff_stat.deletions));
        proofs.push(BehaviorProof {
            kind: ProofArtifactKind::DiffSnapshot,
            title: "Blast Radius & Diff Snapshot".to_string(),
            passed: !diff_stat.blast_radius_warning,
            command: Some("git diff --shortstat".to_string()),
            summary: format!(
                "+{} / -{} lines across {} file(s){}",
                diff_stat.insertions,
                diff_stat.deletions,
                diff_stat.files_changed.max(changed_files.len() as u32),
                if diff_stat.blast_radius_warning {
                    " (blast radius warning)"
                } else {
                    ""
                }
            ),
            duration_ms: None,
            exit_code: Some(0),
            before_snapshot,
            after_snapshot,
            metrics,
        });
    }

    let branch_name = job
        .as_ref()
        .and_then(|j| j.branch_name.clone())
        .or_else(|| crate::worktree::detect_worktree(&target_path).branch_name);

    let headline = if let Some(first) = top_decisions.first() {
        format!(
            "{} · +{} / -{} ({} files)",
            first.title,
            diff_stat.insertions,
            diff_stat.deletions,
            diff_stat.files_changed.max(changed_files.len() as u32)
        )
    } else {
        format!(
            "No pending diff detected in {}",
            branch_name.as_deref().unwrap_or("workspace")
        )
    };

    Ok(DecisionSummary {
        job_id: job.as_ref().map(|j| j.job_id.clone()).or_else(|| req.job_id.clone()),
        worker_id: job
            .as_ref()
            .map(|j| j.worker_id.clone())
            .or_else(|| req.worker_id.clone()),
        worktree_path: Some(target_path.to_string_lossy().to_string()),
        branch_name,
        headline,
        top_decisions,
        proofs,
        diff_stat,
        changed_files,
        verified,
        battle_tested,
        adversarial_result,
        arch_guard_violations: arch_violations,
        generated_at: Utc::now(),
    })
}

pub fn render_pr_verification_receipt(
    summary: &DecisionSummary,
    cfg: &PrReceiptConfig,
) -> String {
    if !cfg.enabled {
        return "Created by Pineburst Worktree Landing.".to_string();
    }
    let badge = if summary.battle_tested {
        "Battle-Tested ✓"
    } else if summary.verified {
        "Verified ✓"
    } else {
        "Unverified"
    };

    let mut lines = Vec::new();
    lines.push(format!("Created by Pineburst Worktree Landing — **{badge}**."));
    lines.push(String::new());
    lines.push(format!(
        "<details>\n<summary>🛡️ Pineburst Verification Receipt ({badge})</summary>\n"
    ));

    if !summary.top_decisions.is_empty() {
        lines.push("### Top Decisions".to_string());
        for dec in &summary.top_decisions {
            let sev = match dec.severity {
                DecisionSeverity::High => "HIGH",
                DecisionSeverity::Medium => "MED",
                DecisionSeverity::Low => "LOW",
            };
            let irrev = if dec.irreversible { " · irreversible" } else { "" };
            lines.push(format!("- **[{sev}{irrev}] {}** — {}", dec.title, dec.impact));
        }
        lines.push(String::new());
    }

    lines.push("### Verification Checks".to_string());
    lines.push(format!(
        "- **Verify Command**: {}",
        if summary.verified { "Passed ✓" } else { "Not passed / skipped" }
    ));
    if cfg.include_breaker_summary {
        if let Some(ref adv) = summary.adversarial_result {
            lines.push(format!(
                "- **Adversarial Breaker** (`{}` vs `{}`): {} (survival {}/100)",
                adv.builder_family,
                adv.breaker_family.as_deref().unwrap_or("none"),
                if adv.survived { "Battle-Tested ✓" } else { "Findings reported" },
                adv.survival_score
            ));
        } else {
            lines.push("- **Adversarial Breaker**: Skipped / not configured".to_string());
        }
    }
    if cfg.include_blast_radius {
        lines.push(format!(
            "- **Blast Radius**: `+{} / -{}` across `{}` file(s){}",
            summary.diff_stat.insertions,
            summary.diff_stat.deletions,
            summary.diff_stat.files_changed.max(summary.changed_files.len() as u32),
            if summary.diff_stat.blast_radius_warning {
                " ⚠️ exceeds threshold"
            } else {
                ""
            }
        ));
    }
    lines.push(format!(
        "- **Architecture Guard**: {}",
        if summary.arch_guard_violations == 0 {
            "Passed ✓ (0 violations)".to_string()
        } else {
            format!("{} violation(s)", summary.arch_guard_violations)
        }
    ));
    lines.push("\n</details>".to_string());
    lines.join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decision_summary_extracts_top_decisions_and_renders_pr_receipt() {
        let changed = vec![
            "Cargo.toml".to_string(),
            "migrations/001_init.sql".to_string(),
            "src/hub.rs".to_string(),
        ];
        let diff = "+CREATE TABLE sessions (id TEXT);\n+timeout_sec = 30\n+.route(\"/api/v2\", get(h))\n";
        let stat = DiffStat {
            files_changed: 3,
            insertions: 140,
            deletions: 10,
            total_lines: 150,
            blast_radius_warning: false,
            max_diff_lines: Some(400),
        };
        let decisions = extract_top_decisions(&changed, diff, &stat, &["Cargo.toml".to_string()]);
        assert_eq!(decisions.len(), 3);
        assert_eq!(decisions[0].category, "schema");
        assert!(decisions[0].irreversible);

        let summary = DecisionSummary {
            job_id: Some("j1".to_string()),
            worker_id: Some("claude".to_string()),
            worktree_path: Some("/tmp/wt".to_string()),
            branch_name: Some("pine/feat".to_string()),
            headline: "Schema updated".to_string(),
            top_decisions: decisions,
            proofs: Vec::new(),
            diff_stat: stat,
            changed_files: changed,
            verified: true,
            battle_tested: true,
            adversarial_result: None,
            arch_guard_violations: 0,
            generated_at: Utc::now(),
        };
        let receipt = render_pr_verification_receipt(&summary, &PrReceiptConfig::default());
        assert!(receipt.contains("Battle-Tested ✓"));
        assert!(receipt.contains("Pineburst Verification Receipt"));
        assert!(receipt.contains("+140 / -10"));
        assert!(receipt.contains("Passed ✓ (0 violations)"));
    }
}
