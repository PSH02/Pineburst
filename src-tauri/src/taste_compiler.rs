use std::collections::HashMap;
use std::path::{Path, PathBuf};

use chrono::{DateTime, Utc};
use uuid::Uuid;

use crate::models::{
    DoNotMimicRule, PineburstConfig, RecordTasteSignalRequest, TasteCompileReport, TasteRule,
    TasteRuleDecisionRequest, TasteRuleScope, TasteRuleStatus, TasteSignal, TasteSignalKind,
};
use crate::state::HubState;

const SIGNALS_FILE: &str = ".pineburst/taste-signals.json";
const DRAFT_MD_FILE: &str = ".pineburst/taste-rules.md";
const MAX_SIGNALS: usize = 300;

pub fn global_taste_yaml_path() -> Option<PathBuf> {
    if let Ok(override_path) = std::env::var("PINEBURST_GLOBAL_TASTE_FILE") {
        let trimmed = override_path.trim();
        if !trimmed.is_empty() {
            return Some(PathBuf::from(trimmed));
        }
    }
    let home = std::env::var_os("HOME").or_else(|| std::env::var_os("USERPROFILE"))?;
    Some(PathBuf::from(home).join(".pineburst").join("global-taste.yaml"))
}

pub fn repo_taste_yaml_path(root: &Path, cfg: &PineburstConfig) -> PathBuf {
    let rel = cfg.taste_compiler.share_in_repo_path.trim();
    if rel.is_empty() {
        root.join(".pineburst/taste.yaml")
    } else {
        root.join(rel)
    }
}

fn yaml_escape(s: &str) -> String {
    serde_json::to_string(s).unwrap_or_else(|_| format!("\"{}\"", s.replace('"', "\\\"")))
}

fn yaml_unescape(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.starts_with('"') && trimmed.ends_with('"') && trimmed.len() >= 2 {
        serde_json::from_str::<String>(trimmed)
            .unwrap_or_else(|_| trimmed[1..trimmed.len() - 1].to_string())
    } else if trimmed.starts_with('\'') && trimmed.ends_with('\'') && trimmed.len() >= 2 {
        trimmed[1..trimmed.len() - 1].to_string()
    } else {
        trimmed.to_string()
    }
}

pub fn serialize_rules_yaml(rules: &[TasteRule]) -> String {
    let mut out = String::from("# Pineburst Taste & Memory Compiler Rules (v2)\nversion: 1\nrules:\n");
    if rules.is_empty() {
        out.push_str("  []\n");
        return out;
    }
    for rule in rules {
        let scope = match rule.scope {
            TasteRuleScope::Repo => "repo",
            TasteRuleScope::Global => "global",
        };
        let status = match rule.status {
            TasteRuleStatus::Pending => "pending",
            TasteRuleStatus::Approved => "approved",
            TasteRuleStatus::Dismissed => "dismissed",
        };
        out.push_str(&format!("  - id: {}\n", yaml_escape(&rule.id)));
        out.push_str(&format!("    title: {}\n", yaml_escape(&rule.title)));
        out.push_str(&format!("    instruction: {}\n", yaml_escape(&rule.instruction)));
        out.push_str(&format!("    rationale: {}\n", yaml_escape(&rule.rationale)));
        out.push_str(&format!("    scope: {scope}\n"));
        out.push_str(&format!("    status: {status}\n"));
        out.push_str(&format!("    confidence: {:.2}\n", rule.confidence));
        out.push_str(&format!("    evidence_count: {}\n", rule.evidence_count));
        if let Some(ref pat) = rule.do_not_mimic_pattern {
            out.push_str(&format!("    do_not_mimic_pattern: {}\n", yaml_escape(pat)));
        }
        if let Some(ref pref) = rule.prefer_instead {
            out.push_str(&format!("    prefer_instead: {}\n", yaml_escape(pref)));
        }
        out.push_str(&format!(
            "    created_at: {}\n",
            yaml_escape(&rule.created_at.to_rfc3339())
        ));
        out.push_str(&format!(
            "    updated_at: {}\n",
            yaml_escape(&rule.updated_at.to_rfc3339())
        ));
    }
    out
}

