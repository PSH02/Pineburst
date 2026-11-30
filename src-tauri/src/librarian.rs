use std::collections::{BTreeSet, HashMap, HashSet};
use std::path::{Component, Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Arc;

use chrono::{Duration as ChronoDuration, NaiveDate, Utc};
use serde::{Deserialize, Serialize};
use tree_sitter::{Node, Parser};
use uuid::Uuid;

use crate::branch::treesitter::SourceLang;
use crate::models::{
    ArchGuardReport, ArchGuardViolation, ArchitectureGuardConfig, AuditReport, BriefPointer,
    BriefingPackage, CanonicalRule, CatalogEntry, CatalogSnapshot, HubEvent, PineburstConfig,
    ResearchDoc, ResearchStatus, TidyMove, TidyPlan, TrajectoryKind,
};
use crate::state::HubState;

const ALWAYS_IGNORED_DIRS: &[&str] = &[
    ".git",
    "node_modules",
    "target",
    "dist",
    ".pineburst-worktrees",
    ".pineburst-tmp",
    ".pineburst",
];

const MAX_CATALOG_FILE_BYTES: u64 = 1024 * 1024;

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct SaveResearchRequest {
    pub topic: String,
    #[serde(default)]
    pub slug: Option<String>,
    #[serde(default)]
    pub status: Option<ResearchStatus>,
    #[serde(default)]
    pub expires_after_days: Option<u32>,
    #[serde(default)]
    pub related_paths: Vec<String>,
    #[serde(default)]
    pub related_deps: Vec<String>,
    #[serde(default)]
    pub tags: Vec<String>,
    #[serde(default)]
    pub decision: Option<String>,
    #[serde(default)]
    pub findings: Option<String>,
    #[serde(default)]
    pub rejected_options: Option<String>,
    #[serde(default)]
    pub open_risks: Option<String>,
    #[serde(default)]
    pub sources: Vec<String>,
    #[serde(default)]
    pub supersede_existing: Option<bool>,
    #[serde(default)]
    pub update_existing: Option<bool>,
}

fn normalize_slashes(raw: &str) -> String {
    let replaced = raw.replace('\\', "/");
    replaced
        .strip_prefix("./")
        .unwrap_or(&replaced)
        .trim_end_matches('/')
        .to_string()
}

/// Match `text` (normalized relative path) against `pattern` supporting `*`, `**`,
/// and directory-prefix matching when `pattern` has no wildcards.
pub fn glob_match(pattern: &str, text: &str) -> bool {
    let pat = normalize_slashes(pattern.trim());
    let txt = normalize_slashes(text.trim());
    if pat.is_empty() || txt.is_empty() {
        return false;
    }
    if !pat.contains('*') && !pat.contains('?') {
        return txt == pat || txt.starts_with(&format!("{pat}/"));
    }

    let pat_chars: Vec<char> = pat.chars().collect();
    let txt_chars: Vec<char> = txt.chars().collect();
    glob_match_chars(&pat_chars, &txt_chars)
}

fn glob_match_chars(pat: &[char], txt: &[char]) -> bool {
    if pat.is_empty() {
        return txt.is_empty();
    }
    if pat[0] == '*' {
        let is_double = pat.get(1) == Some(&'*');
        let rest_pat = if is_double {
            let mut idx = 2;
            while idx < pat.len() && pat[idx] == '*' {
                idx += 1;
            }
            if idx < pat.len() && pat[idx] == '/' && (txt.is_empty() || !txt.contains(&'/')) {
                // Allow `a/**/b` to match `a/b` directly
                if glob_match_chars(&pat[idx + 1..], txt) {
                    return true;
                }
            }
            &pat[idx..]
        } else {
            &pat[1..]
        };

        if glob_match_chars(rest_pat, txt) {
            return true;
        }
        if !txt.is_empty() && (is_double || txt[0] != '/') {
            return glob_match_chars(pat, &txt[1..]);
        }
        return false;
    }
    if txt.is_empty() {
        return false;
    }
    if pat[0] == '?' && txt[0] != '/' {
        return glob_match_chars(&pat[1..], &txt[1..]);
    }
    if pat[0] == txt[0] {
        return glob_match_chars(&pat[1..], &txt[1..]);
    }
    false
}

/// Classify a normalized relative path against `architecture_guard` rules.
/// Returns `Some("frozen" | "do_not_mimic" | "canonical")` or `None`.
pub fn classify_arch_status(rel_path: &str, guard: &ArchitectureGuardConfig) -> Option<String> {
    if !guard.enabled {
        return None;
    }
    let norm = normalize_slashes(rel_path);
    if guard.frozen_paths.iter().any(|p| glob_match(p, &norm)) {
        return Some("frozen".to_string());
    }
    if guard
        .do_not_mimic
        .iter()
        .any(|d| glob_match(&d.pattern, &norm))
    {
        return Some("do_not_mimic".to_string());
    }
    if guard.canonical.iter().any(|c| glob_match(&c.path, &norm)) {
        return Some("canonical".to_string());
    }
    None
}

fn fnv1a_hex(bytes: &[u8]) -> String {
    let mut hash: u64 = 0xcbf29ce484222325;
    for b in bytes {
        hash ^= u64::from(*b);
        hash = hash.wrapping_mul(0x100000001b3);
    }
    format!("fnv1a:{hash:016x}")
}

fn is_ignored_rel_path(rel_path: &str, ignore_patterns: &[String]) -> bool {
    let norm = normalize_slashes(rel_path);
    if norm.is_empty() {
        return false;
    }
    for comp in Path::new(&norm).components() {
        if let Component::Normal(os) = comp {
            if let Some(name) = os.to_str() {
                if ALWAYS_IGNORED_DIRS.contains(&name) {
                    return true;
                }
                if ignore_patterns.iter().any(|p| p == name) {
                    return true;
                }
            }
        }
    }
    ignore_patterns.iter().any(|pat| glob_match(pat, &norm))
}

fn classify_file_kind(rel_path: &str, cfg: &PineburstConfig) -> String {
    let norm = normalize_slashes(rel_path);
    let lower = norm.to_ascii_lowercase();
    let research_root = normalize_slashes(&cfg.research.root);

    if !research_root.is_empty()
        && (norm.starts_with(&format!("{research_root}/")) || norm == research_root)
        && (lower.ends_with(".md") || lower.ends_with(".mdx"))
    {
        return "research".to_string();
    }

    if lower.ends_with(".md")
        || lower.ends_with(".mdx")
        || lower.ends_with(".rst")
        || lower.ends_with(".txt")
        || cfg
            .librarian
            .doc_roots
            .iter()
            .any(|root| glob_match(root, &norm))
    {
        return "doc".to_string();
    }

    let file_name = Path::new(&lower)
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("");
    if lower.ends_with(".json")
        || lower.ends_with(".toml")
        || lower.ends_with(".yaml")
        || lower.ends_with(".yml")
        || lower.ends_with(".ini")
        || lower.ends_with(".lock")
        || file_name.starts_with(".env")
    {
        return "config".to_string();
    }

    let ext = Path::new(&lower)
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("");
    if matches!(
        ext,
        "rs" | "ts"
            | "tsx"
            | "mts"
            | "cts"
            | "js"
            | "jsx"
            | "mjs"
            | "cjs"
            | "py"
            | "go"
            | "java"
            | "kt"
            | "swift"
            | "c"
            | "cc"
            | "cpp"
            | "h"
            | "hpp"
            | "cs"
            | "rb"
            | "php"
            | "sh"
            | "zsh"
            | "sql"
            | "css"
            | "scss"
            | "html"
            | "vue"
            | "svelte"
    ) {
        return "code".to_string();
    }

    "other".to_string()
}

fn extract_markdown_headers_and_links(content: &str) -> (Vec<String>, Vec<String>) {
    let mut headers = Vec::new();
    let mut links = Vec::new();
    let mut seen_links = HashSet::new();
    let mut in_fence = false;

    for raw_line in content.lines() {
        let trimmed = raw_line.trim();
        if trimmed.starts_with("```") || trimmed.starts_with("~~~") {
            in_fence = !in_fence;
            continue;
        }
        if in_fence {
            continue;
        }

        if trimmed.starts_with("# ") || trimmed.starts_with("## ") || trimmed.starts_with("### ") {
            headers.push(trimmed.to_string());
        }

        // Scan inline markdown links [text](target)
        let bytes = trimmed.as_bytes();
        let mut i = 0;
        while i < bytes.len() {
            if bytes[i] == b'[' {
                if let Some(close_bracket) = trimmed[i + 1..].find(']') {
                    let after_bracket = i + 1 + close_bracket + 1;
                    if trimmed.get(after_bracket..after_bracket + 1) == Some("(") {
                        if let Some(close_paren) = trimmed[after_bracket + 1..].find(')') {
                            let raw_target = &trimmed[after_bracket + 1..after_bracket + 1 + close_paren];
                            let cleaned = raw_target
                                .split_whitespace()
                                .next()
                                .unwrap_or("")
                                .trim_matches(|c| c == '<' || c == '>');
                            let lower = cleaned.to_ascii_lowercase();
                            if !cleaned.is_empty()
                                && !cleaned.starts_with('#')
                                && !lower.starts_with("http://")
                                && !lower.starts_with("https://")
                                && !lower.starts_with("mailto:")
                                && !lower.starts_with("tel:")
                                && !lower.starts_with("data:")
                            {
                                let without_fragment = cleaned
                                    .split('#')
                                    .next()
                                    .unwrap_or("")
                                    .split('?')
                                    .next()
                                    .unwrap_or("")
                                    .trim();
                                if !without_fragment.is_empty()
                                    && seen_links.insert(without_fragment.to_string())
                                {
                                    links.push(without_fragment.to_string());
                                }
                            }
                            i = after_bracket + 1 + close_paren + 1;
                            continue;
                        }
                    }
                }
            }
            i += 1;
        }
    }

    (headers, links)
}

fn collect_ts_symbols_recursive(
    node: Node<'_>,
    source: &[u8],
    out: &mut Vec<String>,
    seen: &mut HashSet<String>,
) {
    let kind = node.kind();
    let extract_name_field = matches!(
        kind,
        "function_item"
            | "struct_item"
            | "enum_item"
            | "trait_item"
            | "type_item"
            | "mod_item"
            | "const_item"
            | "static_item"
            | "macro_definition"
            | "function_declaration"
            | "class_declaration"
            | "interface_declaration"
            | "type_alias_declaration"
            | "enum_declaration"
            | "method_definition"
            | "function_definition"
            | "class_definition"
    );

    if extract_name_field {
        if let Some(name_node) = node.child_by_field_name("name") {
            if let Ok(name) = name_node.utf8_text(source) {
                let s = name.trim().to_string();
                if !s.is_empty() && seen.insert(s.clone()) {
                    out.push(s);
                }
            }
        }
    } else if kind == "variable_declarator" {
        if let (Some(name_node), Some(val_node)) = (
            node.child_by_field_name("name"),
            node.child_by_field_name("value"),
        ) {
            if matches!(val_node.kind(), "arrow_function" | "function_expression") {
                if let Ok(name) = name_node.utf8_text(source) {
                    let s = name.trim().to_string();
                    if !s.is_empty() && seen.insert(s.clone()) {
                        out.push(s);
                    }
                }
            }
        }
    }

    let mut cursor = node.walk();
    for child in node.children(&mut cursor) {
        collect_ts_symbols_recursive(child, source, out, seen);
    }
}

fn extract_code_symbols(rel_path: &str, content: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut seen = HashSet::new();

    if let Some(lang) = SourceLang::from_path(rel_path) {
        let mut parser = Parser::new();
        let ts_lang = match lang {
            SourceLang::Rust => tree_sitter_rust::LANGUAGE.into(),
            SourceLang::TypeScript => tree_sitter_typescript::LANGUAGE_TYPESCRIPT.into(),
            SourceLang::Tsx => tree_sitter_typescript::LANGUAGE_TSX.into(),
            SourceLang::Python => tree_sitter_python::LANGUAGE.into(),
        };
        if parser.set_language(&ts_lang).is_ok() {
            if let Some(tree) = parser.parse(content, None) {
                collect_ts_symbols_recursive(tree.root_node(), content.as_bytes(), &mut out, &mut seen);
                return out;
            }
        }
    }

    // Fallback keyword extractor for Go / other code files
    for line in content.lines() {
        let trimmed = line.trim();
        for prefix in ["func ", "type ", "class ", "def ", "fn "] {
            if let Some(rest) = trimmed.strip_prefix(prefix) {
                let ident: String = rest
                    .trim_start()
                    .chars()
                    .take_while(|c| c.is_alphanumeric() || *c == '_')
                    .collect();
                if !ident.is_empty() && seen.insert(ident.clone()) {
                    out.push(ident);
                }
            }
        }
    }
    out
}

fn build_single_entry(
    rel_path: &str,
    abs_path: &Path,
    cfg: &PineburstConfig,
    existing: Option<&CatalogEntry>,
) -> Option<CatalogEntry> {
    let meta = std::fs::metadata(abs_path).ok()?;
    if !meta.is_file() || meta.len() > MAX_CATALOG_FILE_BYTES {
        return None;
    }
    let bytes = std::fs::read(abs_path).ok()?;
    if bytes.contains(&0) {
        return None;
    }
    let content = String::from_utf8(bytes.clone()).ok()?;
    let hash = fnv1a_hex(&bytes);
    let kind = classify_file_kind(rel_path, cfg);
    let arch_status = classify_arch_status(rel_path, &cfg.architecture_guard);

    if let Some(prev) = existing {
        if prev.hash == hash && prev.kind == kind {
            let mut reused = prev.clone();
            reused.arch_status = arch_status;
            return Some(reused);
        }
    }

    let line_count = content.lines().count() as u32;
    let (headers, links) = if kind == "doc" || kind == "research" {
        extract_markdown_headers_and_links(&content)
    } else {
        (Vec::new(), Vec::new())
    };
    let symbols = if kind == "code" {
        extract_code_symbols(rel_path, &content)
    } else {
        Vec::new()
    };

    Some(CatalogEntry {
        path: rel_path.to_string(),
        kind,
        hash,
        line_count,
        headers,
        links,
        symbols,
        arch_status,
        updated_at: Utc::now(),
    })
}

fn collect_top_dirs(workspace_root: &Path, ignore_patterns: &[String]) -> Vec<String> {
    let mut dirs = BTreeSet::new();
    if let Ok(rd) = std::fs::read_dir(workspace_root) {
        for item in rd.flatten() {
            let path = item.path();
            if path.is_dir() {
                if let Some(name) = path.file_name().and_then(|s| s.to_str()) {
                    if !is_ignored_rel_path(name, ignore_patterns) {
                        dirs.insert(name.to_string());
                    }
                }
            }
        }
    }
    dirs.into_iter().collect()
}

fn walk_workspace_files(
    workspace_root: &Path,
    dir: &Path,
    ignore_patterns: &[String],
    out: &mut Vec<(String, PathBuf)>,
) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    let mut items: Vec<PathBuf> = entries.flatten().map(|e| e.path()).collect();
    items.sort();
    for path in items {
        let Ok(rel) = path.strip_prefix(workspace_root) else {
            continue;
        };
        let rel_str = normalize_slashes(&rel.to_string_lossy());
        if is_ignored_rel_path(&rel_str, ignore_patterns) {
            continue;
        }
        if path.is_dir() {
            walk_workspace_files(workspace_root, &path, ignore_patterns, out);
        } else if path.is_file() {
            out.push((rel_str, path));
        }
    }
}

