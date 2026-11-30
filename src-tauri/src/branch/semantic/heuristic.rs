//! Static heuristic labeler (no LLM): symbol names, doc comments and directory names.
//! Also hosts label validation shared with the LLM summarizer (length + banned vague phrases).

use std::collections::BTreeMap;

use crate::branch::treesitter::WorkspaceSymbol;
use crate::models::{SemanticLevel, SemanticNode};

use super::static_tree::L1Digest;

pub const LABEL_MAX_CHARS: usize = 15;
/// LLM labels slightly over the limit are tolerated; anything longer is rejected.
pub const LABEL_HARD_MAX_CHARS: usize = 20;

/// Vague labels that hide behavior; rejected in prompts and in validation.
pub const BANNED_LABEL_PATTERNS: &[&str] = &[
    "기타 처리",
    "기타",
    "유틸리티 모음",
    "유틸 모음",
    "핵심 로직",
    "데이터 관리",
    "공통 처리",
    "misc",
    "miscellaneous",
    "utilities",
    "utility functions",
    "helpers",
    "core logic",
    "data management",
    "various",
    "general processing",
];

pub fn is_banned_label(label: &str) -> bool {
    let lower = label.trim().to_lowercase();
    if lower.is_empty() {
        return true;
    }
    BANNED_LABEL_PATTERNS.iter().any(|p| {
        let p = p.to_lowercase();
        lower == p || (p.chars().count() > 3 && lower.contains(&p))
    })
}

/// Validate an LLM-provided label; returns the trimmed label when acceptable.
pub fn validate_label(label: &str) -> Option<String> {
    let trimmed = label.trim().trim_matches('"').trim().to_string();
    if trimmed.is_empty() || is_banned_label(&trimmed) {
        return None;
    }
    if trimmed.chars().count() > LABEL_HARD_MAX_CHARS {
        return None;
    }
    Some(trimmed)
}

const STOP_WORDS: &[&str] = &[
    "the", "a", "an", "of", "to", "for", "and", "or", "in", "on", "with", "by", "from", "fn",
    "impl", "new", "default", "self", "mod", "src", "lib", "main", "index", "inner", "impl",
    "handle", "do", "get", "set", "is", "has", "on", "use", "tsx", "rs", "ts", "py",
];

/// English verb → Korean verb phrase for heuristic Korean labels.
const VERBS_KO: &[(&str, &str)] = &[
    ("build", "생성"),
    ("create", "생성"),
    ("make", "생성"),
    ("new", "생성"),
    ("init", "초기화"),
    ("initialize", "초기화"),
    ("setup", "설정"),
    ("load", "불러오기"),
    ("read", "읽기"),
    ("fetch", "가져오기"),
    ("get", "조회"),
    ("list", "목록 조회"),
    ("find", "탐색"),
    ("search", "검색"),
    ("lookup", "조회"),
    ("resolve", "결정"),
    ("select", "선택"),
    ("pick", "선택"),
    ("save", "저장"),
    ("write", "기록"),
    ("store", "저장"),
    ("persist", "저장"),
    ("set", "설정"),
    ("update", "갱신"),
    ("refresh", "갱신"),
    ("sync", "동기화"),
    ("apply", "적용"),
    ("merge", "병합"),
    ("delete", "삭제"),
    ("remove", "제거"),
    ("clear", "비우기"),
    ("reset", "초기화"),
    ("parse", "파싱"),
    ("extract", "추출"),
    ("collect", "수집"),
    ("scan", "스캔"),
    ("compute", "계산"),
    ("calculate", "계산"),
    ("estimate", "추정"),
    ("normalize", "정규화"),
    ("format", "서식화"),
    ("render", "렌더링"),
    ("draw", "그리기"),
    ("validate", "검증"),
    ("verify", "검증"),
    ("check", "점검"),
    ("ensure", "보장"),
    ("test", "테스트"),
    ("run", "실행"),
    ("execute", "실행"),
    ("exec", "실행"),
    ("invoke", "호출"),
    ("call", "호출"),
    ("dispatch", "위임"),
    ("send", "전송"),
    ("post", "게시"),
    ("emit", "이벤트 발행"),
    ("broadcast", "방송"),
    ("notify", "알림"),
    ("handle", "처리"),
    ("process", "처리"),
    ("spawn", "구동"),
    ("start", "시작"),
    ("stop", "중지"),
    ("cancel", "취소"),
    ("wait", "대기"),
    ("watch", "감시"),
    ("register", "등록"),
    ("toggle", "전환"),
    ("switch", "전환"),
    ("open", "열기"),
    ("close", "닫기"),
    ("land", "반영"),
    ("discard", "폐기"),
    ("record", "기록"),
    ("track", "추적"),
    ("detect", "감지"),
    ("classify", "분류"),
    ("compile", "컴파일"),
    ("summarize", "요약"),
    ("map", "매핑"),
    ("convert", "변환"),
    ("to", "변환"),
    ("into", "변환"),
    ("split", "분할"),
    ("group", "그룹화"),
    ("sort", "정렬"),
    ("filter", "필터링"),
    ("match", "매칭"),
    ("route", "라우팅"),
    ("serve", "서빙"),
    ("connect", "연결"),
    ("attach", "연결"),
    ("install", "설치"),
    ("uninstall", "제거"),
    ("prepare", "준비"),
    ("capture", "캡처"),
    ("decay", "만료 처리"),
    ("score", "점수화"),
    ("rank", "순위화"),
];