pub fn parse_rules_yaml(raw: &str, default_scope: TasteRuleScope) -> Vec<TasteRule> {
    let mut rules: Vec<TasteRule> = Vec::new();
    let mut cur: Option<HashMap<String, String>> = None;

    let flush = |map: HashMap<String, String>, out: &mut Vec<TasteRule>| {
        let Some(id) = map.get("id").filter(|s| !s.is_empty()).cloned() else {
            return;
        };
        let Some(instruction) = map.get("instruction").filter(|s| !s.is_empty()).cloned() else {
            return;
        };
        let title = map.get("title").cloned().unwrap_or_else(|| id.clone());
        let rationale = map.get("rationale").cloned().unwrap_or_default();
        let scope = match map.get("scope").map(|s| s.as_str()) {
            Some("global") => TasteRuleScope::Global,
            Some("repo") => TasteRuleScope::Repo,
            _ => default_scope,
        };
        let status = match map.get("status").map(|s| s.as_str()) {
            Some("approved") => TasteRuleStatus::Approved,
            Some("dismissed") => TasteRuleStatus::Dismissed,
            _ => TasteRuleStatus::Pending,
        };
        let confidence = map
            .get("confidence")
            .and_then(|s| s.parse::<f32>().ok())
            .unwrap_or(0.75);
        let evidence_count = map
            .get("evidence_count")
            .and_then(|s| s.parse::<u32>().ok())
            .unwrap_or(1);
        let now = Utc::now();
        let created_at = map
            .get("created_at")
            .and_then(|s| DateTime::parse_from_rfc3339(s).ok())
            .map(|dt| dt.with_timezone(&Utc))
            .unwrap_or(now);
        let updated_at = map
            .get("updated_at")
            .and_then(|s| DateTime::parse_from_rfc3339(s).ok())
            .map(|dt| dt.with_timezone(&Utc))
            .unwrap_or(now);

        out.push(TasteRule {
            id,
            title,
            instruction,
            rationale,
            scope,
            status,
            confidence,
            evidence_count,
            source_signals: Vec::new(),
            do_not_mimic_pattern: map.get("do_not_mimic_pattern").cloned(),
            prefer_instead: map.get("prefer_instead").cloned(),
            created_at,
            updated_at,
        });
    };

    for line in raw.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') || trimmed == "[]" {
            continue;
        }
        if let Some(rest) = trimmed.strip_prefix("- ") {
            if let Some(prev) = cur.take() {
                flush(prev, &mut rules);
            }
            let mut map = HashMap::new();
            if let Some((k, v)) = rest.split_once(':') {
                map.insert(k.trim().to_string(), yaml_unescape(v));
            }
            cur = Some(map);
        } else if let Some(ref mut map) = cur {
            if let Some((k, v)) = trimmed.split_once(':') {
                map.insert(k.trim().to_string(), yaml_unescape(v));
            }
        }
    }
    if let Some(last) = cur.take() {
        flush(last, &mut rules);
    }
    rules
}

fn load_rules_file(path: &Path, scope: TasteRuleScope) -> Vec<TasteRule> {
    let Ok(raw) = std::fs::read_to_string(path) else {
        return Vec::new();
    };
    parse_rules_yaml(&raw, scope)
}

fn save_rules_file(path: &Path, rules: &[TasteRule]) -> Result<(), String> {
    let yaml = serialize_rules_yaml(rules);
    crate::setup::write_atomic(path, &yaml)
}

pub fn load_all_rules(workspace_root: &Path, cfg: &PineburstConfig) -> Vec<TasteRule> {
    let mut by_id: HashMap<String, TasteRule> = HashMap::new();
    if let Some(global_path) = global_taste_yaml_path() {
        for r in load_rules_file(&global_path, TasteRuleScope::Global) {
            by_id.insert(r.id.clone(), r);
        }
    }
    let repo_path = repo_taste_yaml_path(workspace_root, cfg);
    for r in load_rules_file(&repo_path, TasteRuleScope::Repo) {
        by_id.insert(r.id.clone(), r);
    }
    let mut rules: Vec<TasteRule> = by_id.into_values().collect();
    rules.sort_by(|a, b| b.updated_at.cmp(&a.updated_at));
    rules
}