fn persist_catalog_cache(workspace_root: &Path, snapshot: &CatalogSnapshot, force: bool) {
    let pineburst_dir = workspace_root.join(".pineburst");
    if !force && !pineburst_dir.exists() {
        return;
    }
    let cache_dir = pineburst_dir.join("cache");
    if std::fs::create_dir_all(&cache_dir).is_err() {
        return;
    }
    if let Ok(json) = serde_json::to_string_pretty(snapshot) {
        let _ = std::fs::write(cache_dir.join("index.json"), json);
    }
}

/// Incrementally build/update the workspace catalog, store in `state.catalog`,
/// persist `.pineburst/cache/index.json`, and emit `HubEvent::CatalogUpdated`.
pub fn build_catalog(state: &HubState) -> CatalogSnapshot {
    let ws = state.workspace_root();
    if crate::config::is_unsafe_workspace_root(&ws) {
        return CatalogSnapshot {
            workspace_root: ws.to_string_lossy().to_string(),
            updated_at: Utc::now(),
            total_files: 0,
            entries: Vec::new(),
            top_dirs: Vec::new(),
        };
    }
    let cfg = state.config.read().expect("config lock poisoned").clone();
    let prev_map: HashMap<String, CatalogEntry> = {
        let guard = state.catalog.read().expect("catalog lock poisoned");
        guard
            .as_ref()
            .map(|snap| {
                snap.entries
                    .iter()
                    .map(|e| (e.path.clone(), e.clone()))
                    .collect()
            })
            .unwrap_or_default()
    };

    let mut files = Vec::new();
    walk_workspace_files(&ws, &ws, &cfg.librarian.ignore_patterns, &mut files);

    let mut entries = Vec::new();
    for (rel_path, abs_path) in files {
        if let Some(entry) = build_single_entry(&rel_path, &abs_path, &cfg, prev_map.get(&rel_path)) {
            entries.push(entry);
        }
    }
    entries.sort_by(|a, b| a.path.cmp(&b.path));

    let top_dirs = collect_top_dirs(&ws, &cfg.librarian.ignore_patterns);
    let snapshot = CatalogSnapshot {
        workspace_root: ws.to_string_lossy().to_string(),
        updated_at: Utc::now(),
        total_files: entries.len(),
        entries,
        top_dirs,
    };

    *state.catalog.write().expect("catalog lock poisoned") = Some(snapshot.clone());
    persist_catalog_cache(&ws, &snapshot, true);
    state.emit(HubEvent::CatalogUpdated(snapshot.clone()));
    snapshot
}

/// Refresh or remove a single file entry in `state.catalog`.
pub fn refresh_catalog_entry(state: &HubState, raw_path: &str) -> Option<CatalogEntry> {
    let ws = state.workspace_root();
    let cfg = state.config.read().expect("config lock poisoned").clone();
    let rel_path = normalize_slashes(&state.normalize_path(raw_path));
    let abs_path = ws.join(&rel_path);

    let has_catalog = state
        .catalog
        .read()
        .expect("catalog lock poisoned")
        .is_some();
    if !has_catalog {
        let snap = build_catalog(state);
        return snap.entries.into_iter().find(|e| e.path == rel_path);
    }

    let ignored = is_ignored_rel_path(&rel_path, &cfg.librarian.ignore_patterns);
    let existing = {
        let guard = state.catalog.read().expect("catalog lock poisoned");
        guard
            .as_ref()
            .and_then(|snap| snap.entries.iter().find(|e| e.path == rel_path).cloned())
    };

    let updated_entry = if ignored || !abs_path.is_file() {
        None
    } else {
        build_single_entry(&rel_path, &abs_path, &cfg, existing.as_ref())
    };

    let snapshot = {
        let mut guard = state.catalog.write().expect("catalog lock poisoned");
        let mut snap = guard.take()?;

        snap.entries.retain(|e| e.path != rel_path);
        if let Some(ref entry) = updated_entry {
            snap.entries.push(entry.clone());
            snap.entries.sort_by(|a, b| a.path.cmp(&b.path));
        }
        snap.total_files = snap.entries.len();
        snap.top_dirs = collect_top_dirs(&ws, &cfg.librarian.ignore_patterns);
        snap.updated_at = Utc::now();
        *guard = Some(snap.clone());
        snap
    };

    persist_catalog_cache(&ws, &snapshot, false);
    state.emit(HubEvent::CatalogUpdated(snapshot));
    updated_entry
}

// ---------------------------------------------------------------------------
// Research Pipeline
// ---------------------------------------------------------------------------

fn slugify(raw: &str) -> String {
    let mut out = String::new();
    let mut prev_dash = false;
    for ch in raw.trim().to_ascii_lowercase().chars() {
        if ch.is_ascii_alphanumeric() {
            out.push(ch);
            prev_dash = false;
        } else if !prev_dash && !out.is_empty() {
            out.push('-');
            prev_dash = true;
        }
    }
    out.trim_matches('-').to_string()
}

fn unquote_yaml_scalar(raw: &str) -> String {
    let t = raw.trim();
    if (t.starts_with('"') && t.ends_with('"') && t.len() >= 2)
        || (t.starts_with('\'') && t.ends_with('\'') && t.len() >= 2)
    {
        t[1..t.len() - 1].to_string()
    } else {
        t.to_string()
    }
}

fn parse_inline_yaml_list(raw: &str) -> Vec<String> {
    let inner = raw.trim().trim_start_matches('[').trim_end_matches(']');
    inner
        .split(',')
        .map(unquote_yaml_scalar)
        .filter(|s| !s.is_empty())
        .collect()
}

fn parse_research_status(raw: &str) -> ResearchStatus {
    match raw.trim().to_ascii_lowercase().as_str() {
        "draft" => ResearchStatus::Draft,
        "superseded" => ResearchStatus::Superseded,
        "archived" => ResearchStatus::Archived,
        _ => ResearchStatus::Active,
    }
}

fn research_status_str(status: ResearchStatus) -> &'static str {
    match status {
        ResearchStatus::Draft => "draft",
        ResearchStatus::Active => "active",
        ResearchStatus::Superseded => "superseded",
        ResearchStatus::Archived => "archived",
    }
}

fn load_workspace_deps(workspace_root: &Path) -> (bool, HashMap<String, String>) {
    let mut has_manifest = false;
    let mut deps = HashMap::new();

    // Check Cargo.toml at root and src-tauri/Cargo.toml
    for rel in ["Cargo.toml", "src-tauri/Cargo.toml"] {
        let cargo_path = workspace_root.join(rel);
        if let Ok(content) = std::fs::read_to_string(&cargo_path) {
            has_manifest = true;
            parse_cargo_toml_deps(&content, &mut deps);
        }
    }

    // Check package.json
    let pkg_path = workspace_root.join("package.json");
    if let Ok(content) = std::fs::read_to_string(&pkg_path) {
        has_manifest = true;
        if let Ok(val) = serde_json::from_str::<serde_json::Value>(&content) {
            for section in ["dependencies", "devDependencies", "peerDependencies"] {
                if let Some(obj) = val.get(section).and_then(|v| v.as_object()) {
                    for (k, v) in obj {
                        if let Some(ver) = v.as_str() {
                            deps.insert(k.clone(), ver.to_string());
                        }
                    }
                }
            }
        }
    }

    (has_manifest, deps)
}

fn parse_cargo_toml_deps(content: &str, out: &mut HashMap<String, String>) {
    let mut in_deps_section = false;
    for raw_line in content.lines() {
        let line = raw_line.split('#').next().unwrap_or("").trim();
        if line.is_empty() {
            continue;
        }
        if line.starts_with('[') && line.ends_with(']') {
            let sec = line[1..line.len() - 1].trim();
            in_deps_section = matches!(
                sec,
                "dependencies" | "dev-dependencies" | "build-dependencies" | "workspace.dependencies"
            );
            continue;
        }
        if !in_deps_section {
            continue;
        }
        let Some((lhs, rhs)) = line.split_once('=') else {
            continue;
        };
        let dep_name = lhs.trim().trim_matches('"').to_string();
        let val = rhs.trim();
        if val.starts_with('"') {
            let ver = unquote_yaml_scalar(val);
            if !ver.is_empty() {
                out.insert(dep_name, ver);
            }
        } else if val.starts_with('{') {
            if let Some(pos) = val.find("version") {
                let after = &val[pos + "version".len()..];
                if let Some((_, ver_part)) = after.split_once('=') {
                    let quoted = ver_part.trim();
                    if let Some(stripped) = quoted.strip_prefix('"') {
                        if let Some(end_q) = stripped.find('"') {
                            out.insert(dep_name, stripped[..end_q].to_string());
                        }
                    }
                }
            }
        }
    }
}

fn normalize_semver_spec(raw: &str) -> String {
    raw.trim()
        .trim_start_matches(|c: char| matches!(c, '^' | '~' | '=' | '>' | '<' | 'v' | ' '))
        .to_string()
}

fn dep_version_matches(expected: &str, actual: &str) -> bool {
    let exp = normalize_semver_spec(expected);
    let act = normalize_semver_spec(actual);
    if exp.is_empty() || exp == "*" {
        return true;
    }
    act == exp || act.starts_with(&format!("{exp}."))
}

