//! Clean rollback is confined to Pineburst-managed linked worktrees.
use crate::state::HubState;
use std::{path::Path, process::Command};
fn git(path: &Path, args: &[&str]) -> Result<String, String> {
    let out = Command::new("git")
        .args(args)
        .current_dir(path)
        .output()
        .map_err(|e| e.to_string())?;
    if !out.status.success() {
        return Err(String::from_utf8_lossy(&out.stderr).trim().to_string());
    }
    Ok(String::from_utf8_lossy(&out.stdout).trim().to_string())
}
fn managed(state: &HubState, path: &Path) -> bool {
    let Ok(path) = path.canonicalize() else {
        return false;
    };
    let Ok(root) = state.workspace_root().canonicalize() else {
        return false;
    };
    path.starts_with(root.join(".pineburst-worktrees"))
        && path != root
        && path.join(".git").is_file()
        && crate::worktree::shares_repository(&root, &path)
}
pub fn record_base(state: &HubState, path: &Path) {
    if managed(state, path) {
        if let (Ok(key), Ok(base)) = (path.canonicalize(), git(path, &["rev-parse", "HEAD"])) {
            state.retry_bases.entry(key).or_insert(base);
        }
    }
}
pub fn reset_failed_attempt(state: &HubState, path: &Path) -> Result<String, String> {
    if !managed(state, path) {
        return Err("Clean rollback requires an isolated Pineburst worker worktree".into());
    }
    let key = path.canonicalize().map_err(|e| e.to_string())?;
    let base = state
        .retry_bases
        .get(&key)
        .map(|b| b.value().clone())
        .ok_or("Missing pre-attempt base commit; rollback refused")?;
    let diff = git(path, &["diff", "--stat", &base])?;
    let patch = git(path, &["diff", "--unified=2", &base])?;
    let untracked = git(path, &["ls-files", "--others", "--exclude-standard"])?;
    git(path, &["reset", "--hard", &base])?;
    git(path, &["clean", "-fd"])?;
    Ok(format!(
        "{diff}\n{}\nUntracked files removed:\n{untracked}",
        patch.chars().take(6000).collect::<String>()
    ))
}

pub fn summarize_diff(state: &HubState, path: &Path) -> String {
    let base = path
        .canonicalize()
        .ok()
        .and_then(|key| {
            state
                .retry_bases
                .get(&key)
                .map(|entry| entry.value().clone())
        })
        .unwrap_or_else(|| "HEAD".into());
    let diff = git(path, &["diff", &base, "--unified=2"]).unwrap_or_default();
    let names = git(path, &["ls-files", "--others", "--exclude-standard"]).unwrap_or_default();
    let mut summary = diff.chars().take(12000).collect::<String>();
    for file in names.lines().take(12) {
        let Ok(target) = path.join(file).canonicalize() else {
            continue;
        };
        let Ok(root) = path.canonicalize() else {
            continue;
        };
        if !target.starts_with(root) {
            continue;
        }
        if let Ok(content) = std::fs::read_to_string(target) {
            summary.push_str(&format!(
                "\nNew file {file}:\n{}",
                content.chars().take(3000).collect::<String>()
            ));
        }
    }
    summary.chars().take(18000).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn rollback_reverts_commits_index_and_untracked_but_refuses_main_checkout() {
        let root =
            std::env::temp_dir().join(format!("pineburst-rollback-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&root).unwrap();
        git(&root, &["init", "-b", "main"]).unwrap();
        git(&root, &["config", "user.email", "test@example.com"]).unwrap();
        git(&root, &["config", "user.name", "Test"]).unwrap();
        std::fs::write(root.join("base.txt"), "base").unwrap();
        git(&root, &["add", "base.txt"]).unwrap();
        git(&root, &["commit", "-m", "base"]).unwrap();
        let wt = root.join(".pineburst-worktrees/named");
        std::fs::create_dir_all(wt.parent().unwrap()).unwrap();
        git(
            &root,
            &["worktree", "add", "-b", "named", wt.to_str().unwrap()],
        )
        .unwrap();
        let state = HubState::new_with_registry_opts(
            root.clone(),
            0,
            crate::models::PineburstConfig::default(),
            false,
        );
        record_base(&state, &wt);
        std::fs::write(wt.join("base.txt"), "wrong commit").unwrap();
        git(&wt, &["add", "base.txt"]).unwrap();
        git(&wt, &["commit", "-m", "wrong"]).unwrap();
        std::fs::write(wt.join("base.txt"), "wrong stage").unwrap();
        git(&wt, &["add", "base.txt"]).unwrap();
        std::fs::write(wt.join("noise.txt"), "noise").unwrap();
        let summary = reset_failed_attempt(&state, &wt).unwrap();
        assert!(summary.contains("wrong stage"));
        assert_eq!(
            std::fs::read_to_string(wt.join("base.txt")).unwrap(),
            "base"
        );
        assert!(!wt.join("noise.txt").exists());
        assert!(git(&wt, &["status", "--porcelain"]).unwrap().is_empty());
        std::fs::write(root.join("keep.txt"), "user").unwrap();
        assert!(reset_failed_attempt(&state, &root).is_err());
        assert!(root.join("keep.txt").exists());
        let _ = std::fs::remove_dir_all(root);
    }
}
