use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::OnceLock;

use dashmap::DashMap;

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct WorktreeInfo {
    pub branch_name: Option<String>,
    pub worktree_path: Option<String>,
    pub is_worktree: bool,
}

static WORKTREE_CACHE: OnceLock<DashMap<PathBuf, WorktreeInfo>> = OnceLock::new();

fn cache() -> &'static DashMap<PathBuf, WorktreeInfo> {
    WORKTREE_CACHE.get_or_init(DashMap::new)
}

fn run_git(cwd: &Path, args: &[&str]) -> Option<String> {
    let output = Command::new("git")
        .args(args)
        .current_dir(cwd)
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    let text = String::from_utf8(output.stdout).ok()?;
    let trimmed = text.trim();
    if trimmed.is_empty() {
        None
    } else {
        Some(trimmed.to_string())
    }
}

fn resolve_git_path(cwd: &Path, raw: &str) -> PathBuf {
    let p = Path::new(raw);
    let abs = if p.is_absolute() {
        p.to_path_buf()
    } else {
        cwd.join(p)
    };
    abs.canonicalize().unwrap_or(abs)
}

pub fn detect_worktree(cwd: &Path) -> WorktreeInfo {
    if !cwd.exists() || !cwd.is_dir() {
        return WorktreeInfo::default();
    }
    let key = cwd.canonicalize().unwrap_or_else(|_| cwd.to_path_buf());
    if let Some(cached) = cache().get(&key) {
        return cached.value().clone();
    }

    let Some(toplevel_raw) = run_git(&key, &["rev-parse", "--show-toplevel"]) else {
        let info = WorktreeInfo::default();
        cache().insert(key, info.clone());
        return info;
    };

    let toplevel = PathBuf::from(&toplevel_raw);
    let canonical_toplevel = toplevel.canonicalize().unwrap_or(toplevel);
    let worktree_path = Some(canonical_toplevel.to_string_lossy().to_string());

    let branch_name = match run_git(&key, &["rev-parse", "--abbrev-ref", "HEAD"]) {
        Some(b) if b != "HEAD" => Some(b),
        _ => run_git(&key, &["rev-parse", "--short", "HEAD"]),
    };

    let is_worktree = match (
        run_git(&key, &["rev-parse", "--git-dir"]),
        run_git(&key, &["rev-parse", "--git-common-dir"]),
    ) {
        (Some(git_dir), Some(common_dir)) => {
            resolve_git_path(&key, &git_dir) != resolve_git_path(&key, &common_dir)
        }
        _ => false,
    };

    let info = WorktreeInfo {
        branch_name,
        worktree_path,
        is_worktree,
    };
    cache().insert(key, info.clone());
    info
}

fn is_rejected_project_root(path: &Path, allow_tmp: bool) -> bool {
    if path.parent().is_none() {
        return true;
    }
    if let Some(home) = std::env::var_os("HOME").or_else(|| std::env::var_os("USERPROFILE")) {
        let home_path = PathBuf::from(home);
        let home_canon = home_path.canonicalize().unwrap_or(home_path);
        if path == home_canon {
            return true;
        }
    }
    if !allow_tmp {
        for prefix in ["/tmp", "/private/tmp", "/var", "/private/var"] {
            let p = Path::new(prefix);
            if path == p || path.starts_with(p) {
                return true;
            }
        }
    }
    false
}

fn find_pineburst_worktrees_parent(dir: &Path) -> Option<PathBuf> {
    for ancestor in dir.ancestors() {
        if ancestor.file_name().and_then(|s| s.to_str()) == Some(".pineburst-worktrees") {
            return ancestor.parent().map(Path::to_path_buf);
        }
    }
    None
}

fn find_nested_config_root(dir: &Path, stop_at: Option<&Path>, allow_tmp: bool) -> Option<PathBuf> {
    for ancestor in dir.ancestors() {
        if is_rejected_project_root(ancestor, allow_tmp) {
            break;
        }
        if ancestor.join(".pineburst.json").is_file() {
            return Some(ancestor.to_path_buf());
        }
        if let Some(stop) = stop_at {
            if ancestor == stop {
                break;
            }
        }
    }
    None
}