fn check_research_staleness(
    workspace_root: &Path,
    researched_at: &str,
    expires_after_days: u32,
    related_deps: &[String],
    config: &PineburstConfig,
) -> (bool, Option<String>) {
    let mut reasons = Vec::new();

    if let Ok(date) = NaiveDate::parse_from_str(researched_at.trim(), "%Y-%m-%d") {
        let today = Utc::now().date_naive();
        let expiry_date = date + ChronoDuration::days(i64::from(expires_after_days));
        if today > expiry_date {
            reasons.push(format!(
                "expired after {expires_after_days} days (researched_at={researched_at})"
            ));
        }
    }

    if config.research.check_related_deps_staleness && !related_deps.is_empty() {
        let (has_manifest, deps) = load_workspace_deps(workspace_root);
        if has_manifest {
            for dep_spec in related_deps {
                let trimmed = dep_spec.trim();
                if let Some(at_idx) = trimmed.rfind('@').filter(|&idx| idx > 0) {
                    let name = &trimmed[..at_idx];
                    let expected_ver = &trimmed[at_idx + 1..];
                    match deps.get(name) {
                        Some(actual_ver) => {
                            if !dep_version_matches(expected_ver, actual_ver) {
                                reasons.push(format!(
                                    "dependency `{name}` version changed (doc={expected_ver}, manifest={actual_ver})"
                                ));
                            }
                        }
                        None => {
                            reasons.push(format!("dependency `{name}` missing from manifest"));
                        }
                    }
                } else if !trimmed.is_empty() && !deps.contains_key(trimmed) {
                    reasons.push(format!("dependency `{trimmed}` missing from manifest"));
                }
            }
        }
    }

    if reasons.is_empty() {
        (false, None)
    } else {
        (true, Some(reasons.join("; ")))
    }
}

fn extract_section_text(body: &str, heading: &str) -> Option<String> {
    let target = format!("## {heading}");
    let mut capturing = false;
    let mut lines = Vec::new();
    for line in body.lines() {
        let t = line.trim();
        if t.eq_ignore_ascii_case(&target) {
            capturing = true;
            continue;
        }
        if capturing && t.starts_with("## ") {
            break;
        }
        if capturing {
            lines.push(line);
        }
    }
    let joined = lines.join("\n").trim().to_string();
    if joined.is_empty() {
        None
    } else {
        Some(joined)
    }
}

/// Parse a research markdown file (YAML-like frontmatter + 4 standard sections)
/// and evaluate automatic `[STALE]` status.
pub fn parse_research_file(
    workspace_root: &Path,
    abs_path: &Path,
    config: &PineburstConfig,
) -> Result<ResearchDoc, String> {
    let raw = std::fs::read_to_string(abs_path)
        .map_err(|e| format!("failed to read research file {}: {e}", abs_path.display()))?;

    let rel_path = abs_path
        .strip_prefix(workspace_root)
        .map(|p| normalize_slashes(&p.to_string_lossy()))
        .unwrap_or_else(|_| normalize_slashes(&abs_path.to_string_lossy()));

    let file_stem = abs_path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("research");
    let derived_slug = if file_stem.len() > 11
        && file_stem.as_bytes()[4] == b'-'
        && file_stem.as_bytes()[7] == b'-'
        && file_stem.as_bytes()[10] == b'-'
    {
        file_stem[11..].to_string()
    } else {
        file_stem.to_string()
    };

    let mut topic = derived_slug.replace('-', " ");
    let mut status = ResearchStatus::Active;
    let mut researched_at = String::new();
    let mut expires_after_days = config.research.default_expires_after_days;
    let mut related_paths = Vec::new();
    let mut related_deps = Vec::new();
    let mut tags = Vec::new();
    let mut decision: Option<String> = None;
    let mut superseded_by: Option<String> = None;
    let mut sources = Vec::new();

    let mut body = raw.as_str();
    let trimmed_start = raw.trim_start();
    if let Some(after_open) = trimmed_start.strip_prefix("---") {
        let after_open = after_open.trim_start_matches(['\r', '\n']);
        if let Some(end_idx) = after_open.find("\n---") {
            let fm = &after_open[..end_idx];
            body = after_open[end_idx + 4..].trim_start_matches(['\r', '\n']);

            let mut current_list_key: Option<String> = None;
            for line in fm.lines() {
                let t = line.trim();
                if t.is_empty() || t.starts_with('#') {
                    continue;
                }
                if let Some(item) = t.strip_prefix("- ") {
                    let val = unquote_yaml_scalar(item);
                    if !val.is_empty() {
                        match current_list_key.as_deref() {
                            Some("related_paths") => related_paths.push(normalize_slashes(&val)),
                            Some("related_deps") => related_deps.push(val),
                            Some("tags") => tags.push(val),
                            Some("sources") => sources.push(val),
                            _ => {}
                        }
                    }
                    continue;
                }

                let Some((k, v)) = t.split_once(':') else {
                    current_list_key = None;
                    continue;
                };
                let key = k.trim();
                let val_raw = v.trim();
                if val_raw.is_empty() {
                    current_list_key = Some(key.to_string());
                    continue;
                }
                current_list_key = None;

                match key {
                    "topic" => topic = unquote_yaml_scalar(val_raw),
                    "status" => status = parse_research_status(&unquote_yaml_scalar(val_raw)),
                    "researched_at" => researched_at = unquote_yaml_scalar(val_raw),
                    "expires_after_days" => {
                        if let Ok(days) = unquote_yaml_scalar(val_raw).parse::<u32>() {
                            expires_after_days = days;
                        }
                    }
                    "related_paths" => {
                        related_paths = parse_inline_yaml_list(val_raw)
                            .into_iter()
                            .map(|p| normalize_slashes(&p))
                            .collect();
                    }
                    "related_deps" => related_deps = parse_inline_yaml_list(val_raw),
                    "tags" => tags = parse_inline_yaml_list(val_raw),
                    "sources" => sources = parse_inline_yaml_list(val_raw),
                    "decision" => {
                        let d = unquote_yaml_scalar(val_raw);
                        if !d.is_empty() && d != "null" && d != "~" {
                            decision = Some(d);
                        }
                    }
                    "superseded_by" => {
                        let s = unquote_yaml_scalar(val_raw);
                        if !s.is_empty() && s != "null" && s != "~" {
                            superseded_by = Some(normalize_slashes(&s));
                        }
                    }
                    _ => {}
                }
            }
        }
    }

    if decision.is_none() {
        decision = extract_section_text(body, "Decision")
            .and_then(|s| s.lines().next().map(|l| l.trim().to_string()))
            .filter(|s| !s.is_empty());
    }

    let (is_stale, stale_reason) = check_research_staleness(
        workspace_root,
        &researched_at,
        expires_after_days,
        &related_deps,
        config,
    );

    let findings_preview = extract_section_text(body, "Findings");
    let base_summary = decision
        .clone()
        .or(findings_preview)
        .map(|s| s.chars().take(240).collect::<String>());
    let summary = match (is_stale, base_summary, &stale_reason) {
        (true, Some(sum), Some(reason)) => Some(format!("[STALE: {reason}] {sum}")),
        (true, None, Some(reason)) => Some(format!("[STALE: {reason}]")),
        (_, sum, _) => sum,
    };

    Ok(ResearchDoc {
        path: rel_path,
        slug: derived_slug,
        topic,
        status,
        researched_at,
        expires_after_days,
        related_paths,
        related_deps,
        tags,
        decision,
        superseded_by,
        sources,
        is_stale,
        stale_reason,
        summary,
        content: raw,
    })
}

fn collect_md_files(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(rd) = std::fs::read_dir(dir) else {
        return;
    };
    let mut items: Vec<PathBuf> = rd.flatten().map(|e| e.path()).collect();
    items.sort();
    for p in items {
        if p.is_dir() {
            collect_md_files(&p, out);
        } else if p
            .extension()
            .and_then(|e| e.to_str())
            .is_some_and(|e| e.eq_ignore_ascii_case("md"))
        {
            out.push(p);
        }
    }
}

/// List research docs under `<workspace>/<research.root>`.
pub fn list_research_docs(state: &HubState, include_inactive: bool) -> Vec<ResearchDoc> {
    let ws = state.workspace_root();
    let cfg = state.config.read().expect("config lock poisoned").clone();
    let root = ws.join(normalize_slashes(&cfg.research.root));
    if !root.exists() {
        return Vec::new();
    }

    let mut files = Vec::new();
    collect_md_files(&root, &mut files);

    let mut docs = Vec::new();
    for file in files {
        if let Ok(doc) = parse_research_file(&ws, &file, &cfg) {
            if include_inactive || doc.status == ResearchStatus::Active {
                docs.push(doc);
            }
        }
    }

    docs.sort_by(|a, b| {
        b.researched_at
            .cmp(&a.researched_at)
            .then_with(|| a.path.cmp(&b.path))
    });
    docs
}

fn format_yaml_list(key: &str, items: &[String]) -> String {
    if items.is_empty() {
        return format!("{key}: []\n");
    }
    let mut out = format!("{key}:\n");
    for item in items {
        let escaped = item.replace('"', "\\\"");
        out.push_str(&format!("  - \"{escaped}\"\n"));
    }
    out
}

fn render_research_markdown(
    topic: &str,
    status: ResearchStatus,
    researched_at: &str,
    expires_after_days: u32,
    related_paths: &[String],
    related_deps: &[String],
    tags: &[String],
    decision: Option<&str>,
    superseded_by: Option<&str>,
    sources: &[String],
    findings: &str,
    rejected_options: &str,
    open_risks: &str,
) -> String {
    let mut out = String::new();
    out.push_str("---\n");
    out.push_str(&format!("topic: \"{}\"\n", topic.replace('"', "\\\"")));
    out.push_str(&format!("status: {}\n", research_status_str(status)));
    out.push_str(&format!("researched_at: {researched_at}\n"));
    out.push_str(&format!("expires_after_days: {expires_after_days}\n"));
    out.push_str(&format_yaml_list("related_paths", related_paths));
    out.push_str(&format_yaml_list("related_deps", related_deps));
    out.push_str(&format_yaml_list("tags", tags));
    match decision.map(str::trim).filter(|s| !s.is_empty()) {
        Some(d) => out.push_str(&format!("decision: \"{}\"\n", d.replace('"', "\\\""))),
        None => out.push_str("decision: null\n"),
    }
    match superseded_by.map(str::trim).filter(|s| !s.is_empty()) {
        Some(s) => out.push_str(&format!("superseded_by: \"{}\"\n", s.replace('"', "\\\""))),
        None => out.push_str("superseded_by: null\n"),
    }
    out.push_str(&format_yaml_list("sources", sources));
    out.push_str("---\n\n");

    out.push_str("## Decision\n");
    out.push_str(decision.unwrap_or("Pending decision."));
    out.push_str("\n\n## Findings\n");
    out.push_str(if findings.trim().is_empty() {
        "- (none recorded)"
    } else {
        findings.trim()
    });
    out.push_str("\n\n## Rejected Options\n");
    out.push_str(if rejected_options.trim().is_empty() {
        "- (none recorded)"
    } else {
        rejected_options.trim()
    });
    out.push_str("\n\n## Open Risks\n");
    out.push_str(if open_risks.trim().is_empty() {
        "- (none recorded)"
    } else {
        open_risks.trim()
    });
    out.push('\n');
    out
}

fn mark_doc_superseded(abs_path: &Path, new_rel_path: &str) -> Result<(), String> {
    let content = std::fs::read_to_string(abs_path)
        .map_err(|e| format!("failed to read old research doc {}: {e}", abs_path.display()))?;
    let mut lines: Vec<String> = Vec::new();
    let mut in_fm = false;
    let mut fm_done = false;
    let mut saw_status = false;
    let mut saw_superseded_by = false;

    for (idx, line) in content.lines().enumerate() {
        if idx == 0 && line.trim() == "---" {
            in_fm = true;
            lines.push(line.to_string());
            continue;
        }
        if in_fm && !fm_done && line.trim() == "---" {
            if !saw_status {
                lines.push("status: superseded".to_string());
            }
            if !saw_superseded_by {
                lines.push(format!("superseded_by: \"{new_rel_path}\""));
            }
            fm_done = true;
            in_fm = false;
            lines.push(line.to_string());
            continue;
        }
        if in_fm {
            if line.trim_start().starts_with("status:") {
                lines.push("status: superseded".to_string());
                saw_status = true;
                continue;
            }
            if line.trim_start().starts_with("superseded_by:") {
                lines.push(format!("superseded_by: \"{new_rel_path}\""));
                saw_superseded_by = true;
                continue;
            }
        }
        lines.push(line.to_string());
    }

    let mut updated = lines.join("\n");
    if content.ends_with('\n') {
        updated.push('\n');
    }
    std::fs::write(abs_path, updated)
        .map_err(|e| format!("failed to update superseded doc {}: {e}", abs_path.display()))
}