pub fn verb_ko(word: &str) -> Option<&'static str> {
    VERBS_KO.iter().find(|(en, _)| *en == word).map(|(_, ko)| *ko)
}

/// Split `snake_case` / `camelCase` / `PascalCase` identifiers into lowercase words.
pub fn words(ident: &str) -> Vec<String> {
    let mut out = Vec::new();
    for part in ident.split(|c: char| c == '_' || c == '-' || c == '.' || c == ':' || c.is_whitespace()) {
        let mut cur = String::new();
        let chars: Vec<char> = part.chars().collect();
        for (i, &c) in chars.iter().enumerate() {
            let boundary = c.is_uppercase()
                && !cur.is_empty()
                && (chars.get(i.wrapping_sub(1)).is_some_and(|p| p.is_lowercase() || p.is_ascii_digit())
                    || chars.get(i + 1).is_some_and(|nx| nx.is_lowercase()));
            if boundary {
                out.push(cur.to_lowercase());
                cur = String::new();
            }
            cur.push(c);
        }
        if !cur.is_empty() {
            out.push(cur.to_lowercase());
        }
    }
    out.into_iter().filter(|w| !w.is_empty()).collect()
}

/// Fit `label` into `LABEL_MAX_CHARS` by dropping middle words, then truncating.
pub fn fit_label(parts: &[String], suffix: Option<&str>) -> String {
    let render = |ws: &[String]| -> String {
        let base = ws.join(" ");
        match suffix {
            Some(s) if !base.is_empty() => format!("{base} {s}"),
            Some(s) => s.to_string(),
            None => base,
        }
    };
    let mut ws: Vec<String> = parts.to_vec();
    while render(&ws).chars().count() > LABEL_MAX_CHARS && ws.len() > 1 {
        // drop the earliest qualifier word, keep the head noun (last word)
        ws.remove(0);
    }
    let out = render(&ws);
    if out.chars().count() <= LABEL_MAX_CHARS {
        out
    } else {
        out.chars().take(LABEL_MAX_CHARS).collect()
    }
}

fn effect_phrase(effects: &[String], lang: &str) -> Option<String> {
    if effects.is_empty() {
        return None;
    }
    let names: Vec<&str> = effects
        .iter()
        .map(|e| match (e.as_str(), lang.starts_with("ko")) {
            ("fs", true) => "파일 I/O",
            ("git", true) => "Git 명령",
            ("proc", true) => "프로세스 실행",
            ("net", true) => "네트워크 호출",
            ("state", true) => "상태 갱신",
            ("fs", false) => "file I/O",
            ("git", false) => "git commands",
            ("proc", false) => "process spawn",
            ("net", false) => "network calls",
            ("state", false) => "state writes",
            _ => "side effects",
        })
        .collect();
    Some(names.join(", "))
}