pub fn normalize_project_root(raw: &Path) -> Option<PathBuf> {
    let allow_tmp = std::env::var("PINEBURST_ALLOW_TMP_PROJECTS")
        .ok()
        .is_some_and(|v| v.trim() == "1");
    normalize_project_root_with_opts(raw, allow_tmp)
}

pub fn normalize_project_root_with_opts(raw: &Path, allow_tmp: bool) -> Option<PathBuf> {
    if !raw.exists() {
        return None;
    }
    let canon = raw.canonicalize().ok()?;
    let dir = if canon.is_file() {
        canon.parent()?.to_path_buf()
    } else {
        canon
    };

    if is_rejected_project_root(&dir, allow_tmp) {
        return None;
    }

    if let Some(parent_repo) = find_pineburst_worktrees_parent(&dir) {
        let resolved = parent_repo.canonicalize().unwrap_or(parent_repo);
        if !is_rejected_project_root(&resolved, allow_tmp) {
            return Some(resolved);
        }
        return None;
    }

    if let Some(toplevel_raw) = run_git(&dir, &["rev-parse", "--show-toplevel"]) {
        let toplevel = resolve_git_path(&dir, &toplevel_raw);
        if let (Some(git_dir_raw), Some(common_dir_raw)) = (
            run_git(&dir, &["rev-parse", "--git-dir"]),
            run_git(&dir, &["rev-parse", "--git-common-dir"]),
        ) {
            let git_dir = resolve_git_path(&dir, &git_dir_raw);
            let common_dir = resolve_git_path(&dir, &common_dir_raw);
            if git_dir != common_dir {
                let main_repo = if common_dir.file_name().and_then(|s| s.to_str()) == Some(".git") {
                    common_dir.parent().map(Path::to_path_buf)
                } else {
                    run_git(&common_dir, &["rev-parse", "--show-toplevel"])
                        .map(|t| resolve_git_path(&common_dir, &t))
                }
                .unwrap_or_else(|| toplevel.clone());
                if !is_rejected_project_root(&main_repo, allow_tmp) {
                    return Some(main_repo);
                }
                return None;
            }
        }

        if let Some(nested) = find_nested_config_root(&dir, Some(&toplevel), allow_tmp) {
            return Some(nested);
        }
        if !is_rejected_project_root(&toplevel, allow_tmp) {
            return Some(toplevel);
        }
        return None;
    }

    if let Some(nested) = find_nested_config_root(&dir, None, allow_tmp) {
        return Some(nested);
    }

    Some(dir)
}

#[cfg(test)]
mod tests {
    use super::*;
    use uuid::Uuid;

    fn git(cwd: &Path, args: &[&str]) {
        let out = Command::new("git")
            .args(args)
            .current_dir(cwd)
            .output()
            .expect("run git");
        assert!(
            out.status.success(),
            "git {:?} failed: {}",
            args,
            String::from_utf8_lossy(&out.stderr)
        );
    }