/// Persist a structured research doc under `<workspace>/<research.root>/YYYY-MM-DD-<slug>.md`,
/// handling duplicate/similar active docs via update or supersede + `research_updated` Board card.
pub fn save_research_doc(state: &HubState, req: SaveResearchRequest) -> Result<ResearchDoc, String> {
    let topic = req.topic.trim();
    if topic.is_empty() {
        return Err("research topic must not be empty".to_string());
    }
    let cfg = state.config.read().expect("config lock poisoned").clone();
    let ws = state.workspace_root();
    let research_root = ws.join(normalize_slashes(&cfg.research.root));
    std::fs::create_dir_all(&research_root)
        .map_err(|e| format!("failed to create research root {}: {e}", research_root.display()))?;

    let slug = req
        .slug
        .as_deref()
        .map(slugify)
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| slugify(topic));
    if slug.is_empty() {
        return Err("unable to derive valid slug from topic".to_string());
    }

    let today_str = Utc::now().format("%Y-%m-%d").to_string();
    let expires_after_days = req
        .expires_after_days
        .unwrap_or(cfg.research.default_expires_after_days);
    let status = req.status.unwrap_or(ResearchStatus::Active);
    let related_paths: Vec<String> = req
        .related_paths
        .iter()
        .map(|p| normalize_slashes(p))
        .filter(|p| !p.is_empty())
        .collect();

    let existing_active: Vec<ResearchDoc> = list_research_docs(state, false)
        .into_iter()
        .filter(|doc| {
            doc.slug.eq_ignore_ascii_case(&slug) || doc.topic.eq_ignore_ascii_case(topic)
        })
        .collect();

    let update_in_place = req.update_existing.unwrap_or(false) && !existing_active.is_empty();
    let mut action = "created";
    let mut superseded_paths: Vec<String> = Vec::new();

    let target_abs = if update_in_place {
        action = "updated";
        ws.join(&existing_active[0].path)
    } else {
        let mut candidate = research_root.join(format!("{today_str}-{slug}.md"));
        if candidate.exists() && req.supersede_existing.unwrap_or(true) {
            for n in 2..=99 {
                let alt = research_root.join(format!("{today_str}-{slug}-v{n}.md"));
                if !alt.exists() {
                    candidate = alt;
                    break;
                }
            }
        }
        candidate
    };

    let target_rel = normalize_slashes(
        &target_abs
            .strip_prefix(&ws)
            .map(|p| p.to_string_lossy().to_string())
            .unwrap_or_else(|_| target_abs.to_string_lossy().to_string()),
    );

    if !update_in_place && !existing_active.is_empty() && req.supersede_existing.unwrap_or(true) {
        action = "superseded";
        for old in &existing_active {
            let old_abs = ws.join(&old.path);
            if old_abs != target_abs && old_abs.exists() {
                mark_doc_superseded(&old_abs, &target_rel)?;
                let _ = refresh_catalog_entry(state, &old.path);
                superseded_paths.push(old.path.clone());
            }
        }
    }

    let markdown = render_research_markdown(
        topic,
        status,
        &today_str,
        expires_after_days,
        &related_paths,
        &req.related_deps,
        &req.tags,
        req.decision.as_deref(),
        None,
        &req.sources,
        req.findings.as_deref().unwrap_or(""),
        req.rejected_options.as_deref().unwrap_or(""),
        req.open_risks.as_deref().unwrap_or(""),
    );

    std::fs::write(&target_abs, markdown)
        .map_err(|e| format!("failed to write research doc {}: {e}", target_abs.display()))?;

    let doc = parse_research_file(&ws, &target_abs, &cfg)?;
    let _ = refresh_catalog_entry(state, &doc.path);

    let worker_id = if cfg.librarian.worker_id.trim().is_empty() {
        "librarian"
    } else {
        cfg.librarian.worker_id.as_str()
    };
    let summary_msg = if superseded_paths.is_empty() {
        format!("Research doc {action}: `{}` ({})", doc.path, doc.topic)
    } else {
        format!(
            "Research doc saved: `{}` ({}) — superseded {}",
            doc.path,
            doc.topic,
            superseded_paths.join(", ")
        )
    };
    state.post_board_message_with_meta(
        worker_id,
        None,
        summary_msg,
        Some(doc.path.clone()),
        Some(serde_json::json!({
            "kind": "research_updated",
            "action": action,
            "path": doc.path,
            "topic": doc.topic,
            "status": research_status_str(doc.status),
            "superseded": superseded_paths,
        })),
    );

    Ok(doc)
}

// ---------------------------------------------------------------------------
// Task-Scoped Context Briefing
// ---------------------------------------------------------------------------

fn tokenize_query(task: &str) -> Vec<String> {
    const STOP: &[&str] = &[
        "the", "and", "for", "with", "that", "this", "from", "into", "onto", "your", "when",
        "what", "where", "which", "have", "has", "will", "can", "should", "need", "make", "add",
        "fix", "update", "implement", "create", "check", "use", "using",
    ];
    let mut seen = HashSet::new();
    let mut tokens = Vec::new();
    for part in task.split(|c: char| !c.is_alphanumeric() && c != '_') {
        let lower = part.trim().to_ascii_lowercase();
        if lower.len() >= 2 && !STOP.contains(&lower.as_str()) && seen.insert(lower.clone()) {
            tokens.push(lower);
        }
    }
    tokens
}

fn score_entry(
    entry: &CatalogEntry,
    keywords: &[String],
    focus_norm: &[String],
    active_paths: &HashSet<String>,
) -> (i32, Vec<String>) {
    let mut score = 0;
    let mut reasons = Vec::new();
    let path_lower = entry.path.to_ascii_lowercase();

    if focus_norm
        .iter()
        .any(|fp| entry.path == *fp || entry.path.starts_with(&format!("{fp}/")))
    {
        score += 60;
        reasons.push("focus_path".to_string());
    }

    if active_paths.contains(&entry.path) {
        score += 12;
        reasons.push("active_agent_context".to_string());
    }

    let mut kw_hits = 0;
    for kw in keywords {
        if path_lower.contains(kw) {
            score += 25;
            kw_hits += 1;
        }
        if entry
            .symbols
            .iter()
            .any(|s| s.to_ascii_lowercase().contains(kw))
        {
            score += 15;
            kw_hits += 1;
        }
        if entry
            .headers
            .iter()
            .any(|h| h.to_ascii_lowercase().contains(kw))
        {
            score += 10;
            kw_hits += 1;
        }
    }
    if kw_hits > 0 {
        reasons.push(format!("{kw_hits} keyword match(es)"));
    }

    if entry.arch_status.as_deref() == Some("canonical") {
        score += 5;
        reasons.push("canonical".to_string());
    }
    if entry.kind == "code" {
        score += 4;
    } else if entry.kind == "config" {
        score += 2;
    }

    (score, reasons)
}

fn extract_doc_excerpt(abs_path: &Path, keywords: &[String], summarize: bool) -> (Option<String>, String) {
    let Ok(content) = std::fs::read_to_string(abs_path) else {
        return (None, String::new());
    };
    let lines: Vec<&str> = content.lines().collect();
    if lines.is_empty() {
        return (None, String::new());
    }

    let mut best_header: Option<String> = None;
    let mut best_idx = 0usize;
    let mut best_score = -1i32;

    for (idx, line) in lines.iter().enumerate() {
        let t = line.trim();
        if t.starts_with("# ") || t.starts_with("## ") || t.starts_with("### ") {
            let lower = t.to_ascii_lowercase();
            let hits = keywords.iter().filter(|k| lower.contains(k.as_str())).count() as i32;
            if hits > best_score {
                best_score = hits;
                best_header = Some(t.to_string());
                best_idx = idx;
            }
        }
    }

    let max_lines = if summarize { 12 } else { 28 };
    let slice_end = (best_idx + max_lines).min(lines.len());
    let excerpt = lines[best_idx..slice_end].join("\n");
    let max_chars = if summarize { 480 } else { 1100 };
    let truncated: String = excerpt.chars().take(max_chars).collect();
    (best_header, truncated)
}

fn find_matching_rule_refs(
    path: &str,
    guard: &ArchitectureGuardConfig,
    legacy_warnings: &mut Vec<String>,
    canonical_refs: &mut Vec<CanonicalRule>,
) {
    let norm = normalize_slashes(path);
    for rule in &guard.do_not_mimic {
        if glob_match(&rule.pattern, &norm) {
            let warn = format!(
                "[DO NOT MIMIC — LEGACY] `{}` matches `{}`: {}. Prefer `{}` instead.",
                norm, rule.pattern, rule.reason, rule.prefer_instead
            );
            if !legacy_warnings.contains(&warn) {
                legacy_warnings.push(warn);
            }
            if !canonical_refs.iter().any(|c| c.path == rule.prefer_instead) {
                if let Some(canon) = guard
                    .canonical
                    .iter()
                    .find(|c| c.path == rule.prefer_instead)
                {
                    canonical_refs.push(canon.clone());
                } else {
                    canonical_refs.push(CanonicalRule {
                        topic: rule.pattern.clone(),
                        path: rule.prefer_instead.clone(),
                        note: Some(rule.reason.clone()),
                    });
                }
            }
        }
    }

    for frozen in &guard.frozen_paths {
        if glob_match(frozen, &norm) {
            let warn = format!(
                "[DO NOT MIMIC — LEGACY] `{}` is a frozen path (`{}`). Avoid expanding or copying this implementation.",
                norm, frozen
            );
            if !legacy_warnings.contains(&warn) {
                legacy_warnings.push(warn);
            }
            for canon in &guard.canonical {
                if !canonical_refs.iter().any(|c| c.path == canon.path) {
                    canonical_refs.push(canon.clone());
                }
            }
        }
    }
}