/// Use a short leading doc comment as the label. Long doc sentences are left to the
/// name-based heuristic so labels stay specific instead of becoming cut-off prose.
pub(crate) fn doc_label(doc: &str) -> Option<String> {
    let first = doc.lines().next()?.trim().trim_start_matches('#').trim();
    let sentence = first
        .split(['.', '!', '?', '。', '！', '？'])
        .next()?
        .trim()
        .trim_end_matches([':', ',', ';'])
        .trim();
    let chars = sentence.chars().count();
    if chars < 4 || chars > LABEL_HARD_MAX_CHARS || is_banned_label(sentence) {
        return None;
    }
    Some(sentence.to_string())
}

pub fn l1_label(root: &WorkspaceSymbol, member_count: usize, digest: &L1Digest, lang: &str) -> (String, String) {
    let ws: Vec<String> = words(&root.name);
    let ko = lang.starts_with("ko");
    let label = if let Some(doc) = digest.doc.as_deref().and_then(doc_label) {
        doc
    } else {
        match ws.split_first() {
            Some((verb, rest)) if ko && verb_ko(verb).is_some() => {
                let mut obj: Vec<String> = rest.to_vec();
                if obj.is_empty() {
                    if let Some(p) = &root.parent_name {
                        obj = words(p);
                    }
                }
                fit_label(&obj, verb_ko(verb))
            }
            _ => {
                let mut parts = ws.clone();
                if parts.len() == 1 {
                    if let Some(p) = &root.parent_name {
                        let mut pw = words(p);
                        pw.extend(parts);
                        parts = pw;
                    }
                }
                fit_label(&parts, None)
            }
        }
    };

    let absorbed = member_count.saturating_sub(1);
    let effects = effect_phrase(&digest.effects, lang);
    let summary = if let Some(doc) = digest.doc.as_deref().filter(|d| d.chars().count() >= 8) {
        let doc: String = doc.chars().take(160).collect();
        match effects {
            Some(e) if ko => format!("{doc} (부수효과: {e})"),
            Some(e) => format!("{doc} (side effects: {e})"),
            None => doc,
        }
    } else if ko {
        let mut s = format!("`{}` 진입점", root.signature.chars().take(90).collect::<String>());
        if absorbed > 0 {
            s.push_str(&format!(", 내부 헬퍼 {absorbed}개 흡수"));
        }
        if !digest.calls_out.is_empty() {
            s.push_str(&format!(
                ", {} 호출",
                digest.calls_out.iter().take(3).cloned().collect::<Vec<_>>().join("/")
            ));
        }
        if let Some(e) = effects {
            s.push_str(&format!(" · 부수효과: {e}"));
        }
        s.push('.');
        s
    } else {
        let mut s = format!("Entry `{}`", root.signature.chars().take(90).collect::<String>());
        if absorbed > 0 {
            s.push_str(&format!(", absorbs {absorbed} internal helper(s)"));
        }
        if !digest.calls_out.is_empty() {
            s.push_str(&format!(
                ", calls {}",
                digest.calls_out.iter().take(3).cloned().collect::<Vec<_>>().join("/")
            ));
        }
        if let Some(e) = effects {
            s.push_str(&format!(" · side effects: {e}"));
        }
        s.push('.');
        s
    };
    (label, summary)
}

pub fn types_label(members: &[&WorkspaceSymbol], lang: &str) -> (String, String) {
    let first = members.first().map(|s| s.name.as_str()).unwrap_or("types");
    let names: Vec<&str> = members.iter().take(5).map(|s| s.name.as_str()).collect();
    let file = members
        .first()
        .map(|s| s.path.rsplit('/').next().unwrap_or(&s.path).to_string())
        .unwrap_or_default();
    if lang.starts_with("ko") {
        let label = if members.len() > 1 {
            fit_label(&[first.to_string()], Some(&format!("외 {}종 정의", members.len() - 1)))
        } else {
            fit_label(&[first.to_string()], Some("타입 정의"))
        };
        (label, format!("{file}의 타입 정의: {}.", names.join(", ")))
    } else {
        let label = fit_label(&[first.to_string(), "types".to_string()], None);
        (label, format!("Type definitions in {file}: {}.", names.join(", ")))
    }
}