fn save_all_rules(
    workspace_root: &Path,
    cfg: &PineburstConfig,
    rules: &[TasteRule],
) -> Result<(PathBuf, Option<PathBuf>), String> {
    let repo_rules: Vec<TasteRule> = rules
        .iter()
        .filter(|r| r.scope == TasteRuleScope::Repo)
        .cloned()
        .collect();
    let global_rules: Vec<TasteRule> = rules
        .iter()
        .filter(|r| r.scope == TasteRuleScope::Global)
        .cloned()
        .collect();

    let repo_path = repo_taste_yaml_path(workspace_root, cfg);
    save_rules_file(&repo_path, &repo_rules)?;

    let global_path = global_taste_yaml_path();
    if let Some(ref gp) = global_path {
        if !global_rules.is_empty() || gp.exists() {
            let _ = save_rules_file(gp, &global_rules);
        }
    }
    Ok((repo_path, global_path))
}

fn load_signals(root: &Path) -> Vec<TasteSignal> {
    let path = root.join(SIGNALS_FILE);
    let Ok(raw) = std::fs::read_to_string(&path) else {
        return Vec::new();
    };
    serde_json::from_str(&raw).unwrap_or_default()
}

fn save_signals(root: &Path, signals: &[TasteSignal]) -> Result<(), String> {
    let start = signals.len().saturating_sub(MAX_SIGNALS);
    let json = serde_json::to_string_pretty(&signals[start..]).map_err(|e| e.to_string())?;
    crate::setup::write_atomic(&root.join(SIGNALS_FILE), &json)
}

pub fn record_signal(
    state: &HubState,
    req: RecordTasteSignalRequest,
) -> Result<TasteSignal, String> {
    let summary = req.summary.trim();
    if summary.is_empty() {
        return Err("Signal summary cannot be empty".to_string());
    }
    let root = state.workspace_root();
    let mut signals = load_signals(&root);
    let signal = TasteSignal {
        id: Uuid::new_v4().to_string(),
        kind: req.kind,
        summary: summary.to_string(),
        path: req.path,
        snippet: req.snippet,
        tags: req.tags,
        created_at: Utc::now(),
    };
    signals.push(signal.clone());
    save_signals(&root, &signals)?;
    Ok(signal)
}

pub fn record_signal_silent(
    state: &HubState,
    kind: TasteSignalKind,
    summary: String,
    path: Option<String>,
    snippet: Option<String>,
    tags: Vec<String>,
) {
    let _ = record_signal(
        state,
        RecordTasteSignalRequest {
            kind,
            summary,
            path,
            snippet,
            tags,
        },
    );
}

pub fn approved_instructions(state: &HubState) -> Vec<String> {
    state
        .list_taste_rules()
        .into_iter()
        .filter(|r| r.status == TasteRuleStatus::Approved)
        .map(|r| {
            let scope_tag = match r.scope {
                TasteRuleScope::Repo => "repo",
                TasteRuleScope::Global => "global",
            };
            format!("[{scope_tag}:{}] {}", r.title, r.instruction)
        })
        .collect()
}

fn render_draft_markdown(rules: &[TasteRule], signals_analyzed: usize) -> String {
    let mut out = String::from("# Pineburst Compiled Taste Rules\n\n");
    out.push_str(&format!(
        "_Generated at {} from {} captured signal(s)._\n\n",
        Utc::now().to_rfc3339(),
        signals_analyzed
    ));
    if rules.is_empty() {
        out.push_str("No taste rules compiled yet.\n");
        return out;
    }
    for r in rules {
        let status = match r.status {
            TasteRuleStatus::Approved => "APPROVED ✓",
            TasteRuleStatus::Pending => "PROPOSED",
            TasteRuleStatus::Dismissed => "DISMISSED",
        };
        out.push_str(&format!("## [{}] {}\n", status, r.title));
        out.push_str(&format!("- **Rule**: {}\n", r.instruction));
        out.push_str(&format!("- **Rationale**: {}\n", r.rationale));
        out.push_str(&format!(
            "- **Evidence**: {} signal(s) · Confidence {:.0}%\n\n",
            r.evidence_count,
            r.confidence * 100.0
        ));
    }
    out
}