/// Build a 5-component task-scoped `BriefingPackage` within `max_tokens` budget,
/// preserving `excluded_candidates`, `top_dirs`, `legacy_warnings`, `canonical_refs`,
/// and posting a `briefing_issued` Board card.
pub async fn build_briefing(
    state: Arc<HubState>,
    task: &str,
    focus_paths: &[String],
    max_tokens: Option<u32>,
    summarize: bool,
) -> BriefingPackage {
    let cfg = state.config.read().expect("config lock poisoned").clone();
    let budget = max_tokens
        .unwrap_or(cfg.librarian.default_brief_max_tokens)
        .max(256);

    let catalog = {
        let existing = state.catalog.read().expect("catalog lock poisoned").clone();
        match existing {
            Some(snap) => snap,
            None => build_catalog(&state),
        }
    };

    let ws = state.workspace_root();
    let keywords = tokenize_query(task);
    let focus_norm: Vec<String> = focus_paths
        .iter()
        .map(|p| normalize_slashes(&state.normalize_path(p)))
        .filter(|p| !p.is_empty())
        .collect();

    let mut active_paths: HashSet<String> = HashSet::new();
    for pulse in state.pulses.iter() {
        active_paths.insert(normalize_slashes(&pulse.value().path));
    }
    for agent in state.agents.iter() {
        if let Some(ref f) = agent.value().active_file {
            active_paths.insert(normalize_slashes(f));
        }
    }

    // Score catalog entries for code/config/focus pointers
    let mut scored_code: Vec<(i32, &CatalogEntry, Vec<String>)> = catalog
        .entries
        .iter()
        .filter(|e| {
            e.kind == "code"
                || e.kind == "config"
                || focus_norm
                    .iter()
                    .any(|fp| e.path == *fp || e.path.starts_with(&format!("{fp}/")))
        })
        .map(|e| {
            let (sc, reasons) = score_entry(e, &keywords, &focus_norm, &active_paths);
            (sc, e, reasons)
        })
        .collect();

    scored_code.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.path.cmp(&b.1.path)));

    let mut pointers: Vec<BriefPointer> = Vec::new();
    let mut pointer_keys: HashSet<String> = HashSet::new();

    for (_, entry, reasons) in scored_code.iter().take(5) {
        let symbol_name = entry
            .symbols
            .iter()
            .find(|sym| {
                let sl = sym.to_ascii_lowercase();
                keywords.iter().any(|k| sl.contains(k.as_str()))
            })
            .cloned()
            .or_else(|| entry.symbols.first().cloned());

        let reason = if reasons.is_empty() {
            "catalog_candidate".to_string()
        } else {
            reasons.join(", ")
        };

        pointer_keys.insert(entry.path.clone());
        pointers.push(BriefPointer {
            path: entry.path.clone(),
            start_line: 1,
            end_line: entry.line_count.clamp(1, 120),
            symbol_name,
            reason,
            arch_status: entry.arch_status.clone(),
        });
    }

    // Enrich with Branch AST/LSP references for top focus code symbol
    let branch_seed = pointers
        .iter()
        .find(|p| p.symbol_name.is_some())
        .map(|p| (p.path.clone(), p.symbol_name.clone().unwrap_or_default()));

    if let Some((seed_path, seed_sym)) = branch_seed {
        if !seed_sym.is_empty() {
            let lsp_overrides = cfg.lsp.clone();
            let ws_clone = ws.clone();
            let seed_path_c = seed_path.clone();
            let seed_sym_c = seed_sym.clone();

            let branch_graph = if let Some(lsp_g) = crate::branch::lsp::try_lsp_branch(
                &ws_clone,
                &seed_path_c,
                &seed_sym_c,
                1,
                &lsp_overrides,
            )
            .await
            {
                lsp_g
            } else {
                tokio::task::spawn_blocking(move || {
                    crate::branch::treesitter::build_treesitter_branch(
                        &ws_clone,
                        &seed_path_c,
                        &seed_sym_c,
                        1,
                    )
                })
                .await
                .unwrap_or_else(|_| crate::models::BranchGraph {
                    root_symbol: seed_sym.clone(),
                    path: seed_path.clone(),
                    depth: 1,
                    source: "tree-sitter".to_string(),
                    nodes: Vec::new(),
                    edges: Vec::new(),
                })
            };

            for node in branch_graph.nodes {
                if pointers.len() >= 7 {
                    break;
                }
                let node_path = normalize_slashes(&node.path);
                if pointer_keys.insert(node_path.clone()) {
                    let arch_status = classify_arch_status(&node_path, &cfg.architecture_guard);
                    pointers.push(BriefPointer {
                        path: node_path,
                        start_line: node.start_line.max(1),
                        end_line: node.end_line.max(node.start_line.max(1)),
                        symbol_name: Some(node.label),
                        reason: format!("branch_{}", branch_graph.source),
                        arch_status,
                    });
                }
            }
        }
    }

    // Ensure up to 7 pointers from remaining scored entries (aim for 3-7 when files exist)
    for (_, entry, reasons) in &scored_code {
        if pointers.len() >= 7 {
            break;
        }
        if pointer_keys.insert(entry.path.clone()) {
            pointers.push(BriefPointer {
                path: entry.path.clone(),
                start_line: 1,
                end_line: entry.line_count.clamp(1, 120),
                symbol_name: entry.symbols.first().cloned(),
                reason: if reasons.is_empty() {
                    "catalog_candidate".to_string()
                } else {
                    reasons.join(", ")
                },
                arch_status: entry.arch_status.clone(),
            });
        }
    }

    let excluded_candidates: Vec<String> = if cfg.librarian.always_include_excluded_candidates {
        scored_code
            .iter()
            .filter(|(_, e, _)| !pointer_keys.contains(&e.path))
            .take(15)
            .map(|(_, e, _)| e.path.clone())
            .collect()
    } else {
        Vec::new()
    };

    // Component 2: Matching project doc_sections
    let mut scored_docs: Vec<(i32, &CatalogEntry)> = catalog
        .entries
        .iter()
        .filter(|e| e.kind == "doc")
        .map(|e| {
            let (sc, _) = score_entry(e, &keywords, &focus_norm, &active_paths);
            (sc, e)
        })
        .collect();
    scored_docs.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.path.cmp(&b.1.path)));

    let mut doc_sections = Vec::new();
    for (sc, doc_entry) in scored_docs.into_iter().take(4) {
        if sc <= 0 && !keywords.is_empty() && doc_sections.len() >= 1 {
            continue;
        }
        let (header, excerpt) = extract_doc_excerpt(&ws.join(&doc_entry.path), &keywords, summarize);
        doc_sections.push(serde_json::json!({
            "path": doc_entry.path,
            "header": header,
            "excerpt": excerpt,
            "line_count": doc_entry.line_count,
            "arch_status": doc_entry.arch_status,
        }));
    }

    // Component 3: Matching status=active research docs (with [STALE] warning if stale)
    let research: Vec<ResearchDoc> = if cfg.research.include_in_brief {
        let mut active_docs = list_research_docs(&state, false);
        active_docs.sort_by(|a, b| {
            let score_doc = |d: &ResearchDoc| -> i32 {
                let mut s = 0i32;
                let hay = format!(
                    "{} {} {} {}",
                    d.topic,
                    d.slug,
                    d.tags.join(" "),
                    d.decision.as_deref().unwrap_or("")
                )
                .to_ascii_lowercase();
                for kw in &keywords {
                    if hay.contains(kw.as_str()) {
                        s += 15;
                    }
                }
                for fp in &focus_norm {
                    if d.related_paths.iter().any(|rp| glob_match(rp, fp) || fp == rp) {
                        s += 40;
                    }
                }
                s
            };
            score_doc(b).cmp(&score_doc(a)).then_with(|| b.researched_at.cmp(&a.researched_at))
        });
        active_docs
            .into_iter()
            .take(3)
            .map(|mut d| {
                if summarize {
                    d.content = d.summary.clone().unwrap_or_else(|| {
                        d.content.chars().take(300).collect()
                    });
                }
                d
            })
            .collect()
    } else {
        Vec::new()
    };

    // Component 4: active_context (live agents/pulses, recent Board decisions/failures, active leases)
    let now = Utc::now();
    let active_agents: Vec<serde_json::Value> = state
        .agents
        .iter()
        .map(|e| {
            let a = e.value();
            serde_json::json!({
                "id": a.id,
                "name": a.name,
                "status": a.status,
                "active_file": a.active_file,
                "branch_name": a.branch_name,
            })
        })
        .collect();
    let active_pulses: Vec<serde_json::Value> = state
        .pulses
        .iter()
        .map(|e| {
            let p = e.value();
            serde_json::json!({
                "agent_id": p.agent_id,
                "action": p.action,
                "path": p.path,
                "start_line": p.start_line,
                "end_line": p.end_line,
            })
        })
        .collect();
    let recent_board: Vec<serde_json::Value> = {
        let board = state.board.read().expect("board lock poisoned");
        board
            .iter()
            .rev()
            .take(8)
            .map(|m| {
                serde_json::json!({
                    "id": m.id,
                    "from": m.from_agent,
                    "to": m.to_agent,
                    "related_path": m.related_path,
                    "kind": m.metadata.as_ref().and_then(|v| v.get("kind")),
                    "content": m.content.chars().take(180).collect::<String>(),
                })
            })
            .collect()
    };
    let active_leases: Vec<serde_json::Value> = state
        .leases
        .iter()
        .filter(|e| e.value().expires_at > now)
        .map(|e| {
            let l = e.value();
            serde_json::json!({
                "lease_id": l.lease_id,
                "resource": l.resource,
                "agent_id": l.agent_id,
                "mode": l.mode,
            })
        })
        .collect();

    let active_context = serde_json::json!({
        "agents": active_agents,
        "pulses": active_pulses,
        "recent_board": recent_board,
        "leases": active_leases,
        "active_playbook": *state.active_playbook.read().expect("active_playbook lock poisoned"),
    });

    // Component 5: arch_guard + legacy_warnings + canonical_refs
    let arch_guard = serde_json::json!({
        "enabled": cfg.architecture_guard.enabled,
        "ratchet_diff_only": cfg.architecture_guard.ratchet_diff_only,
        "max_file_lines_on_growth": cfg.architecture_guard.max_file_lines_on_growth,
        "canonical": cfg.architecture_guard.canonical,
        "do_not_mimic": cfg.architecture_guard.do_not_mimic,
        "frozen_paths": cfg.architecture_guard.frozen_paths,
        "protected_paths": cfg.gatekeeper.protected_paths,
        "verify_cmd": cfg.worker_pool.default_verify_cmd,
        "lever": "lever:arch-guard",
    });

    let mut legacy_warnings = Vec::new();
    let mut canonical_refs = Vec::new();

    for p in &pointers {
        find_matching_rule_refs(
            &p.path,
            &cfg.architecture_guard,
            &mut legacy_warnings,
            &mut canonical_refs,
        );
    }
    for fp in &focus_norm {
        find_matching_rule_refs(
            fp,
            &cfg.architecture_guard,
            &mut legacy_warnings,
            &mut canonical_refs,
        );
    }
    for canon in &cfg.architecture_guard.canonical {
        let topic_lower = canon.topic.to_ascii_lowercase();
        if keywords.iter().any(|k| topic_lower.contains(k.as_str()))
            && !canonical_refs.iter().any(|c| c.path == canon.path)
        {
            canonical_refs.push(canon.clone());
        }
    }

    let orchestration_hint = if cfg.orchestration.enabled && cfg.orchestration.auto_inject_hint_in_brief {
        Some(crate::orchestration::render_hint(&state))
    } else {
        None
    };

    let taste_rules = if cfg.taste_compiler.enabled {
        crate::taste_compiler::approved_instructions(&state)
    } else {
        Vec::new()
    };

    let semantic_context = if cfg.semantic_graph.enabled && cfg.semantic_graph.include_in_brief {
        let pointer_paths: Vec<String> = pointers.iter().map(|p| p.path.clone()).collect();
        crate::branch::semantic::brief_entries(&state, task, &focus_norm, &pointer_paths)
    } else {
        Vec::new()
    };

    let mut pkg = BriefingPackage {
        task: task.to_string(),
        max_tokens: budget,
        pointers,
        doc_sections,
        research,
        active_context,
        arch_guard,
        legacy_warnings,
        canonical_refs,
        excluded_candidates,
        top_dirs: catalog.top_dirs,
        orchestration_hint,
        taste_rules,
        semantic_context,
    };

    // Enforce approximate max_tokens budget (4 chars ~= 1 token) without stripping warnings/guards
    let char_budget = (budget as usize) * 4;
    let current_size = |p: &BriefingPackage| serde_json::to_string(p).map(|s| s.len()).unwrap_or(0);
    if current_size(&pkg) > char_budget {
        for r in &mut pkg.research {
            r.content = r.summary.clone().unwrap_or_default();
        }
    }
    while current_size(&pkg) > char_budget && pkg.doc_sections.len() > 1 {
        pkg.doc_sections.pop();
    }
    while current_size(&pkg) > char_budget && pkg.pointers.len() > 3 {
        let removed = pkg.pointers.pop();
        if let Some(bp) = removed {
            if !pkg.excluded_candidates.contains(&bp.path) {
                pkg.excluded_candidates.push(bp.path);
            }
        }
    }

    let worker_id = if cfg.librarian.worker_id.trim().is_empty() {
        "librarian"
    } else {
        cfg.librarian.worker_id.as_str()
    };
    let related_path = focus_norm
        .first()
        .cloned()
        .or_else(|| pkg.pointers.first().map(|p| p.path.clone()));
    state.post_board_message_with_meta(
        worker_id,
        None,
        format!(
            "Briefing issued for `{}`: {} pointers, {} doc_sections, {} research docs, {} legacy warnings",
            task,
            pkg.pointers.len(),
            pkg.doc_sections.len(),
            pkg.research.len(),
            pkg.legacy_warnings.len(),
        ),
        related_path,
        Some(serde_json::json!({
            "kind": "briefing_issued",
            "task": task,
            "pointer_count": pkg.pointers.len(),
            "research_count": pkg.research.len(),
            "legacy_warnings_count": pkg.legacy_warnings.len(),
        })),
    );

    pkg
}

// ---------------------------------------------------------------------------
// Audits, 2-Phase Tidy & Diff-Only Architecture Guard
// ---------------------------------------------------------------------------

fn resolve_relative_link(source_rel_path: &str, link: &str) -> String {
    let parent = Path::new(source_rel_path).parent().unwrap_or_else(|| Path::new(""));
    let joined = parent.join(link);
    let mut stack: Vec<String> = Vec::new();
    for comp in joined.components() {
        match comp {
            Component::Normal(s) => {
                if let Some(str_s) = s.to_str() {
                    stack.push(str_s.to_string());
                }
            }
            Component::ParentDir => {
                stack.pop();
            }
            Component::CurDir | Component::RootDir | Component::Prefix(_) => {}
        }
    }
    stack.join("/")
}

fn is_temp_or_copy_filename(rel_path: &str) -> Option<&'static str> {
    let file_name = Path::new(rel_path)
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("");
    let lower = file_name.to_ascii_lowercase();
    if lower.ends_with(".tmp")
        || lower.ends_with(".bak")
        || lower.ends_with(".orig")
        || lower.ends_with(".swp")
        || lower.ends_with('~')
        || lower == ".ds_store"
    {
        return Some("temp_file");
    }
    if lower.contains(" copy.")
        || lower.contains("_copy.")
        || lower.contains(" (1).")
        || lower.starts_with("untitled")
    {
        return Some("duplicate_or_untitled");
    }
    None
}

fn is_orphan_root_note(rel_path: &str, doc_roots: &[String]) -> bool {
    if rel_path.contains('/') {
        return false;
    }
    if doc_roots.iter().any(|r| glob_match(r, rel_path)) {
        return false;
    }
    let lower = rel_path.to_ascii_lowercase();
    if !lower.ends_with(".md") && !lower.ends_with(".txt") {
        return false;
    }
    !matches!(
        lower.as_str(),
        "readme.md"
            | "architecture.md"
            | "changelog.md"
            | "license.md"
            | "contributing.md"
            | "agents.md"
            | "claude.md"
            | "gemini.md"
            | "skill.md"
    )
}