/// Most frequent string (ties → lexicographically smallest).
pub fn dominant<'a>(items: impl IntoIterator<Item = &'a str>) -> String {
    let mut counts: BTreeMap<&str, u32> = BTreeMap::new();
    for i in items {
        *counts.entry(i).or_insert(0) += 1;
    }
    counts
        .into_iter()
        .max_by(|a, b| a.1.cmp(&b.1).then(b.0.cmp(a.0)))
        .map(|(s, _)| s.to_string())
        .unwrap_or_default()
}

pub fn slug(s: &str) -> String {
    let out: String = s
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c.to_ascii_lowercase() } else { '_' })
        .collect();
    let trimmed = out.trim_matches('_');
    let short: String = trimmed.chars().take(32).collect();
    if short.is_empty() { "node".to_string() } else { short }
}

fn file_stem(path: &str) -> String {
    let file = path.rsplit('/').next().unwrap_or(path);
    let stem = file.split('.').next().unwrap_or(file);
    if matches!(stem, "mod" | "index" | "lib" | "main" | "__init__") {
        path.rsplit('/').nth(1).unwrap_or(stem).to_string()
    } else {
        stem.to_string()
    }
}

/// Name of the area covering `paths`: the deepest directory shared by most of them.
pub fn area_name(paths: &[&str]) -> String {
    let dirs: Vec<&str> = paths
        .iter()
        .map(|p| p.rsplit_once('/').map(|(d, _)| d).unwrap_or(""))
        .collect();
    let dom = dominant(dirs.iter().copied());
    let last = dom.rsplit('/').next().unwrap_or(&dom);
    if last.is_empty() || last == "src" {
        // fall back to the dominant file stem
        let stems: Vec<String> = paths.iter().map(|p| file_stem(p)).collect();
        dominant(stems.iter().map(String::as_str))
    } else {
        last.to_string()
    }
}

/// Heuristic L2/L3 label: dominant verb + noun across member root symbols, scoped by file/dir.
pub fn group_label(
    children: &[&SemanticNode],
    root_names: &[&str],
    paths: &[&str],
    level: SemanticLevel,
    lang: &str,
) -> (String, String) {
    let ko = lang.starts_with("ko");
    let mut verb_counts: BTreeMap<String, u32> = BTreeMap::new();
    let mut noun_counts: BTreeMap<String, u32> = BTreeMap::new();
    for name in root_names {
        let ws = words(name);
        for (i, w) in ws.iter().enumerate() {
            if w.len() < 3 || STOP_WORDS.contains(&w.as_str()) || w.chars().all(|c| c.is_ascii_digit()) {
                continue;
            }
            if i == 0 && verb_ko(w).is_some() {
                *verb_counts.entry(w.clone()).or_insert(0) += 1;
            } else if verb_ko(w).is_none() {
                *noun_counts.entry(w.clone()).or_insert(0) += 1;
            }
        }
    }
    let top = |m: &BTreeMap<String, u32>| {
        m.iter()
            .max_by(|a, b| a.1.cmp(b.1).then(b.0.cmp(a.0)))
            .map(|(k, _)| k.clone())
    };
    let scope_name = match level {
        SemanticLevel::L3 => area_name(paths),
        _ => {
            let stems: Vec<String> = paths.iter().map(|p| file_stem(p)).collect();
            dominant(stems.iter().map(String::as_str))
        }
    };
    let noun = top(&noun_counts).unwrap_or_else(|| scope_name.clone());
    let verb = top(&verb_counts);
    // Domains (L3) read better as their two dominant nouns than as a single verb phrase.
    let second_noun = {
        let mut ranked: Vec<(&String, &u32)> = noun_counts.iter().collect();
        ranked.sort_by(|a, b| b.1.cmp(a.1).then(a.0.cmp(b.0)));
        ranked.get(1).map(|(k, _)| (*k).clone())
    };
    let label = match (level, second_noun) {
        (SemanticLevel::L3, Some(n2)) if n2 != noun => {
            let joined = format!("{noun}·{n2}");
            if joined.chars().count() <= LABEL_MAX_CHARS {
                Some(joined)
            } else {
                None
            }
        }
        _ => None,
    };
    let label = label.unwrap_or_else(|| match (ko, verb.as_deref()) {
        (true, Some(v)) => fit_label(&[noun.clone()], verb_ko(v)),
        (false, Some(v)) => fit_label(&[v.to_string(), noun.clone()], None),
        (true, None) if level == SemanticLevel::L3 => fit_label(&[scope_name.clone()], Some("영역")),
        (true, None) => fit_label(&[scope_name.clone(), noun.clone()], None),
        (false, None) => fit_label(&[scope_name.clone(), noun.clone()], None),
    });
    let label = if label.trim().is_empty() || is_banned_label(&label) {
        fit_label(&[scope_name.clone()], None)
    } else {
        label
    };
    let child_labels: Vec<&str> = children.iter().take(4).map(|c| c.label.as_str()).collect();
    let mut files: Vec<String> = paths.iter().map(|p| p.rsplit('/').next().unwrap_or(p).to_string()).collect();
    files.sort();
    files.dedup();
    let files_str = files.iter().take(3).cloned().collect::<Vec<_>>().join(", ");
    let summary = if ko {
        format!(
            "{}개 하위 묶음({}) · 주요 파일: {}.",
            children.len(),
            child_labels.join(" / "),
            files_str
        )
    } else {
        format!(
            "{} sub-groups ({}) · key files: {}.",
            children.len(),
            child_labels.join(" / "),
            files_str
        )
    };
    (label, summary)
}