struct PatternSpec {
    id: &'static str,
    title: &'static str,
    instruction: &'static str,
    rationale: &'static str,
    keywords: &'static [&'static str],
    do_not_mimic: Option<&'static str>,
    prefer_instead: Option<&'static str>,
}

const KNOWN_PATTERNS: &[PatternSpec] = &[
    PatternSpec {
        id: "taste-no-unwrap",
        title: "Propagate errors instead of unwrap()",
        instruction: "Avoid .unwrap() and .expect() in production code paths; propagate errors with ? or explicit error handling.",
        rationale: "Repeatedly requested in code reviews and manual diff corrections.",
        keywords: &["unwrap", "expect(", "panic!", "?", "에러 전파"],
        do_not_mimic: Some(".unwrap()"),
        prefer_instead: Some("Return Result and propagate with `?`"),
    },
    PatternSpec {
        id: "taste-no-over-abstraction",
        title: "Avoid unnecessary abstraction layers",
        instruction: "Keep implementations direct and flat; do not introduce extra wrapper traits, factories, or indirection layers unless reused in multiple places.",
        rationale: "User consistently prefers simple, readable implementations over premature abstraction.",
        keywords: &[
            "abstraction",
            "over-engineer",
            "overengineer",
            "too complex",
            "keep it simple",
            "추상화",
            "단순하게",
            "과도한",
        ],
        do_not_mimic: None,
        prefer_instead: Some("Inline straightforward functions and concrete structs"),
    },
    PatternSpec {
        id: "taste-minimal-diff",
        title: "Keep diffs surgical and minimal",
        instruction: "Touch only files strictly required by the task; avoid unrelated reformatting or wide blast-radius refactors.",
        rationale: "User rejects bloated diffs and prefers minimal blast radius in races and reviews.",
        keywords: &[
            "minimal diff",
            "blast radius",
            "too many lines",
            "unrelated",
            "smaller diff",
            "최소 변경",
            "변경 범위",
        ],
        do_not_mimic: None,
        prefer_instead: Some("Keep changes tightly scoped to requested files"),
    },
    PatternSpec {
        id: "taste-strict-types",
        title: "Avoid unsafe dynamic typing (any)",
        instruction: "Avoid TypeScript `any` or untyped casts; define explicit interfaces and narrow types.",
        rationale: "Flagged in inline review feedback.",
        keywords: &["no any", "avoid any", "as any", "type safety", "타입"],
        do_not_mimic: Some("as any"),
        prefer_instead: Some("Use explicit TypeScript interfaces or `unknown` with type guards"),
    },
];