/// Scan broken relative links, stale research docs, trajectory+line-count debt hotspots,
/// and tidy violations, generating and storing a `TidyPlan` when moves are proposed.
pub fn audit_project(
    state: &HubState,
    target: Option<&str>,
    scope: Option<&str>,
) -> AuditReport {
    let cfg = state.config.read().expect("config lock poisoned").clone();
    let ws = state.workspace_root();
    let snapshot = build_catalog(state);

    let norm_target = target
        .map(str::trim)
        .filter(|s| !s.is_empty() && *s != ".")
        .map(|s| normalize_slashes(&state.normalize_path(s)))
        .unwrap_or_else(|| ".".to_string());

    let matches_target = |p: &str| -> bool {
        norm_target == "." || p == norm_target || p.starts_with(&format!("{norm_target}/"))
    };

    let scope_norm = scope.unwrap_or("all").trim().to_ascii_lowercase();
    let check_links = matches!(scope_norm.as_str(), "all" | "full" | "docs" | "links");
    let check_research = matches!(scope_norm.as_str(), "all" | "full" | "research" | "docs");
    let check_debt = matches!(scope_norm.as_str(), "all" | "full" | "debt" | "code");
    let check_tidy = matches!(scope_norm.as_str(), "all" | "full" | "tidy");

    // 1. Broken relative links in doc_roots / markdown entries
    let mut broken_links = Vec::new();
    if check_links {
        for entry in &snapshot.entries {
            if !matches_target(&entry.path) {
                continue;
            }
            let in_doc_scope = entry.kind == "doc"
                || entry.kind == "research"
                || cfg
                    .librarian
                    .doc_roots
                    .iter()
                    .any(|r| glob_match(r, &entry.path));
            if !in_doc_scope {
                continue;
            }
            for link in &entry.links {
                let resolved = resolve_relative_link(&entry.path, link);
                if resolved.is_empty() || !ws.join(&resolved).exists() {
                    broken_links.push(serde_json::json!({
                        "source": entry.path,
                        "link": link,
                        "resolved": resolved,
                    }));
                }
            }
        }
    }

    // 2. Stale research docs
    let stale_research = if check_research {
        list_research_docs(state, false)
            .into_iter()
            .filter(|d| d.is_stale && matches_target(&d.path))
            .collect()
    } else {
        Vec::new()
    };

    // 3. Debt hotspots (Trajectory edit frequency + large line_count)
    let mut debt_hotspots = Vec::new();
    if check_debt {
        let mut edit_counts: HashMap<String, usize> = HashMap::new();
        {
            let traj = state.trajectory.read().expect("trajectory lock poisoned");
            for ev in traj.iter() {
                if ev.kind == TrajectoryKind::Edit {
                    *edit_counts.entry(normalize_slashes(&ev.path)).or_insert(0) += 1;
                }
            }
        }
        let growth_limit = cfg.architecture_guard.max_file_lines_on_growth.max(100);
        for entry in &snapshot.entries {
            if entry.kind != "code" || !matches_target(&entry.path) {
                continue;
            }
            let edits = edit_counts.get(&entry.path).copied().unwrap_or(0);
            if entry.line_count >= growth_limit || (edits >= 3 && entry.line_count >= 150) || edits >= 5 {
                debt_hotspots.push(serde_json::json!({
                    "path": entry.path,
                    "line_count": entry.line_count,
                    "edit_count": edits,
                    "arch_status": entry.arch_status,
                    "reason": if entry.line_count >= growth_limit {
                        "large_file_exceeds_growth_limit"
                    } else {
                        "high_edit_churn"
                    },
                }));
            }
        }
    }

    // 4. Tidy violations (temp / duplicate / orphan root files)
    let mut tidy_plan: Option<TidyPlan> = None;
    if check_tidy {
        let max_moves = cfg.librarian.tidy_rules.max_moves_per_plan as usize;
        let mut moves: Vec<TidyMove> = Vec::new();
        let mut hash_owners: HashMap<String, String> = HashMap::new();
        let mut affected_file_set: HashSet<String> = HashSet::new();

        for entry in &snapshot.entries {
            if moves.len() >= max_moves {
                break;
            }
            if !matches_target(&entry.path) {
                continue;
            }
            if cfg
                .architecture_guard
                .frozen_paths
                .iter()
                .any(|p| glob_match(p, &entry.path))
                || cfg
                    .gatekeeper
                    .protected_paths
                    .iter()
                    .any(|p| glob_match(p, &entry.path))
            {
                continue;
            }

            let file_name = Path::new(&entry.path)
                .file_name()
                .and_then(|s| s.to_str())
                .unwrap_or(&entry.path);

            let proposed: Option<(String, String)> = if let Some(reason) = is_temp_or_copy_filename(&entry.path) {
                Some((
                    format!("archive/tmp/{file_name}"),
                    reason.to_string(),
                ))
            } else if is_orphan_root_note(&entry.path, &cfg.librarian.doc_roots) {
                Some((
                    format!("docs/notes/{file_name}"),
                    "orphan_root_note".to_string(),
                ))
            } else if let Some(first) = hash_owners.get(&entry.hash) {
                if first != &entry.path
                    && (entry.path.contains("copy") || entry.path.contains("dup") || entry.path.contains("old"))
                {
                    Some((
                        format!("archive/duplicates/{file_name}"),
                        format!("duplicate_content_of:{first}"),
                    ))
                } else {
                    None
                }
            } else {
                hash_owners.insert(entry.hash.clone(), entry.path.clone());
                None
            };

            if let Some((to, reason)) = proposed {
                if to != entry.path {
                    let mut affected_refs = Vec::new();
                    for other in &snapshot.entries {
                        if other.path == entry.path {
                            continue;
                        }
                        if other.links.iter().any(|l| {
                            resolve_relative_link(&other.path, l) == entry.path
                                || l.ends_with(file_name)
                        }) {
                            affected_file_set.insert(other.path.clone());
                            affected_refs.push(other.path.clone());
                        }
                    }
                    affected_file_set.insert(entry.path.clone());
                    moves.push(TidyMove {
                        from: entry.path.clone(),
                        to,
                        reason,
                        affected_refs,
                    });
                }
            }
        }

        if !moves.is_empty() {
            let plan = TidyPlan {
                plan_id: Uuid::new_v4().to_string(),
                created_at: Utc::now(),
                estimated_blast_radius: (moves.len() + affected_file_set.len()) as u32,
                moves,
                status: "proposed".to_string(),
            };
            state.tidy_plans.insert(plan.plan_id.clone(), plan.clone());
            let worker_id = if cfg.librarian.worker_id.trim().is_empty() {
                "librarian"
            } else {
                cfg.librarian.worker_id.as_str()
            };
            state.post_board_message_with_meta(
                worker_id,
                None,
                format!(
                    "Proposed tidy plan `{}` ({} moves, blast_radius={}). Approve before executing.",
                    plan.plan_id,
                    plan.moves.len(),
                    plan.estimated_blast_radius
                ),
                plan.moves.first().map(|m| m.from.clone()),
                Some(serde_json::json!({
                    "kind": "tidy_plan",
                    "plan_id": plan.plan_id,
                    "move_count": plan.moves.len(),
                    "estimated_blast_radius": plan.estimated_blast_radius,
                    "status": plan.status,
                })),
            );
            tidy_plan = Some(plan);
        }
    }

    let summary = format!(
        "Audit `{norm_target}`: {} broken links, {} stale research, {} debt hotspots, {} tidy moves proposed",
        broken_links.len(),
        stale_research.len(),
        debt_hotspots.len(),
        tidy_plan.as_ref().map_or(0, |p| p.moves.len())
    );

    AuditReport {
        target: norm_target,
        broken_links,
        stale_research,
        debt_hotspots,
        tidy_plan,
        summary,
    }
}

/// Approve or reject a proposed `TidyPlan`.
pub fn approve_tidy_plan(state: &HubState, plan_id: &str, approved: bool) -> Result<TidyPlan, String> {
    let mut entry = state
        .tidy_plans
        .get_mut(plan_id)
        .ok_or_else(|| format!("tidy plan not found: {plan_id}"))?;
    entry.status = if approved {
        "approved".to_string()
    } else {
        "rejected".to_string()
    };
    let updated = entry.clone();
    drop(entry);

    state.post_board_message_with_meta(
        "librarian",
        None,
        format!("Tidy plan `{plan_id}` marked `{}`", updated.status),
        updated.moves.first().map(|m| m.from.clone()),
        Some(serde_json::json!({
            "kind": "tidy_plan_decision",
            "plan_id": plan_id,
            "status": updated.status,
        })),
    );
    Ok(updated)
}

fn prepare_tidy_worktree(state: &HubState) -> Result<(PathBuf, Option<String>), String> {
    let ws = state.workspace_root();
    let has_head = Command::new("git")
        .args(["rev-parse", "--verify", "HEAD"])
        .current_dir(&ws)
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|s| s.success());
    if !has_head {
        return Err("require_worktree is enabled but workspace is not a git repo with HEAD".to_string());
    }

    let wt_base = ws.join(".pineburst-worktrees");
    std::fs::create_dir_all(&wt_base)
        .map_err(|e| format!("failed to create .pineburst-worktrees: {e}"))?;
    let wt_dir = wt_base.join("librarian-tidy");
    let branch_name = "pineburst/librarian-tidy";

    if !wt_dir.exists() || !wt_dir.join(".git").exists() {
        let wt_str = wt_dir.to_string_lossy().to_string();
        let add_b = Command::new("git")
            .args(["worktree", "add", "-B", branch_name, &wt_str])
            .current_dir(&ws)
            .output()
            .map_err(|e| format!("failed to run git worktree add: {e}"))?;
        if !add_b.status.success() {
            let add_existing = Command::new("git")
                .args(["worktree", "add", &wt_str, branch_name])
                .current_dir(&ws)
                .output()
                .map_err(|e| format!("failed to run git worktree add fallback: {e}"))?;
            if !add_existing.status.success() {
                return Err(format!(
                    "failed to create tidy worktree: {}",
                    String::from_utf8_lossy(&add_existing.stderr)
                ));
            }
        }
    }

    let canon = wt_dir.canonicalize().unwrap_or(wt_dir);
    crate::watcher::ensure_watching_worktree(state, &canon);
    Ok((canon, Some(branch_name.to_string())))
}

fn rewrite_markdown_links(root: &Path, affected_refs: &[String], from_rel: &str, to_rel: &str) {
    let from_name = Path::new(from_rel)
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or(from_rel);
    for ref_rel in affected_refs {
        let abs = root.join(ref_rel);
        let Ok(content) = std::fs::read_to_string(&abs) else {
            continue;
        };
        let mut updated = content.replace(from_rel, to_rel);
        if updated == content && from_name != from_rel {
            updated = content.replace(&format!("]({from_name})"), &format!("]({to_rel})"));
        }
        if updated != content {
            let _ = std::fs::write(&abs, updated);
        }
    }
}

/// Phase 2 of tidy: return plan if `dry_run`, otherwise require approval and execute moves
/// in `auto_worktree` (`pineburst/librarian-tidy`) via `git mv` + link rewrite + verify check.
pub fn execute_tidy_plan(state: &HubState, plan_id: &str, dry_run: bool) -> Result<TidyPlan, String> {
    let plan = state
        .tidy_plans
        .get(plan_id)
        .map(|e| e.clone())
        .ok_or_else(|| format!("tidy plan not found: {plan_id}"))?;

    if dry_run {
        return Ok(plan);
    }

    let cfg = state.config.read().expect("config lock poisoned").clone();
    let needs_approval = cfg.librarian.tidy_rules.require_approval;
    if needs_approval && plan.status != "approved" {
        return Err(format!(
            "APPROVAL_REQUIRED: tidy plan `{plan_id}` has status `{}` and must be approved before execution",
            plan.status
        ));
    }

    let (exec_root, branch_name) = if cfg.librarian.tidy_rules.require_worktree {
        prepare_tidy_worktree(state)?
    } else {
        (state.workspace_root(), None)
    };

    for mv in &plan.moves {
        let src = exec_root.join(&mv.from);
        let dst = exec_root.join(&mv.to);
        if !src.exists() {
            return Err(format!("tidy source missing in worktree: {}", mv.from));
        }
        if let Some(parent) = dst.parent() {
            std::fs::create_dir_all(parent)
                .map_err(|e| format!("failed to create parent dir for {}: {e}", mv.to))?;
        }

        let is_tracked = Command::new("git")
            .args(["ls-files", "--error-unmatch", &mv.from])
            .current_dir(&exec_root)
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .is_ok_and(|s| s.success());

        if is_tracked {
            let out = Command::new("git")
                .args(["mv", &mv.from, &mv.to])
                .current_dir(&exec_root)
                .output()
                .map_err(|e| format!("git mv failed: {e}"))?;
            if !out.status.success() {
                return Err(format!(
                    "git mv {} -> {} failed: {}",
                    mv.from,
                    mv.to,
                    String::from_utf8_lossy(&out.stderr)
                ));
            }
        } else {
            std::fs::rename(&src, &dst)
                .map_err(|e| format!("rename {} -> {} failed: {e}", mv.from, mv.to))?;
        }

        rewrite_markdown_links(&exec_root, &mv.affected_refs, &mv.from, &mv.to);
    }

    if cfg.librarian.tidy_rules.require_verify_pass {
        if let Some(ref verify_cmd) = cfg
            .worker_pool
            .default_verify_cmd
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            let out = Command::new("sh")
                .args(["-c", verify_cmd])
                .current_dir(&exec_root)
                .output()
                .map_err(|e| format!("verify command failed to start: {e}"))?;
            if !out.status.success() {
                if let Some(mut entry) = state.tidy_plans.get_mut(plan_id) {
                    entry.status = "failed".to_string();
                }
                return Err(format!(
                    "tidy verification failed (`{verify_cmd}`): {}",
                    String::from_utf8_lossy(&out.stderr)
                ));
            }
        }
    }

    let mut final_plan = plan;
    final_plan.status = "executed".to_string();
    state
        .tidy_plans
        .insert(plan_id.to_string(), final_plan.clone());

    state.post_board_message_with_meta(
        "librarian",
        None,
        format!(
            "Executed tidy plan `{plan_id}` ({} moves) in `{}`",
            final_plan.moves.len(),
            branch_name.as_deref().unwrap_or("workspace")
        ),
        final_plan.moves.first().map(|m| m.to.clone()),
        Some(serde_json::json!({
            "kind": "tidy_executed",
            "plan_id": plan_id,
            "worktree": exec_root.to_string_lossy(),
            "branch": branch_name,
            "status": "executed",
        })),
    );

    Ok(final_plan)
}