/// Heuristic roll-up edge label from the most-called underlying target symbol.
pub fn edge_label(targets: &BTreeMap<String, u32>, lang: &str) -> String {
    let top = targets
        .iter()
        .max_by(|a, b| a.1.cmp(b.1).then(b.0.cmp(a.0)))
        .map(|(k, _)| k.as_str())
        .unwrap_or("call");
    if lang.starts_with("ko") {
        let ws = words(top);
        match ws.split_first() {
            Some((v, rest)) if verb_ko(v).is_some() && !rest.is_empty() => {
                fit_label(rest, Some(&format!("{} 요청", verb_ko(v).unwrap_or("호출"))))
            }
            _ => fit_label(&[top.to_string()], Some("호출")),
        }
    } else {
        fit_label(&["calls".to_string(), top.to_string()], None)
    }
}

/// First `max_lines` lines of a body, capped at `max_chars`.
pub fn snippet(body: &str, max_lines: usize, max_chars: usize) -> String {
    let mut out = String::new();
    for line in body.lines().take(max_lines) {
        if out.len() + line.len() + 1 > max_chars {
            break;
        }
        out.push_str(line);
        out.push('\n');
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn splits_identifiers() {
        assert_eq!(words("build_branch_graph"), vec!["build", "branch", "graph"]);
        assert_eq!(words("findFallbackWorker"), vec!["find", "fallback", "worker"]);
        assert_eq!(words("HTTPServer"), vec!["http", "server"]);
    }

    #[test]
    fn rejects_vague_labels() {
        assert!(is_banned_label("기타 처리"));
        assert!(is_banned_label("Core logic"));
        assert!(validate_label("유틸리티 모음").is_none());
        assert_eq!(validate_label(" 대체 워커 탐색 ").as_deref(), Some("대체 워커 탐색"));
        assert!(validate_label("this label is definitely far too long for the limit").is_none());
    }

    #[test]
    fn doc_label_uses_short_specific_comments_only() {
        assert_eq!(doc_label("설정 파일 저장").as_deref(), Some("설정 파일 저장"));
        assert_eq!(doc_label("# 설정을 읽어 반환.").as_deref(), Some("설정을 읽어 반환"));
        assert!(doc_label("Returns the configured hub port, if any").is_none());
        assert!(doc_label("기타 처리").is_none());
        assert!(doc_label("ab").is_none());
    }

    #[test]
    fn fit_label_respects_limit() {
        let l = fit_label(
            &["worker".into(), "fallback".into(), "chain".into()],
            Some("탐색"),
        );
        assert!(l.chars().count() <= LABEL_MAX_CHARS, "{l}");
        assert!(l.ends_with("탐색"));
    }
}