pub fn compile_taste_rules(
    state: &HubState,
    min_occurrences: Option<u32>,
) -> Result<TasteCompileReport, String> {
    let root = state.workspace_root();
    let cfg = state.config.read().expect("config lock poisoned").clone();
    let threshold = min_occurrences.unwrap_or(1).max(1);

    let mut signals = load_signals(&root);

    // Also pull recent review comments if not yet mirrored in signals
    if cfg.taste_compiler.auto_extract_from_reviews {
        if let Ok(Ok(review_items)) = state.reviews.read().map(|r| r.clone()) {
            for rev in review_items {
                if !signals
                    .iter()
                    .any(|s| s.kind == TasteSignalKind::ReviewComment && s.summary == rev.comment)
                {
                    signals.push(TasteSignal {
                        id: format!("rev-{}", rev.id),
                        kind: TasteSignalKind::ReviewComment,
                        summary: rev.comment,
                        path: Some(rev.path),
                        snippet: rev.snippet,
                        tags: vec!["review".to_string()],
                        created_at: rev.created_at,
                    });
                }
            }
        }
    }

    let mut existing = state.list_taste_rules();
    let default_status = if cfg.taste_compiler.require_approval_for_new_rules {
        TasteRuleStatus::Pending
    } else {
        TasteRuleStatus::Approved
    };
    let mut newly_proposed: Vec<TasteRule> = Vec::new();
    let now = Utc::now();

    // 1. Match known high-signal engineering taste patterns
    for spec in KNOWN_PATTERNS {
        let matched: Vec<&TasteSignal> = signals
            .iter()
            .filter(|s| {
                let hay = format!(
                    "{} {}",
                    s.summary,
                    s.snippet.as_deref().unwrap_or("")
                )
                .to_ascii_lowercase();
                spec.keywords.iter().any(|kw| hay.contains(kw))
            })
            .collect();

        if matched.len() as u32 >= threshold {
            let confidence = (0.55 + (matched.len() as f32) * 0.12).min(0.98);
            let source_ids: Vec<String> = matched.iter().take(5).map(|s| s.id.clone()).collect();
            if let Some(rule) = existing.iter_mut().find(|r| r.id == spec.id) {
                rule.evidence_count = matched.len() as u32;
                rule.confidence = confidence;
                rule.source_signals = source_ids;
                rule.updated_at = now;
            } else {
                let rule = TasteRule {
                    id: spec.id.to_string(),
                    title: spec.title.to_string(),
                    instruction: spec.instruction.to_string(),
                    rationale: spec.rationale.to_string(),
                    scope: TasteRuleScope::Repo,
                    status: default_status,
                    confidence,
                    evidence_count: matched.len() as u32,
                    source_signals: source_ids,
                    do_not_mimic_pattern: spec.do_not_mimic.map(ToOwned::to_owned),
                    prefer_instead: spec.prefer_instead.map(ToOwned::to_owned),
                    created_at: now,
                    updated_at: now,
                };
                newly_proposed.push(rule.clone());
                existing.push(rule);
            }
        }
    }

    // 2. Compile destructive command rejections into a safety rule
    let destructive_signals: Vec<&TasteSignal> = signals
        .iter()
        .filter(|s| s.kind == TasteSignalKind::DestructiveDenied)
        .collect();
    if destructive_signals.len() as u32 >= threshold {
        let id = "taste-block-destructive";
        let examples: Vec<String> = destructive_signals
            .iter()
            .take(3)
            .map(|s| s.summary.clone())
            .collect();
        let instruction = format!(
            "Never execute destructive shell/git commands without explicit confirmation (recently denied: {}).",
            examples.join("; ")
        );
        if let Some(rule) = existing.iter_mut().find(|r| r.id == id) {
            rule.evidence_count = destructive_signals.len() as u32;
            rule.instruction = instruction;
            rule.updated_at = now;
        } else {
            let rule = TasteRule {
                id: id.to_string(),
                title: "Strict guard on denied destructive commands".to_string(),
                instruction,
                rationale: "Captured from DestructiveConfirmModal rejections.".to_string(),
                scope: TasteRuleScope::Global,
                status: default_status,
                confidence: 0.9,
                evidence_count: destructive_signals.len() as u32,
                source_signals: destructive_signals.iter().map(|s| s.id.clone()).collect(),
                do_not_mimic_pattern: None,
                prefer_instead: Some("Use safe, reversible worktree operations".to_string()),
                created_at: now,
                updated_at: now,
            };
            newly_proposed.push(rule.clone());
            existing.push(rule);
        }
    }

    // 3. Compile Race winner preference signals
    let race_signals: Vec<&TasteSignal> = signals
        .iter()
        .filter(|s| s.kind == TasteSignalKind::RaceSelection)
        .collect();
    if race_signals.len() as u32 >= threshold {
        let id = "taste-race-preference";
        let latest = race_signals.last().map(|s| s.summary.as_str()).unwrap_or("");
        let instruction = format!(
            "Prioritize clean, verified diffs matching prior Best-of-N winner criteria ({latest})."
        );
        if let Some(rule) = existing.iter_mut().find(|r| r.id == id) {
            rule.evidence_count = race_signals.len() as u32;
            rule.instruction = instruction;
            rule.updated_at = now;
        } else {
            let rule = TasteRule {
                id: id.to_string(),
                title: "Learned Best-of-N Race winner criteria".to_string(),
                instruction,
                rationale: "Compiled from user winner selections in parallel agent races."
                    .to_string(),
                scope: TasteRuleScope::Repo,
                status: default_status,
                confidence: 0.78,
                evidence_count: race_signals.len() as u32,
                source_signals: race_signals.iter().map(|s| s.id.clone()).collect(),
                do_not_mimic_pattern: None,
                prefer_instead: None,
                created_at: now,
                updated_at: now,
            };
            newly_proposed.push(rule.clone());
            existing.push(rule);
        }
    }

    existing.sort_by(|a, b| b.updated_at.cmp(&a.updated_at));
    let (repo_path, global_path) = save_all_rules(&root, &cfg, &existing)?;

    let draft_md = render_draft_markdown(&existing, signals.len());
    let draft_path = root.join(DRAFT_MD_FILE);
    let _ = crate::setup::write_atomic(&draft_path, &draft_md);

    state.set_taste_rules(existing.clone());

    Ok(TasteCompileReport {
        signals_analyzed: signals.len(),
        newly_proposed,
        all_rules: existing,
        draft_markdown_path: draft_path.to_string_lossy().to_string(),
        repo_yaml_path: repo_path.to_string_lossy().to_string(),
        global_yaml_path: global_path.map(|p| p.to_string_lossy().to_string()),
    })
}

