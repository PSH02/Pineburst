//! Automatic execution safety: build concurrency and protected-path warnings.
use crate::{models::PulseAction, state::HubState};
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

pub fn protected_path_warning(state: &HubState, path: &str) -> Option<String> {
    let path = state.normalize_path(path);
    state
        .config
        .read()
        .unwrap()
        .gatekeeper
        .protected_paths
        .iter()
        .any(|p| path_matches_pattern(&path, p))
        .then(|| format!("Protected path: {path}. Review the minimal diff before landing."))
}
pub fn check_soft_lock_on_pulse(
    state: &HubState,
    agent: &str,
    path: &str,
    action: PulseAction,
) -> Option<String> {
    if action != PulseAction::Edit {
        return None;
    }
    let warning = protected_path_warning(state, path)?;
    if state.should_auto_post_board(Some(&format!("protected:{agent}:{path}")), 60) {
        state.post_board_message(
            "system",
            Some(agent.to_string()),
            warning.clone(),
            Some(path.to_string()),
        );
    }
    Some(warning)
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn paths_match_exact_directory_and_glob() {
        assert!(path_matches_pattern("src/a.rs", "src/"));
        assert!(path_matches_pattern("src/a.rs", "src/*.rs"));
        assert!(!path_matches_pattern("other/a.rs", "src/*.rs"));
    }
}