#[derive(Default)]
struct DiffFileChanges {
    added_lines: Vec<String>,
    removed_count: usize,
}

fn parse_unified_diff(diff_text: &str, out: &mut HashMap<String, DiffFileChanges>) {
    let mut current_file: Option<String> = None;
    for line in diff_text.lines() {
        if let Some(rest) = line.strip_prefix("+++ ") {
            let trimmed = rest.trim();
            if trimmed == "/dev/null" {
                current_file = None;
            } else {
                let rel = trimmed.strip_prefix("b/").unwrap_or(trimmed);
                current_file = Some(normalize_slashes(rel));
            }
            continue;
        }
        if line.starts_with("--- ") || line.starts_with("diff --git ") || line.starts_with("@@ ") {
            continue;
        }
        let Some(ref file) = current_file else {
            continue;
        };
        if let Some(added) = line.strip_prefix('+') {
            out.entry(file.clone())
                .or_default()
                .added_lines
                .push(added.to_string());
        } else if line.starts_with('-') {
            out.entry(file.clone()).or_default().removed_count += 1;
        }
    }
}

fn line_imports_target(line: &str, forbidden_to: &str) -> bool {
    let trimmed = line.trim();
    if trimmed.is_empty() || trimmed.starts_with("//") || trimmed.starts_with('#') {
        return false;
    }
    let is_import_stmt = trimmed.starts_with("use ")
        || trimmed.starts_with("pub use ")
        || trimmed.starts_with("mod ")
        || trimmed.starts_with("import ")
        || trimmed.starts_with("from ")
        || trimmed.contains("require(");
    if !is_import_stmt {
        return false;
    }
    let needle = normalize_slashes(forbidden_to)
        .trim_end_matches(".rs")
        .trim_end_matches(".ts")
        .trim_end_matches(".tsx")
        .trim_end_matches(".py")
        .to_string();
    let rust_needle = needle.replace('/', "::");
    trimmed.contains(forbidden_to)
        || (!needle.is_empty() && trimmed.contains(&needle))
        || (!rust_needle.is_empty() && trimmed.contains(&rust_needle))
}

/// Diff-only Ratchet Architecture Guard checking `git diff` and `git diff --cached`
/// against `max_file_lines_on_growth`, `forbidden_imports`, and `do_not_mimic`/`frozen_paths`.
pub fn run_arch_guard(state: &HubState, cwd_override: Option<&Path>) -> ArchGuardReport {
    let cfg = state.config.read().expect("config lock poisoned").clone();
    let guard = &cfg.architecture_guard;
    if !guard.enabled {
        return ArchGuardReport {
            passed: true,
            violations: Vec::new(),
            summary: "Architecture guard disabled".to_string(),
        };
    }

    let cwd = cwd_override
        .map(Path::to_path_buf)
        .unwrap_or_else(|| state.workspace_root());

    let is_git = Command::new("git")
        .args(["rev-parse", "--is-inside-work-tree"])
        .current_dir(&cwd)
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|s| s.success());
    if !is_git {
        return ArchGuardReport {
            passed: true,
            violations: Vec::new(),
            summary: "Skipped diff-only arch guard: not a git repository".to_string(),
        };
    }

    let mut file_changes: HashMap<String, DiffFileChanges> = HashMap::new();
    for args in [
        &["diff", "--unified=0", "--no-color"][..],
        &["diff", "--cached", "--unified=0", "--no-color"][..],
    ] {
        if let Ok(out) = Command::new("git").args(args).current_dir(&cwd).output() {
            if out.status.success() {
                let text = String::from_utf8_lossy(&out.stdout);
                parse_unified_diff(&text, &mut file_changes);
            }
        }
    }

    let mut violations = Vec::new();
    let mut paths: Vec<String> = file_changes.keys().cloned().collect();
    paths.sort();

    for path in paths {
        let changes = &file_changes[&path];

        // 1. max_file_lines_on_growth (diff-only ratchet: only checked when file actually grew)
        if guard.max_file_lines_on_growth > 0 && changes.added_lines.len() > changes.removed_count {
            if let Ok(content) = std::fs::read_to_string(cwd.join(&path)) {
                let line_count = content.lines().count() as u32;
                if line_count > guard.max_file_lines_on_growth {
                    violations.push(ArchGuardViolation {
                        rule: "max_file_lines_on_growth".to_string(),
                        path: path.clone(),
                        detail: format!(
                            "file grew (+{}/-{}) to {} lines, exceeding max_file_lines_on_growth={}",
                            changes.added_lines.len(),
                            changes.removed_count,
                            line_count,
                            guard.max_file_lines_on_growth
                        ),
                        prefer_instead: None,
                    });
                }
            }
        }

        // 2. forbidden_imports on added lines
        for rule in &guard.forbidden_imports {
            if glob_match(&rule.from, &path) {
                for added in &changes.added_lines {
                    if line_imports_target(added, &rule.to) {
                        violations.push(ArchGuardViolation {
                            rule: "forbidden_import".to_string(),
                            path: path.clone(),
                            detail: format!(
                                "added import violates `{}` -> `{}`: {}",
                                rule.from,
                                rule.to,
                                added.trim()
                            ),
                            prefer_instead: None,
                        });
                    }
                }
            }
        }

        // 3. frozen_paths & do_not_mimic
        for frozen in &guard.frozen_paths {
            if glob_match(frozen, &path) {
                violations.push(ArchGuardViolation {
                    rule: "frozen_path".to_string(),
                    path: path.clone(),
                    detail: format!("modified frozen path matching `{frozen}`"),
                    prefer_instead: None,
                });
            }
        }
        for dnm in &guard.do_not_mimic {
            let path_hit = glob_match(&dnm.pattern, &path);
            let code_hit = (dnm.pattern.contains("::") || dnm.pattern.contains('('))
                && changes.added_lines.iter().any(|l| l.contains(&dnm.pattern));
            if path_hit || code_hit {
                violations.push(ArchGuardViolation {
                    rule: "do_not_mimic".to_string(),
                    path: path.clone(),
                    detail: format!("matched do_not_mimic `{}`: {}", dnm.pattern, dnm.reason),
                    prefer_instead: Some(dnm.prefer_instead.clone()),
                });
            }
        }
    }

    let passed = violations.is_empty();
    let summary = if passed {
        "Architecture guard passed (0 violations)".to_string()
    } else {
        format!(
            "Architecture guard failed with {} violation(s)",
            violations.len()
        )
    };

    ArchGuardReport {
        passed,
        violations,
        summary,
    }
}