pub fn decide_taste_rule(
    state: &HubState,
    rule_id: &str,
    req: TasteRuleDecisionRequest,
) -> Result<TasteRule, String> {
    let root = state.workspace_root();
    let mut cfg = state.config.read().expect("config lock poisoned").clone();
    let mut rules = state.list_taste_rules();

    let rule = rules
        .iter_mut()
        .find(|r| r.id == rule_id)
        .ok_or_else(|| format!("Taste rule not found: {rule_id}"))?;

    if let Some(scope) = req.scope {
        rule.scope = scope;
    }
    rule.status = if req.approve {
        TasteRuleStatus::Approved
    } else {
        TasteRuleStatus::Dismissed
    };
    rule.updated_at = Utc::now();
    let updated = rule.clone();

    save_all_rules(&root, &cfg, &rules)?;
    let _ = crate::setup::write_atomic(
        &root.join(DRAFT_MD_FILE),
        &render_draft_markdown(&rules, 0),
    );
    state.set_taste_rules(rules);

    if req.approve && req.add_to_arch_guard.unwrap_or(false) {
        if let Some(ref pat) = updated.do_not_mimic_pattern {
            if !cfg
                .architecture_guard
                .do_not_mimic
                .iter()
                .any(|d| d.pattern == *pat)
            {
                cfg.architecture_guard.do_not_mimic.push(DoNotMimicRule {
                    pattern: pat.clone(),
                    reason: updated.title.clone(),
                    prefer_instead: updated
                        .prefer_instead
                        .clone()
                        .unwrap_or_else(|| updated.instruction.clone()),
                });
                let _ = crate::config::update_workspace_config(state, cfg);
            }
        }
    }

    Ok(updated)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn yaml_roundtrip_and_compile_approve_flow() {
        let tmp = std::env::temp_dir().join(format!("pineburst-taste-{}", Uuid::new_v4()));
        std::fs::create_dir_all(&tmp).unwrap();
        let state = HubState::new_with_registry_opts(
            tmp.clone(),
            0,
            PineburstConfig::default(),
            false,
        );

        record_signal(
            &state,
            RecordTasteSignalRequest {
                kind: TasteSignalKind::ReviewComment,
                summary: "Please avoid unwrap() here and propagate with ?".to_string(),
                path: Some("src/hub.rs".to_string()),
                snippet: Some("val.unwrap()".to_string()),
                tags: vec!["review".to_string()],
            },
        )
        .unwrap();

        let report = compile_taste_rules(&state, Some(1)).unwrap();
        assert_eq!(report.signals_analyzed, 1);
        assert!(report
            .newly_proposed
            .iter()
            .any(|r| r.id == "taste-no-unwrap"));

        let approved = decide_taste_rule(
            &state,
            "taste-no-unwrap",
            TasteRuleDecisionRequest {
                approve: true,
                scope: Some(TasteRuleScope::Repo),
                add_to_arch_guard: Some(true),
            },
        )
        .unwrap();
        assert_eq!(approved.status, TasteRuleStatus::Approved);
        assert!(!approved_instructions(&state).is_empty());

        // Reload from YAML
        let cfg = state.config.read().unwrap().clone();
        let reloaded = load_all_rules(&tmp, &cfg);
        assert!(reloaded
            .iter()
            .any(|r| r.id == "taste-no-unwrap" && r.status == TasteRuleStatus::Approved));

        let _ = std::fs::remove_dir_all(&tmp);
    }
}