    #[test]
    fn detect_worktree_main_and_linked_and_non_git() {
        let base = std::env::temp_dir().join(format!("pineburst-wt-test-{}", Uuid::new_v4()));
        let non_git = base.join("non_git");
        let main_repo = base.join("main_repo");
        let linked_wt = base.join("linked_wt");
        std::fs::create_dir_all(&non_git).unwrap();
        std::fs::create_dir_all(&main_repo).unwrap();

        let non_git_info = detect_worktree(&non_git);
        assert_eq!(non_git_info, WorktreeInfo::default());

        git(&main_repo, &["init", "-b", "main"]);
        git(&main_repo, &["config", "user.email", "test@example.com"]);
        git(&main_repo, &["config", "user.name", "Test"]);
        std::fs::write(main_repo.join("README.md"), "hello\n").unwrap();
        git(&main_repo, &["add", "README.md"]);
        git(&main_repo, &["commit", "-m", "init"]);

        let main_info = detect_worktree(&main_repo);
        assert_eq!(main_info.branch_name.as_deref(), Some("main"));
        assert!(!main_info.is_worktree);
        assert_eq!(
            main_info.worktree_path.as_deref(),
            Some(
                main_repo
                    .canonicalize()
                    .unwrap()
                    .to_string_lossy()
                    .as_ref()
            )
        );

        git(
            &main_repo,
            &[
                "worktree",
                "add",
                "-b",
                "feat/alpha",
                linked_wt.to_str().unwrap(),
            ],
        );
        let wt_info = detect_worktree(&linked_wt);
        assert_eq!(wt_info.branch_name.as_deref(), Some("feat/alpha"));
        assert!(wt_info.is_worktree);
        assert_eq!(
            wt_info.worktree_path.as_deref(),
            Some(
                linked_wt
                    .canonicalize()
                    .unwrap()
                    .to_string_lossy()
                    .as_ref()
            )
        );

        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn normalize_project_root_rejects_invalid_and_merges_worktrees_and_nested_configs() {
        let base = std::env::temp_dir().join(format!("pineburst-norm-proj-{}", Uuid::new_v4()));
        let main_repo = base.join("main_repo");
        let sub_pkg = main_repo.join("packages").join("subapp");
        let sub_pkg_src = sub_pkg.join("src");
        let linked_wt = base.join("linked_wt");
        let internal_wt = main_repo.join(".pineburst-worktrees").join("worker-a");
        let non_git = base.join("plain_folder");
        std::fs::create_dir_all(&sub_pkg_src).unwrap();
        std::fs::create_dir_all(&non_git).unwrap();

        // Non-existent, /tmp, /var, and $HOME itself are rejected when allow_tmp = false
        assert_eq!(normalize_project_root_with_opts(&base.join("does-not-exist"), false), None);
        assert_eq!(normalize_project_root_with_opts(Path::new("/tmp"), false), None);
        assert_eq!(normalize_project_root_with_opts(Path::new("/var"), false), None);
        assert_eq!(normalize_project_root_with_opts(&non_git, false), None);
        if let Some(home) = std::env::var_os("HOME").or_else(|| std::env::var_os("USERPROFILE")) {
            let home_p = PathBuf::from(home);
            assert_eq!(normalize_project_root_with_opts(&home_p, false), None);
            assert_eq!(normalize_project_root_with_opts(&home_p, true), None);
        }

        // Non-git folder falls back to canonical dir when allow_tmp = true
        let canon_non_git = non_git.canonicalize().unwrap();
        assert_eq!(normalize_project_root_with_opts(&non_git, true), Some(canon_non_git));

        // Git main repo setup with committed .pineburst.json + nested subproject .pineburst.json
        git(&main_repo, &["init", "-b", "main"]);
        git(&main_repo, &["config", "user.email", "test@example.com"]);
        git(&main_repo, &["config", "user.name", "Test"]);
        std::fs::write(main_repo.join(".pineburst.json"), "{}\n").unwrap();
        std::fs::write(sub_pkg.join(".pineburst.json"), "{}\n").unwrap();
        std::fs::write(sub_pkg_src.join("main.rs"), "fn main() {}\n").unwrap();
        git(&main_repo, &["add", "."]);
        git(&main_repo, &["commit", "-m", "init"]);

        let canon_main = main_repo.canonicalize().unwrap();
        let canon_sub = sub_pkg.canonicalize().unwrap();

        // Main repo root resolves to main_repo
        assert_eq!(normalize_project_root_with_opts(&main_repo, true), Some(canon_main.clone()));
        // Nested folder with its own .pineburst.json resolves as independent root
        assert_eq!(
            normalize_project_root_with_opts(&sub_pkg_src.join("main.rs"), true),
            Some(canon_sub)
        );

        // Linked git worktree (external) merges into parent main_repo even though .pineburst.json exists in it
        git(
            &main_repo,
            &["worktree", "add", "-b", "feat/wt", linked_wt.to_str().unwrap()],
        );
        assert_eq!(
            normalize_project_root_with_opts(&linked_wt, true),
            Some(canon_main.clone())
        );

        // .pineburst-worktrees/* merges into parent main_repo
        git(
            &main_repo,
            &["worktree", "add", "-b", "pineburst/worker-a", internal_wt.to_str().unwrap()],
        );
        assert_eq!(
            normalize_project_root_with_opts(&internal_wt, true),
            Some(canon_main)
        );

        let _ = std::fs::remove_dir_all(&base);
    }
}