/// Run deterministic built-in levers: `lever:doc-lint`, `lever:repo-audit`, `lever:arch-guard`.
pub fn run_builtin_lever(
    state: &HubState,
    lever_id: &str,
    cwd_override: Option<&Path>,
) -> Result<(bool, String, String), String> {
    let normalized = lever_id.trim().strip_prefix("lever:").unwrap_or(lever_id.trim());
    match normalized {
        "doc-lint" => {
            let report = audit_project(state, None, Some("docs"));
            let passed = report.broken_links.is_empty();
            let stdout = serde_json::to_string_pretty(&serde_json::json!({
                "lever": "lever:doc-lint",
                "passed": passed,
                "broken_links": report.broken_links,
                "stale_research_count": report.stale_research.len(),
                "summary": report.summary,
            }))
            .unwrap_or_else(|_| report.summary.clone());
            let stderr = if passed {
                String::new()
            } else {
                format!("Found {} broken relative link(s)", report.broken_links.len())
            };
            Ok((passed, stdout, stderr))
        }
        "repo-audit" => {
            let report = audit_project(state, None, Some("all"));
            let tidy_count = report.tidy_plan.as_ref().map_or(0, |p| p.moves.len());
            let passed = report.broken_links.is_empty() && tidy_count == 0;
            let stdout = serde_json::to_string_pretty(&report)
                .unwrap_or_else(|_| report.summary.clone());
            let stderr = if passed {
                String::new()
            } else {
                format!(
                    "repo-audit found {} broken link(s) and {} tidy violation(s)",
                    report.broken_links.len(),
                    tidy_count
                )
            };
            Ok((passed, stdout, stderr))
        }
        "arch-guard" => {
            let report = run_arch_guard(state, cwd_override);
            let stdout = serde_json::to_string_pretty(&report)
                .unwrap_or_else(|_| report.summary.clone());
            let stderr = if report.passed {
                String::new()
            } else {
                report
                    .violations
                    .iter()
                    .map(|v| format!("[{}] {}: {}", v.rule, v.path, v.detail))
                    .collect::<Vec<_>>()
                    .join("\n")
            };
            Ok((report.passed, stdout, stderr))
        }
        _ => Err(format!("unknown builtin lever: {lever_id}")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::{
        CanonicalRule, DoNotMimicRule, ForbiddenImportRule, PulseAction, PulseRequest,
    };

    struct TempRepo {
        root: PathBuf,
    }

    impl TempRepo {
        fn new(label: &str) -> Self {
            let root = std::env::temp_dir().join(format!("pineburst-lib-test-{label}-{}", Uuid::new_v4()));
            std::fs::create_dir_all(&root).unwrap();
            Self { root }
        }

        fn write(&self, rel: &str, content: &str) {
            let p = self.root.join(rel);
            if let Some(parent) = p.parent() {
                std::fs::create_dir_all(parent).unwrap();
            }
            std::fs::write(p, content).unwrap();
        }

        fn git(&self, args: &[&str]) {
            let out = Command::new("git")
                .args(args)
                .current_dir(&self.root)
                .output()
                .expect("run git");
            assert!(
                out.status.success(),
                "git {:?} failed: {}",
                args,
                String::from_utf8_lossy(&out.stderr)
            );
        }

        fn init_git(&self) {
            self.git(&["init", "-b", "main"]);
            self.git(&["config", "user.email", "test@example.com"]);
            self.git(&["config", "user.name", "Test"]);
        }
    }

    impl Drop for TempRepo {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.root);
        }
    }

    #[test]
    fn incremental_catalog_ignores_populates_metadata_and_refreshes() {
        let repo = TempRepo::new("catalog");
        repo.write("src/lib.rs", "pub fn alpha_fn() {}\npub struct HubCore {}\n");
        repo.write("docs/guide.md", "# Guide\n\nSee [lib](../src/lib.rs) and [ext](https://example.com).\n## Setup\n");
        repo.write("node_modules/pkg/index.js", "export function ignored() {}\n");
        repo.write("target/debug/out.rs", "fn ignored_target() {}\n");

        let mut cfg = PineburstConfig::default();
        cfg.architecture_guard.enabled = true;
        cfg.architecture_guard.canonical.push(CanonicalRule {
            topic: "core".to_string(),
            path: "src/lib.rs".to_string(),
            note: None,
        });

        let state = HubState::new(repo.root.clone(), 0, cfg);
        let mut rx = state.subscribe();

        let snap = build_catalog(&state);
        assert!(snap.top_dirs.contains(&"src".to_string()));
        assert!(snap.top_dirs.contains(&"docs".to_string()));
        assert!(!snap.top_dirs.contains(&"node_modules".to_string()));
        assert!(!snap.top_dirs.contains(&"target".to_string()));
        assert_eq!(snap.total_files, 2);

        let lib_entry = snap.entries.iter().find(|e| e.path == "src/lib.rs").unwrap();
        assert_eq!(lib_entry.kind, "code");
        assert_eq!(lib_entry.line_count, 2);
        assert_eq!(lib_entry.arch_status.as_deref(), Some("canonical"));
        assert!(lib_entry.symbols.contains(&"alpha_fn".to_string()));
        assert!(lib_entry.symbols.contains(&"HubCore".to_string()));

        let doc_entry = snap.entries.iter().find(|e| e.path == "docs/guide.md").unwrap();
        assert_eq!(doc_entry.kind, "doc");
        assert_eq!(doc_entry.headers, vec!["# Guide", "## Setup"]);
        assert_eq!(doc_entry.links, vec!["../src/lib.rs"]);

        assert!(repo.root.join(".pineburst/cache/index.json").is_file());
        assert!(matches!(rx.try_recv(), Ok(HubEvent::CatalogUpdated(_))));

        // Incremental refresh of a new file
        repo.write("src/new_mod.rs", "pub fn beta_fn() {}\n");
        let refreshed = refresh_catalog_entry(&state, "src/new_mod.rs").unwrap();
        assert!(refreshed.symbols.contains(&"beta_fn".to_string()));
        assert_eq!(state.catalog.read().unwrap().as_ref().unwrap().total_files, 3);
    }

    #[test]
    fn research_pipeline_supersedes_duplicates_and_detects_staleness() {
        let repo = TempRepo::new("research");
        repo.write("Cargo.toml", "[package]\nname = \"demo\"\n[dependencies]\naxum = \"0.8.4\"\n");
        repo.write("package.json", "{\"dependencies\":{\"react\":\"^19.1.0\"}}");

        let state = HubState::new(repo.root.clone(), 0, PineburstConfig::default());

        // 1. Save active research doc with matching deps
        let doc1 = save_research_doc(
            &state,
            SaveResearchRequest {
                topic: "HTTP Routing".to_string(),
                related_paths: vec!["src/hub.rs".to_string()],
                related_deps: vec!["axum@0.8".to_string(), "react@19".to_string()],
                tags: vec!["http".to_string()],
                decision: Some("Use axum 0.8".to_string()),
                findings: Some("Works cleanly".to_string()),
                ..Default::default()
            },
        )
        .unwrap();
        assert_eq!(doc1.status, ResearchStatus::Active);
        assert!(!doc1.is_stale);

        // 2. Save superseding doc with same topic -> old becomes superseded, board emits research_updated
        let doc2 = save_research_doc(
            &state,
            SaveResearchRequest {
                topic: "HTTP Routing".to_string(),
                related_deps: vec!["axum@0.7".to_string()], // version mismatch -> [STALE]
                decision: Some("Updated decision".to_string()),
                ..Default::default()
            },
        )
        .unwrap();
        assert_ne!(doc1.path, doc2.path);
        assert!(doc2.is_stale);
        assert!(doc2.summary.as_deref().unwrap().contains("[STALE"));

        let all_docs = list_research_docs(&state, true);
        let old_reloaded = all_docs.iter().find(|d| d.path == doc1.path).unwrap();
        assert_eq!(old_reloaded.status, ResearchStatus::Superseded);
        assert_eq!(old_reloaded.superseded_by.as_deref(), Some(doc2.path.as_str()));

        let active_only = list_research_docs(&state, false);
        assert_eq!(active_only.len(), 1);
        assert_eq!(active_only[0].path, doc2.path);

        let board = state.board.read().unwrap();
        assert!(board.iter().any(|m| {
            m.metadata
                .as_ref()
                .and_then(|v| v.get("kind"))
                .and_then(|v| v.as_str())
                == Some("research_updated")
        }));

        // 3. Date-based expiry detection
        repo.write(
            "docs/research/2020-01-01-old-topic.md",
            "---\ntopic: \"Old Topic\"\nstatus: active\nresearched_at: 2020-01-01\nexpires_after_days: 30\n---\n\n## Decision\nOld\n",
        );
        let parsed_old = parse_research_file(
            &repo.root,
            &repo.root.join("docs/research/2020-01-01-old-topic.md"),
            &PineburstConfig::default(),
        )
        .unwrap();
        assert!(parsed_old.is_stale);
        assert!(parsed_old.stale_reason.unwrap().contains("expired"));
    }

    #[tokio::test]
    async fn briefing_includes_all_five_components_legacy_warnings_and_board_card() {
        let repo = TempRepo::new("briefing");
        repo.write("src/legacy/old_hub.rs", "pub fn old_handler() {}\n");
        repo.write(
            "src/hub.rs",
            "pub fn new_handler() { helper_fn(); }\npub fn helper_fn() {}\n",
        );
        repo.write("src/extra_a.rs", "pub fn extra_a() {}\n");
        repo.write("src/extra_b.rs", "pub fn extra_b() {}\n");
        repo.write("src/extra_c.rs", "pub fn extra_c() {}\n");
        repo.write("src/extra_d.rs", "pub fn extra_d() {}\n");
        repo.write("src/extra_e.rs", "pub fn extra_e() {}\n");
        repo.write("src/extra_f.rs", "pub fn extra_f() {}\n");
        repo.write("src/extra_g.rs", "pub fn extra_g() {}\n");
        repo.write("docs/ARCH.md", "# Hub Architecture\nUse new_handler in src/hub.rs.\n");

        let mut cfg = PineburstConfig::default();
        cfg.orchestration.enabled = true;
        cfg.architecture_guard.enabled = true;
        cfg.architecture_guard.canonical.push(CanonicalRule {
            topic: "hub".to_string(),
            path: "src/hub.rs".to_string(),
            note: Some("Use new hub".to_string()),
        });
        cfg.architecture_guard.do_not_mimic.push(DoNotMimicRule {
            pattern: "src/legacy/*".to_string(),
            reason: "Deprecated legacy hub".to_string(),
            prefer_instead: "src/hub.rs".to_string(),
        });

        let state = Arc::new(HubState::new(repo.root.clone(), 0, cfg));
        save_research_doc(
            &state,
            SaveResearchRequest {
                topic: "Hub Migration".to_string(),
                related_paths: vec!["src/hub.rs".to_string()],
                decision: Some("Prefer src/hub.rs".to_string()),
                ..Default::default()
            },
        )
        .unwrap();

        let pkg = build_briefing(
            state.clone(),
            "Refactor hub handler",
            &["src/legacy/old_hub.rs".to_string()],
            Some(2400),
            true,
        )
        .await;

        assert!(!pkg.pointers.is_empty() && pkg.pointers.len() <= 7);
        assert!(!pkg.top_dirs.is_empty());
        assert!(!pkg.excluded_candidates.is_empty());
        assert!(!pkg.doc_sections.is_empty());
        assert!(!pkg.research.is_empty());
        assert!(pkg.active_context.is_object());
        assert_eq!(pkg.arch_guard["lever"], "lever:arch-guard");
        assert!(pkg
            .legacy_warnings
            .iter()
            .any(|w| w.contains("[DO NOT MIMIC — LEGACY]") && w.contains("src/hub.rs")));
        assert!(pkg.canonical_refs.iter().any(|c| c.path == "src/hub.rs"));
        assert!(pkg.orchestration_hint.is_some());

        let board = state.board.read().unwrap();
        assert!(board.iter().any(|m| {
            m.metadata
                .as_ref()
                .and_then(|v| v.get("kind"))
                .and_then(|v| v.as_str())
                == Some("briefing_issued")
        }));
    }

    #[test]
    fn audit_and_two_phase_tidy_execute_in_worktree() {
        let repo = TempRepo::new("tidy");
        repo.init_git();
        repo.write("README.md", "# Project\nSee [notes](NOTES.md) and [missing](docs/MISSING.md).\n");
        repo.write("NOTES.md", "orphan note\n");
        repo.write("src/main.rs", "fn main() {}\n");
        repo.write("scratch.tmp", "temp\n");
        repo.git(&["add", "."]);
        repo.git(&["commit", "-m", "initial"]);

        let mut cfg = PineburstConfig::default();
        cfg.worker_pool.default_verify_cmd = Some("true".to_string());
        let state = HubState::new(repo.root.clone(), 0, cfg);

        // Generate edit churn on src/main.rs
        for _ in 0..5 {
            state.update_pulse(PulseRequest {
                agent_id: "claude".to_string(),
                agent_name: None,
                cwd: None,
                action: PulseAction::Edit,
                path: "src/main.rs".to_string(),
                start_line: 1,
                end_line: Some(1),
            });
        }

        let report = audit_project(&state, None, Some("all"));
        assert_eq!(report.broken_links.len(), 1);
        assert!(!report.debt_hotspots.is_empty());
        let plan = report.tidy_plan.expect("expected tidy plan");
        assert!(plan.moves.iter().any(|m| m.from == "NOTES.md" && m.to == "docs/notes/NOTES.md"));
        assert!(plan.moves.iter().any(|m| m.from == "scratch.tmp"));

        // Dry run works before approval
        let dry = execute_tidy_plan(&state, &plan.plan_id, true).unwrap();
        assert_eq!(dry.status, "proposed");

        // Real execution blocked before approval
        assert!(execute_tidy_plan(&state, &plan.plan_id, false).is_err());

        // Approve then execute in worktree
        let approved = approve_tidy_plan(&state, &plan.plan_id, true).unwrap();
        assert_eq!(approved.status, "approved");
        let executed = execute_tidy_plan(&state, &plan.plan_id, false).unwrap();
        assert_eq!(executed.status, "executed");

        let wt_dir = repo.root.join(".pineburst-worktrees/librarian-tidy");
        assert!(wt_dir.join("docs/notes/NOTES.md").is_file());
        assert!(!wt_dir.join("NOTES.md").exists());
        let wt_readme = std::fs::read_to_string(wt_dir.join("README.md")).unwrap();
        assert!(wt_readme.contains("docs/notes/NOTES.md"));
    }

    #[test]
    fn diff_only_arch_guard_and_builtin_levers() {
        let repo = TempRepo::new("arch_guard");
        repo.init_git();
        // Large untouched file (15 lines > max_file_lines_on_growth=10) must NOT fail if untouched
        let untouched_lines = (0..15).map(|i| format!("pub fn u_{i}() {{}}")).collect::<Vec<_>>().join("\n");
        repo.write("src/still_untouched_big.rs", &format!("{untouched_lines}\n"));
        repo.write("src/untouched_big.rs", &format!("{untouched_lines}\n"));
        repo.write("src/ui/view.rs", "pub fn render() {}\n");
        repo.write("src/legacy/old.rs", "pub fn old() {}\n");
        repo.git(&["add", "."]);
        repo.git(&["commit", "-m", "baseline"]);

        // Now modify ui/view.rs with a forbidden import, grow untouched_big.rs, and touch legacy/old.rs
        repo.write("src/ui/view.rs", "use crate::db::pool;\npub fn render() {}\n");
        repo.write("src/untouched_big.rs", &format!("{untouched_lines}\npub fn extra() {{}}\n"));
        repo.write("src/legacy/old.rs", "pub fn old() { /* changed */ }\n");

        let mut cfg = PineburstConfig::default();
        cfg.architecture_guard.enabled = true;
        cfg.architecture_guard.max_file_lines_on_growth = 10;
        cfg.architecture_guard.forbidden_imports.push(ForbiddenImportRule {
            from: "src/ui/*".to_string(),
            to: "crate::db".to_string(),
        });
        cfg.architecture_guard.do_not_mimic.push(DoNotMimicRule {
            pattern: "src/legacy/*".to_string(),
            reason: "Legacy".to_string(),
            prefer_instead: "src/hub.rs".to_string(),
        });

        let state = HubState::new(repo.root.clone(), 0, cfg);
        let guard_report = run_arch_guard(&state, None);
        assert!(!guard_report.passed);
        assert!(!guard_report
            .violations
            .iter()
            .any(|v| v.path == "src/still_untouched_big.rs"));
        assert!(guard_report.violations.iter().any(|v| v.rule == "forbidden_import"));
        assert!(guard_report
            .violations
            .iter()
            .any(|v| v.rule == "max_file_lines_on_growth" && v.path == "src/untouched_big.rs"));
        assert!(guard_report
            .violations
            .iter()
            .any(|v| v.rule == "do_not_mimic" && v.prefer_instead.as_deref() == Some("src/hub.rs")));

        let (passed_ag, _stdout, stderr) = run_builtin_lever(&state, "lever:arch-guard", None).unwrap();
        assert!(!passed_ag);
        assert!(stderr.contains("forbidden_import"));

        let (passed_doc, doc_out, _) = run_builtin_lever(&state, "lever:doc-lint", None).unwrap();
        assert!(passed_doc);
        assert!(doc_out.contains("lever:doc-lint"));
    }
}
