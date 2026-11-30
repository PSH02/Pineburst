use std::io::{BufRead, BufReader, Read};
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::sync::{Arc, OnceLock};

use chrono::Utc;
use dashmap::DashMap;
use serde_json::json;
use uuid::Uuid;

use crate::models::{
    DiffStat, GitConfig, HubEvent, StreamChunk, StreamRun, StreamSource, StreamStatus, WorkerJob,
    WorkerJobStatus, WorkerStatus, WorktreeAvailability, WorktreeDiscardRequest, WorktreeLandMode,
    WorktreeLandRequest, WorktreeLandResponse, WorktreeLandStatus, WorktreePreflightRequest,
    WorktreePreflightResponse,
};
use crate::state::HubState;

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
                let main_repo =
                    if common_dir.file_name().and_then(|s| s.to_str()) == Some(".git") {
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

#[derive(Debug)]
pub enum LandingError {
    Invalid(String),
    Conflict(String),
}

impl std::fmt::Display for LandingError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Invalid(message) | Self::Conflict(message) => f.write_str(message),
        }
    }
}

type LandingResult<T> = Result<T, LandingError>;

fn invalid(err: impl std::fmt::Display) -> LandingError {
    LandingError::Invalid(err.to_string())
}

fn conflict(message: &str) -> LandingError {
    LandingError::Conflict(message.into())
}

fn git_command(cwd: &Path) -> Command {
    let mut git = Command::new("git");
    git.current_dir(cwd)
        .env_remove("GIT_INDEX_FILE")
        .env_remove("GIT_DIR")
        .env_remove("GIT_WORK_TREE")
        .env_remove("GIT_COMMON_DIR")
        .env_remove("GIT_OBJECT_DIRECTORY")
        .env_remove("GIT_ALTERNATE_OBJECT_DIRECTORIES")
        .args([
            "-c",
            "core.fsmonitor=false",
            "-c",
            "apply.ignoreWhitespace=false",
        ])
        .env("GIT_OPTIONAL_LOCKS", "0")
        .env("LC_ALL", "C");
    git
}

fn checked(output: Output) -> LandingResult<Vec<u8>> {
    if output.status.success() {
        Ok(output.stdout)
    } else {
        let stderr = String::from_utf8_lossy(&output.stderr);
        let stdout = String::from_utf8_lossy(&output.stdout);
        Err(invalid(format!(
            "Git failed ({}): {}{}",
            output.status, stderr, stdout
        )))
    }
}

fn git_bytes(cwd: &Path, args: &[&str]) -> LandingResult<Vec<u8>> {
    checked(git_command(cwd).args(args).output().map_err(invalid)?)
}

fn git_value(cwd: &Path, args: &[&str]) -> LandingResult<String> {
    Ok(String::from_utf8(git_bytes(cwd, args)?)
        .map_err(invalid)?
        .trim()
        .into())
}

fn git_path(cwd: &Path, flag: &str) -> LandingResult<PathBuf> {
    cwd.join(git_value(cwd, &["rev-parse", flag])?)
        .canonicalize()
        .map_err(invalid)
}

pub(crate) fn shares_repository(root: &Path, worktree: &Path) -> bool {
    let (Ok(root_common), Ok(tree_common), Ok(tree_root)) = (
        git_path(root, "--git-common-dir"),
        git_path(worktree, "--git-common-dir"),
        git_path(worktree, "--show-toplevel"),
    ) else {
        return false;
    };
    root_common == tree_common && tree_root == worktree
}

pub fn validate_managed_worktree(root: &Path, path: &str) -> LandingResult<PathBuf> {
    let root = root.canonicalize().map_err(invalid)?;
    let path = root.join(path).canonicalize().map_err(invalid)?;
    let managed = root.join(".pineburst-worktrees");
    if path.parent() != Some(&managed) || !path.is_dir() || !path.join(".git").is_file() {
        return Err(invalid(
            "Expected a linked worktree directly under .pineburst-worktrees",
        ));
    }
    let common = git_path(&root, "--git-common-dir")?;
    let git_dir = git_path(&path, "--git-dir")?;
    if git_path(&root, "--show-toplevel")? != root
        || git_path(&path, "--show-toplevel")? != path
        || git_path(&path, "--git-common-dir")? != common
        || git_dir.parent() != Some(common.join("worktrees").as_path())
    {
        return Err(invalid("Worktree is outside the workspace Git repository"));
    }
    let registered = std::fs::read_to_string(git_dir.join("gitdir")).map_err(invalid)?;
    if git_dir
        .join(registered.trim())
        .canonicalize()
        .map_err(invalid)?
        != path.join(".git")
    {
        return Err(invalid(
            "Worktree registration does not match the requested directory",
        ));
    }
    Ok(path)
}

struct LandingTemp(PathBuf);

impl LandingTemp {
    fn create() -> LandingResult<Self> {
        let path = std::env::temp_dir().join(format!("pineburst-land-{}", Uuid::new_v4()));
        let mut builder = std::fs::DirBuilder::new();
        #[cfg(unix)]
        {
            use std::os::unix::fs::DirBuilderExt;
            builder.mode(0o700);
        }
        builder.create(&path).map_err(invalid)?;
        Ok(Self(path))
    }

    fn isolate_objects(&self, root: &Path) -> LandingResult<()> {
        let objects = self.0.join("objects");
        std::fs::create_dir_all(objects.join("info")).map_err(invalid)?;
        let real_objects = git_path(root, "--git-common-dir")?.join("objects");
        let mut alternate = real_objects.as_os_str().as_encoded_bytes().to_vec();
        if alternate.contains(&b'\n') {
            return Err(invalid(
                "Git object directory paths containing newlines are unsupported",
            ));
        }
        alternate.push(b'\n');
        std::fs::write(objects.join("info/alternates"), alternate).map_err(invalid)
    }

    fn git(&self, cwd: &Path) -> Command {
        let mut command = git_command(cwd);
        command.args(["-c", "core.splitIndex=false"]);
        let objects = self.0.join("objects");
        if objects.is_dir() {
            command.env("GIT_OBJECT_DIRECTORY", objects);
        }
        command
    }
}

impl Drop for LandingTemp {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn nul_fields(bytes: &[u8]) -> impl Iterator<Item = &[u8]> {
    bytes.split(|b| *b == 0)
}

fn status_paths(root: &Path, target: bool) -> LandingResult<Vec<String>> {
    let mut args = vec![
        "status",
        "--porcelain=v1",
        "-z",
        "--no-renames",
        "--untracked-files=all",
    ];
    if target {
        // Skip Pineburst's runtime files during untracked traversal. Tracked changes
        // to these paths still block squash.
        args.extend([
            "--",
            ".",
            ":(exclude,top).pineburst-worktrees",
            ":(exclude,top).pineburst/cache",
            ":(exclude,top).pineburst/reviews.json",
            ":(exclude,top).pineburst/board.json",
            ":(exclude,top).pineburst/worker-jobs.json",
            ":(exclude,top).pineburst/qa-history.json",
        ]);
    }
    let mut bytes = git_bytes(root, &args)?;
    if target {
        bytes.extend(git_bytes(
            root,
            &[
                "status",
                "--porcelain=v1",
                "-z",
                "--no-renames",
                "--untracked-files=no",
                "--",
                ":(top).pineburst-worktrees",
                ":(top).pineburst/cache",
                ":(top).pineburst/reviews.json",
            ],
        )?);
    }
    Ok(nul_fields(&bytes)
        .filter_map(|entry| entry.get(3..))
        .map(|path| String::from_utf8_lossy(path).into_owned())
        .collect())
}

fn snapshot(path: &Path, head: &str, temp: &LandingTemp) -> LandingResult<String> {
    let run = |args: &[&str]| {
        checked(
            temp.git(path)
                .env("GIT_INDEX_FILE", temp.0.join("snapshot-index"))
                .args(args)
                .output()
                .map_err(invalid)?,
        )
    };
    let index = git_path(path, "--git-dir")?.join("index");
    if index.is_file() {
        std::fs::copy(index, temp.0.join("snapshot-index")).map_err(invalid)?;
    } else {
        run(&["read-tree", head])?;
    }
    run(&["add", "-A", "--", "."])?;
    let tree = String::from_utf8(run(&["write-tree"])?).map_err(invalid)?;
    // The temporary commit is unreachable from refs and needs no user identity.
    let output = temp
        .git(path)
        .args([
            "-c",
            "user.name=Pineburst",
            "-c",
            "user.email=pineburst@localhost",
            "commit-tree",
            tree.trim(),
            "-p",
            head,
            "-m",
            "Pineburst worktree snapshot",
        ])
        .output()
        .map_err(invalid)?;
    Ok(String::from_utf8(checked(output)?)
        .map_err(invalid)?
        .trim()
        .into())
}

fn apply_command(root: &Path, patch: &Path, options: &[&str]) -> Command {
    let mut cmd = git_command(root);
    cmd.args(["apply", "--whitespace=nowarn"])
        .args(options)
        .arg("--")
        .arg(patch);
    cmd
}

struct LandingPlan {
    preview: WorktreePreflightResponse,
    target_head: String,
    snapshot: String,
    temp: LandingTemp,
}

impl LandingPlan {
    fn patch(&self) -> PathBuf {
        self.temp.0.join("changes.patch")
    }
}

fn prepare_landing(
    root: &Path,
    path: &Path,
    protected: &[String],
    isolate_objects: bool,
) -> LandingResult<LandingPlan> {
    let target_ref = git_value(root, &["symbolic-ref", "HEAD"])?;
    let target_branch = target_ref
        .strip_prefix("refs/heads/")
        .ok_or_else(|| invalid("Target HEAD must be on a local branch"))?
        .to_string();
    for cwd in [root, path] {
        if !git_bytes(cwd, &["ls-files", "--unmerged", "-z"])?.is_empty() {
            return Err(conflict(
                "Resolve existing unmerged index entries before landing",
            ));
        }
    }
    let target_git_dir = git_path(root, "--git-dir")?;
    if [
        "MERGE_HEAD",
        "CHERRY_PICK_HEAD",
        "REVERT_HEAD",
        "rebase-merge",
        "rebase-apply",
        "sequencer",
    ]
    .iter()
    .any(|entry| target_git_dir.join(entry).exists())
    {
        return Err(conflict(
            "Finish the Git operation in progress on the target before landing",
        ));
    }
    let source_branch = git_value(path, &["rev-parse", "--abbrev-ref", "HEAD"])?;
    let target_head = git_value(root, &["rev-parse", "HEAD"])?;
    let source_head = git_value(path, &["rev-parse", "HEAD"])?;
    let base = git_value(root, &["merge-base", &target_head, &source_head])?;
    let ahead_commits = git_value(
        root,
        &[
            "rev-list",
            "--count",
            &format!("{target_head}..{source_head}"),
        ],
    )?
    .parse()
    .map_err(invalid)?;
    let target_dirty_files = status_paths(root, true)?;
    let uncommitted_files = status_paths(path, false)?;
    let temp = LandingTemp::create()?;
    if isolate_objects {
        temp.isolate_objects(root)?;
    }
    let inspect = |args: &[&str]| checked(temp.git(root).args(args).output().map_err(invalid)?);
    let snapshot = if uncommitted_files.is_empty() {
        source_head
    } else {
        snapshot(path, &source_head, &temp)?
    };
    let changed = inspect(&[
        "diff",
        "--name-only",
        "--no-renames",
        "-z",
        &base,
        &snapshot,
        "--",
    ])?;
    let changed_files: Vec<_> = nul_fields(&changed)
        .filter(|p| !p.is_empty())
        .map(|p| String::from_utf8_lossy(p).into_owned())
        .collect();
    let stats = inspect(&[
        "diff",
        "--numstat",
        "-z",
        "--no-renames",
        &base,
        &snapshot,
        "--",
    ])?;
    let mut diff_stat = DiffStat {
        files_changed: changed_files.len() as u32,
        ..Default::default()
    };
    for line in nul_fields(&stats) {
        let mut fields = line.splitn(3, |b| *b == b'\t');
        let mut number = || {
            fields
                .next()
                .and_then(|s| std::str::from_utf8(s).ok())
                .and_then(|s| s.parse::<u32>().ok())
                .unwrap_or(0)
        };
        diff_stat.insertions = diff_stat.insertions.saturating_add(number());
        diff_stat.deletions = diff_stat.deletions.saturating_add(number());
    }
    diff_stat.total_lines = diff_stat.insertions.saturating_add(diff_stat.deletions);

    let merged = temp
        .git(root)
        .args([
            "merge-tree",
            "--write-tree",
            "--name-only",
            "-z",
            &target_head,
            &snapshot,
        ])
        .output()
        .map_err(invalid)?;
    let mut warning = None;
    let mut conflicts = Vec::new();
    let mut merged_tree = None;
    match merged.status.code() {
        Some(0) => {
            let oid = nul_fields(&merged.stdout).next().unwrap_or_default();
            merged_tree = Some(
                String::from_utf8(oid.to_vec())
                    .map_err(invalid)?
                    .trim()
                    .to_string(),
            );
        }
        Some(1) => {
            conflicts = nul_fields(&merged.stdout)
                .skip(1)
                .take_while(|p| !p.is_empty())
                .map(|p| String::from_utf8_lossy(p).into_owned())
                .collect();
            conflicts.sort();
            conflicts.dedup();
            if conflicts.is_empty() {
                return Err(invalid("Git reported conflicts without identifying files"));
            }
        }
        _ => {
            let error = String::from_utf8_lossy(&merged.stderr);
            if !error.contains("unknown option") || !error.contains("write-tree") {
                checked(merged)?;
                return Err(invalid("Unable to compute the merged tree"));
            }
            warning = Some(
                "Git lacks merge-tree --write-tree. Conflict detection uses patch applicability."
                    .into(),
            );
        }
    }
    let patch_base = if merged_tree.is_some() {
        &target_head
    } else {
        &base
    };
    let patch_tip = merged_tree.as_ref().unwrap_or(&snapshot);
    let applied_paths = inspect(&[
        "diff",
        "--raw",
        "--no-abbrev",
        "--no-renames",
        "-z",
        patch_base,
        patch_tip,
        "--",
    ])?;
    let mut touched = changed_files.clone();
    let mut has_gitlinks = false;
    let mut fields = nul_fields(&applied_paths);
    while let (Some(entry), Some(path)) = (fields.next(), fields.next()) {
        let mut modes = entry.split(|b| *b == b' ').take(2);
        has_gitlinks |= modes.any(|mode| mode == b":160000" || mode == b"160000");
        touched.push(String::from_utf8_lossy(path).into_owned());
    }
    touched.sort();
    touched.dedup();
    if touched
        .iter()
        .any(|p| p == ".pineburst-worktrees" || p.starts_with(".pineburst-worktrees/"))
    {
        return Err(invalid(
            "Changes to the managed worktree directory cannot be landed",
        ));
    }
    let protected_files_touched = touched
        .into_iter()
        .filter(|file| {
            protected
                .iter()
                .any(|pattern| crate::gatekeeper::path_matches_pattern(file, pattern))
        })
        .collect();
    let patch_file = temp.0.join("changes.patch");
    let patch = inspect(&[
        "diff",
        "--binary",
        "--no-renames",
        "--no-ext-diff",
        "--no-textconv",
        "--src-prefix=a/",
        "--dst-prefix=b/",
        patch_base,
        patch_tip,
        "--",
    ])?;
    let has_changes = !changed_files.is_empty() && !patch.is_empty();
    std::fs::write(&patch_file, &patch).map_err(invalid)?;
    if warning.is_some() && has_changes {
        let index = temp.0.join("target-index");
        checked(
            git_command(root)
                .env("GIT_INDEX_FILE", &index)
                .args(["read-tree", &target_head])
                .output()
                .map_err(invalid)?,
        )?;
        let check = apply_command(root, &patch_file, &["--check", "--cached"])
            .env("GIT_INDEX_FILE", &index)
            .output()
            .map_err(invalid)?;
        if !check.status.success() {
            let diagnostics = String::from_utf8_lossy(&check.stderr);
            conflicts = changed_files
                .iter()
                .filter(|path| {
                    diagnostics.lines().any(|line| {
                        line.starts_with(&format!("error: {path}:"))
                            || line.starts_with(&format!("error: patch failed: {path}:"))
                    })
                })
                .cloned()
                .collect();
            if conflicts.is_empty() {
                conflicts = changed_files.clone();
            }
        }
    }
    let target_dirty = !target_dirty_files.is_empty();
    let can_apply = |options: &[&str]| -> LandingResult<bool> {
        Ok(apply_command(root, &patch_file, options)
            .output()
            .map_err(invalid)?
            .status
            .success())
    };
    let mergeable = has_changes && conflicts.is_empty();
    let can_land_patch = mergeable && !has_gitlinks && can_apply(&["--check"])?;
    let can_land_squash = mergeable && !target_dirty && can_apply(&["--check", "--index"])?;
    Ok(LandingPlan {
        preview: WorktreePreflightResponse {
            worktree_path: path.to_string_lossy().into_owned(),
            default_commit_message: format!("Land {source_branch}"),
            source_branch,
            target_branch,
            target_dirty,
            target_dirty_files,
            has_changes,
            ahead_commits,
            uncommitted_files,
            changed_files,
            protected_files_touched,
            diff_stat,
            conflicts,
            can_land_squash,
            can_land_patch,
            warning,
            decision_summary: None,
        },
        target_head,
        snapshot,
        temp,
    })
}

fn apply_landing(
    root: &Path,
    plan: &LandingPlan,
    req: &WorktreeLandRequest,
    state: &HubState,
    run_id: &str,
) -> LandingResult<Option<String>> {
    let preview = &plan.preview;
    if preview.target_dirty
        && (req.mode == WorktreeLandMode::SquashMerge || req.allow_dirty_target != Some(true))
    {
        return Err(conflict("Target has existing changes"));
    }
    let can_land = match req.mode {
        WorktreeLandMode::SquashMerge => preview.can_land_squash,
        WorktreeLandMode::ApplyPatch => preview.can_land_patch,
        WorktreeLandMode::PushPr => preview.has_changes,
    };
    if !can_land {
        return Err(conflict("Worktree changes cannot be applied to the target"));
    }
    let patch = plan.patch();
    let target_ref = format!("refs/heads/{}", preview.target_branch);
    let ensure_same_target = || {
        if git_value(root, &["rev-parse", "HEAD"])? != plan.target_head
            || git_value(root, &["symbolic-ref", "HEAD"])? != target_ref
        {
            return Err(conflict("Target branch changed during landing"));
        }
        Ok(())
    };
    ensure_same_target()?;
    if req.mode == WorktreeLandMode::ApplyPatch {
        if req.allow_dirty_target != Some(true) && !status_paths(root, true)?.is_empty() {
            return Err(conflict("Target changed during landing"));
        }
        run_landing_git(
            state,
            run_id,
            "git apply",
            &mut apply_command(root, &patch, &[]),
        )?;
        return Ok(None);
    }

    if !status_paths(root, true)?.is_empty() {
        return Err(conflict("Target changed during landing"));
    }
    let message = req
        .commit_message
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or(&preview.default_commit_message);
    let result = run_landing_git(
        state,
        run_id,
        "git merge --squash",
        git_command(root).args(["merge", "--squash", "--no-overwrite-ignore", &plan.snapshot]),
    )
    .and_then(|()| ensure_same_target())
    .and_then(|()| {
        run_landing_git(
            state,
            run_id,
            "git commit",
            git_command(root).args(["commit", "-m", message]),
        )
    });
    if let Err(err) = result {
        ensure_same_target()
            .and_then(|()| {
                run_landing_git(
                    state,
                    run_id,
                    "git reset --merge",
                    git_command(root).args(["reset", "--merge", &plan.target_head]),
                )
            })
            .map_err(|rollback| {
                invalid(format!("{err}; could not roll back squash: {rollback}"))
            })?;
        return Err(err);
    }
    Ok(Some(git_value(root, &["rev-parse", "HEAD"])?))
}

fn cleanup_worktree(
    state: &HubState,
    root: &Path,
    path: &Path,
    delete_branch: bool,
) -> LandingResult<()> {
    let branch = git_value(path, &["rev-parse", "--abbrev-ref", "HEAD"])?;
    let target = git_value(root, &["rev-parse", "--abbrev-ref", "HEAD"])?;
    crate::watcher::with_worktree_unwatched(state, path, || {
        git_bytes(
            root,
            &[
                "worktree",
                "remove",
                "--force",
                "--",
                &path.to_string_lossy(),
            ],
        )
    })?;
    cache().retain(|key, _| !key.starts_with(path));
    // Removal unregisters the worktree. Prune may clean up other stale registrations.
    if let Err(err) = git_bytes(root, &["worktree", "prune"]) {
        tracing::warn!(%err, "Could not prune stale worktree registrations");
    }
    if delete_branch && branch.starts_with("pineburst/") && branch != target {
        if let Err(err) = git_bytes(root, &["branch", "-D", "--", &branch]) {
            tracing::warn!(%err, %branch, "Could not delete the worktree branch");
            return Err(err);
        }
    }
    Ok(())
}

fn matches_path(job: &WorkerJob, path: &Path) -> bool {
    job.worktree_path.as_deref().is_some_and(|candidate| {
        let candidate = Path::new(candidate);
        candidate == path
            || candidate
                .canonicalize()
                .is_ok_and(|resolved| resolved == path)
    })
}

fn latest_job(state: &HubState, path: &Path) -> Option<WorkerJob> {
    state
        .worker_jobs
        .iter()
        .filter(|job| matches_path(job, path))
        .map(|job| job.value().clone())
        .max_by(|a, b| {
            a.started_at
                .cmp(&b.started_at)
                .then_with(|| a.job_id.cmp(&b.job_id))
        })
}

fn worker_for_path(state: &HubState, path: &Path) -> Option<String> {
    state
        .workers
        .iter()
        .find(|worker| {
            path.file_name().is_some_and(|segment| {
                segment
                    == std::ffi::OsStr::new(&crate::worker_pool::sanitize_worktree_segment(
                        &worker.id,
                    ))
            })
        })
        .map(|worker| worker.id.clone())
}

fn ensure_idle(state: &HubState, path: &Path, worker_id: Option<&str>) -> LandingResult<()> {
    let active_job = state.worker_jobs.iter().any(|job| {
        matches_path(&job, path)
            && matches!(
                job.status,
                WorkerJobStatus::Running | WorkerJobStatus::Verifying
            )
    });
    let active_worker = state.workers.iter().any(|worker| {
        matches!(
            worker.status,
            WorkerStatus::Running | WorkerStatus::Verifying
        ) && (Some(worker.id.as_str()) == worker_id
            || path.file_name().is_some_and(|segment| {
                segment
                    == std::ffi::OsStr::new(&crate::worker_pool::sanitize_worktree_segment(
                        &worker.id,
                    ))
            }))
    });
    if active_job || active_worker {
        return Err(conflict("The worker is running or verifying"));
    }
    Ok(())
}

struct LandingTarget {
    root: PathBuf,
    path: PathBuf,
    worker_id: Option<String>,
    job_id: Option<String>,
}

impl LandingTarget {
    fn resolve(state: &HubState, req: &WorktreePreflightRequest) -> LandingResult<Self> {
        let root = state.workspace_root().canonicalize().map_err(invalid)?;
        let path = validate_managed_worktree(&root, &req.worktree_path)?;
        let job = latest_job(state, &path);
        if req
            .job_id
            .as_deref()
            .is_some_and(|id| job.as_ref().map(|job| job.job_id.as_str()) != Some(id))
        {
            return Err(conflict(
                "The supplied job is no longer the current job for this worktree",
            ));
        }
        let worker_id = job
            .as_ref()
            .map(|job| job.worker_id.clone())
            .or_else(|| worker_for_path(state, &path));
        if let Some(requested) = &req.worker_id {
            if worker_id.as_ref() != Some(requested) {
                return Err(invalid("The supplied worker does not own this worktree"));
            }
        }
        ensure_idle(state, &path, worker_id.as_deref())?;
        if job
            .as_ref()
            .and_then(|job| job.land_status)
            .is_some_and(|status| status != WorktreeLandStatus::Ready)
            || state.worktree_land_status.contains_key(&path)
        {
            return Err(conflict(
                "This worktree has already been landed or discarded",
            ));
        }
        Ok(Self {
            root,
            path,
            worker_id,
            job_id: job.map(|job| job.job_id),
        })
    }

    fn record(&self, state: &HubState, status: WorktreeLandStatus) {
        state.worktree_land_status.insert(self.path.clone(), status);
        // Earlier evidence cards can refer to the same set of accumulated changes.
        for mut entry in state.worker_jobs.iter_mut() {
            if matches_path(&entry, &self.path)
                && entry
                    .land_status
                    .is_none_or(|s| s == WorktreeLandStatus::Ready)
            {
                entry.land_status = Some(status);
                state.emit(HubEvent::WorkerJobUpdated(entry.value().clone()));
            }
        }
        state.save_worker_jobs();
        state.emit(HubEvent::WorktreeUpdated {
            worktree_path: self.path.to_string_lossy().into_owned(),
            status,
            job_id: self.job_id.clone(),
        });
    }
}

pub async fn worktree_availability(
    state: Arc<HubState>,
    req: WorktreePreflightRequest,
) -> LandingResult<WorktreeAvailability> {
    tokio::task::spawn_blocking(move || {
        let _operation = state.worktree_operations.lock().unwrap();
        let root = state.workspace_root().canonicalize().map_err(invalid)?;
        let requested = root.join(&req.worktree_path);
        let path = requested.canonicalize().unwrap_or(requested);
        let job = req
            .job_id
            .as_ref()
            .and_then(|id| {
                state
                    .worker_jobs
                    .get(id)
                    .filter(|job| matches_path(job, &path))
                    .map(|job| job.value().clone())
            })
            .or_else(|| latest_job(&state, &path));
        let current = latest_job(&state, &path);
        let status = job
            .as_ref()
            .and_then(|job| job.land_status)
            .or_else(|| state.worktree_land_status.get(&path).map(|status| *status))
            .unwrap_or(WorktreeLandStatus::Ready);
        let worker_id = job
            .as_ref()
            .map(|job| job.worker_id.clone())
            .or_else(|| worker_for_path(&state, &path));
        let available = status == WorktreeLandStatus::Ready
            && job.as_ref().map(|job| &job.job_id) == current.as_ref().map(|job| &job.job_id)
            && req
                .job_id
                .as_ref()
                .is_none_or(|id| job.as_ref().is_some_and(|job| &job.job_id == id))
            && req
                .worker_id
                .as_ref()
                .is_none_or(|id| worker_id.as_ref() == Some(id))
            && ensure_idle(&state, &path, worker_id.as_deref()).is_ok()
            && validate_managed_worktree(&root, &req.worktree_path).is_ok();
        Ok(WorktreeAvailability {
            available,
            status,
            worker_id,
            verified: job.as_ref().is_some_and(|job| job.verified),
            job_id: job.map(|job| job.job_id),
        })
    })
    .await
    .map_err(invalid)?
}

pub async fn preflight_worktree(
    state: Arc<HubState>,
    req: WorktreePreflightRequest,
) -> LandingResult<WorktreePreflightResponse> {
    tokio::task::spawn_blocking(move || {
        let _operation = state.worktree_operations.lock().unwrap();
        let target = LandingTarget::resolve(&state, &req)?;
        let protected = state
            .config
            .read()
            .unwrap()
            .gatekeeper
            .protected_paths
            .clone();
        let mut preview = prepare_landing(&target.root, &target.path, &protected, true)?.preview;
        preview.decision_summary = crate::reviews::build_decision_summary(
            &state,
            &crate::models::DecisionCardRequest {
                worktree_path: Some(target.path.to_string_lossy().into_owned()),
                job_id: target.job_id.clone(),
                worker_id: target.worker_id.clone(),
            },
        )
        .ok();
        Ok(preview)
    })
    .await
    .map_err(invalid)?
}

fn stream_line(state: &HubState, run_id: &str, line: impl Into<String>) {
    state.append_stream_chunk(StreamChunk {
        run_id: run_id.into(),
        stream: StreamSource::System,
        line: line.into(),
        timestamp: Utc::now(),
    });
}

fn stream_git_output(
    state: &HubState,
    run_id: &str,
    reader: impl Read,
    stream: StreamSource,
) -> std::io::Result<Vec<u8>> {
    let mut reader = BufReader::new(reader);
    let mut output = Vec::new();
    let mut line = Vec::new();
    while reader.read_until(b'\n', &mut line)? != 0 {
        state.append_stream_chunk(StreamChunk {
            run_id: run_id.to_owned(),
            stream,
            line: String::from_utf8_lossy(&line)
                .trim_end_matches(['\r', '\n'])
                .into(),
            timestamp: Utc::now(),
        });
        output.extend_from_slice(&line);
        line.clear();
    }
    Ok(output)
}

fn run_landing_git(
    state: &HubState,
    run_id: &str,
    description: &str,
    command: &mut Command,
) -> LandingResult<()> {
    stream_line(state, run_id, description);
    let mut child = command
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(invalid)?;
    let stdout = child.stdout.take().expect("Git stdout is piped");
    let stderr = child.stderr.take().expect("Git stderr is piped");
    std::thread::scope(|scope| {
        let stdout = scope.spawn(|| stream_git_output(state, run_id, stdout, StreamSource::Stdout));
        let stderr = scope.spawn(|| stream_git_output(state, run_id, stderr, StreamSource::Stderr));
        let status = child.wait().map_err(invalid)?;
        let stdout = stdout
            .join()
            .expect("Git stdout reader panicked")
            .map_err(invalid)?;
        let stderr = stderr
            .join()
            .expect("Git stderr reader panicked")
            .map_err(invalid)?;
        checked(Output {
            status,
            stdout,
            stderr,
        })
        .map(|_| ())
    })
}

#[derive(Debug, Clone, serde::Serialize)]
pub struct EnsureBranchResult {
    pub branch: String,
    pub base_branch: String,
    pub created: bool,
    pub switched: bool,
    pub message: String,
}

fn slugify_branch_part(raw: &str) -> String {
    let mut out = String::new();
    let mut prev_dash = false;
    for ch in raw.chars() {
        let lower = ch.to_ascii_lowercase();
        if lower.is_ascii_alphanumeric() {
            out.push(lower);
            prev_dash = false;
        } else if !prev_dash && !out.is_empty() {
            out.push('-');
            prev_dash = true;
        }
        if out.len() >= 48 {
            break;
        }
    }
    let trimmed = out.trim_matches('-').to_string();
    if trimmed.is_empty() {
        format!("task-{}", Utc::now().format("%Y%m%d-%H%M%S"))
    } else {
        trimmed
    }
}

pub fn ensure_feature_branch(
    workspace_root: &Path,
    cfg: &GitConfig,
    branch_name: Option<&str>,
    task: Option<&str>,
) -> Result<EnsureBranchResult, String> {
    let current = git_value(workspace_root, &["rev-parse", "--abbrev-ref", "HEAD"])
        .map_err(|e| format!("failed to read current branch: {e}"))?;
    let is_base = cfg
        .base_branches
        .iter()
        .any(|b| b.eq_ignore_ascii_case(current.trim()));

    if !is_base && current.trim() != "HEAD" && branch_name.is_none() {
        return Ok(EnsureBranchResult {
            branch: current.clone(),
            base_branch: current,
            created: false,
            switched: false,
            message: "Already on a non-base branch.".to_string(),
        });
    }

    let prefix = if cfg.branch_prefix.trim().is_empty() {
        "pine/"
    } else {
        cfg.branch_prefix.trim()
    };
    let target = match branch_name.map(str::trim).filter(|s| !s.is_empty()) {
        Some(name) => {
            if name.starts_with(prefix) || name.contains('/') {
                name.to_string()
            } else {
                format!("{prefix}{}", slugify_branch_part(name))
            }
        }
        None => {
            let slug = slugify_branch_part(task.unwrap_or("work"));
            format!("{prefix}{slug}")
        }
    };

    if current.trim() == target {
        return Ok(EnsureBranchResult {
            branch: target,
            base_branch: current,
            created: false,
            switched: false,
            message: "Already on target branch.".to_string(),
        });
    }

    let exists = Command::new("git")
        .args(["show-ref", "--verify", "--quiet", &format!("refs/heads/{target}")])
        .current_dir(workspace_root)
        .status()
        .map(|s| s.success())
        .unwrap_or(false);

    let output = if exists {
        Command::new("git")
            .args(["checkout", &target])
            .current_dir(workspace_root)
            .output()
    } else {
        Command::new("git")
            .args(["checkout", "-b", &target])
            .current_dir(workspace_root)
            .output()
    }
    .map_err(|e| format!("failed to run git checkout: {e}"))?;

    if !output.status.success() {
        let err = String::from_utf8_lossy(&output.stderr).trim().to_string();
        return Err(format!("git checkout failed: {err}"));
    }

    Ok(EnsureBranchResult {
        branch: target.clone(),
        base_branch: current,
        created: !exists,
        switched: true,
        message: if exists {
            format!("Switched to existing branch {target}.")
        } else {
            format!("Created and switched to branch {target}.")
        },
    })
}

fn push_worktree_and_open_pr(
    root: &Path,
    worktree_path: &Path,
    req: &WorktreeLandRequest,
    pr_automerge_default: bool,
    state: &HubState,
    run_id: &str,
) -> LandingResult<(String, Option<String>, Option<String>)> {
    let source_branch = git_value(worktree_path, &["rev-parse", "--abbrev-ref", "HEAD"])?;
    let target_branch = git_value(root, &["rev-parse", "--abbrev-ref", "HEAD"])?;
    if source_branch == "HEAD" || source_branch == target_branch {
        return Err(conflict("Worktree is not on a separate branch to push"));
    }

    let dirty = status_paths(worktree_path, true)?;
    let title = req
        .commit_message
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("Pineburst worker changes")
        .to_string();

    if !dirty.is_empty() {
        let mut add_cmd = Command::new("git");
        add_cmd.args(["add", "-A"]).current_dir(worktree_path);
        run_landing_git(state, run_id, "git add -A", &mut add_cmd)?;

        let mut commit_cmd = Command::new("git");
        commit_cmd
            .args(["commit", "-m", &title])
            .current_dir(worktree_path);
        run_landing_git(state, run_id, "git commit", &mut commit_cmd)?;
    }

    let head_commit = git_value(worktree_path, &["rev-parse", "--short", "HEAD"])?;
    let mut push_cmd = Command::new("git");
    push_cmd
        .args(["push", "-u", "origin", &source_branch])
        .current_dir(worktree_path);
    run_landing_git(
        state,
        run_id,
        &format!("git push -u origin {source_branch}"),
        &mut push_cmd,
    )?;

    let use_automerge = req.automerge.unwrap_or(pr_automerge_default);
    let pr_receipt_cfg = state
        .config
        .read()
        .expect("config lock poisoned")
        .pr_receipt
        .clone();
    let pr_body = crate::reviews::build_decision_summary(
        state,
        &crate::models::DecisionCardRequest {
            worktree_path: Some(worktree_path.to_string_lossy().into_owned()),
            job_id: req.job_id.clone(),
            worker_id: req.worker_id.clone(),
        },
    )
    .map(|summary| crate::reviews::render_pr_verification_receipt(&summary, &pr_receipt_cfg))
    .unwrap_or_else(|_| "Created by Pineburst Worktree Landing.".to_string());

    let mut gh_cmd = Command::new("gh");
    gh_cmd
        .args([
            "pr",
            "create",
            "--base",
            &target_branch,
            "--head",
            &source_branch,
            "--title",
            &title,
            "--body",
            &pr_body,
        ])
        .current_dir(worktree_path);
    if use_automerge {
        gh_cmd.args(["--label", "automerge"]);
    }

    stream_line(state, run_id, "gh pr create ...");
    let pr_output = gh_cmd
        .output()
        .map_err(|e| invalid(format!("failed to invoke gh pr create: {e}")))?;
    if !pr_output.status.success() {
        let stderr = String::from_utf8_lossy(&pr_output.stderr)
            .trim()
            .to_string();
        return Err(invalid(format!("gh pr create failed: {stderr}")));
    }
    let pr_url = String::from_utf8_lossy(&pr_output.stdout)
        .lines()
        .last()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToOwned::to_owned);
    if let Some(ref url) = pr_url {
        stream_line(state, run_id, format!("PR created: {url}"));
    }
    Ok((target_branch, Some(head_commit), pr_url))
}

pub async fn land_worktree(
    state: Arc<HubState>,
    req: WorktreeLandRequest,
) -> LandingResult<WorktreeLandResponse> {
    // Keep ownership of an authorized operation if the HTTP or IPC caller disconnects.
    tokio::spawn(async move {
        let git_state = state.clone();
        let (target, mut response, verify) = tokio::task::spawn_blocking(move || {
            let state = git_state;
            let _operation = state.worktree_operations.lock().unwrap();
            let target = LandingTarget::resolve(&state, &WorktreePreflightRequest {
                worktree_path: req.worktree_path.clone(), worker_id: req.worker_id.clone(), job_id: req.job_id.clone(),
            })?;
            let worker_name = target.worker_id.as_ref().and_then(|id| state.workers.get(id))
                .map(|worker| worker.display_name.clone())
                .unwrap_or_else(|| target.path.file_name().unwrap_or_default().to_string_lossy().into_owned());
            let (protected, verify, pr_automerge_default) = {
                let config = state.config.read().unwrap();
                let verify = config.worker_pool.default_verify_cmd.clone()
                    .filter(|cmd| req.run_post_verify.unwrap_or(true) && !cmd.trim().is_empty());
                (
                    config.gatekeeper.protected_paths.clone(),
                    verify,
                    config.git.pr_automerge_label,
                )
            };
            let run_id = Uuid::new_v4().to_string();
            let command = match req.mode {
                WorktreeLandMode::SquashMerge => "git merge --squash && git commit",
                WorktreeLandMode::ApplyPatch => "git apply",
                WorktreeLandMode::PushPr => "git push -u origin && gh pr create",
            };
            state.start_stream(StreamRun {
                run_id: run_id.clone(), widget_id: None, label: format!("Land · {worker_name}"),
                command: command.into(), cwd: Some(target.root.to_string_lossy().into_owned()),
                status: StreamStatus::Running, exit_code: None, started_at: Utc::now(),
                finished_at: None, chunks: Vec::new(),
            });
            stream_line(&state, &run_id, "Checking the target and computing the worker snapshot");
            let (target_branch, landed_commit, pr_url) = if req.mode == WorktreeLandMode::PushPr {
                match push_worktree_and_open_pr(
                    &target.root,
                    &target.path,
                    &req,
                    pr_automerge_default,
                    &state,
                    &run_id,
                ) {
                    Ok(res) => res,
                    Err(err) => {
                        stream_line(&state, &run_id, err.to_string());
                        state.finish_stream(&run_id, StreamStatus::Failed, None);
                        return Err(err);
                    }
                }
            } else {
                // Squash needs the snapshot's objects after it updates the real Git index.
                let isolate_objects = req.mode != WorktreeLandMode::SquashMerge;
                let result = prepare_landing(&target.root, &target.path, &protected, isolate_objects).and_then(|plan| {
                    if let Some(warning) = &plan.preview.warning {
                        stream_line(&state, &run_id, warning);
                    }
                    apply_landing(&target.root, &plan, &req, &state, &run_id)
                        .map(|commit| (plan.preview.target_branch, commit, None))
                });
                match result {
                    Ok(result) => result,
                    Err(err) => {
                        stream_line(&state, &run_id, err.to_string());
                        state.finish_stream(&run_id, StreamStatus::Failed, None);
                        return Err(err);
                    }
                }
            };
            let mut message = match (&landed_commit, &pr_url) {
                (_, Some(url)) => format!("Pushed branch and opened PR: {url}"),
                (Some(commit), None) => format!("Landed on {target_branch} as {commit}."),
                (None, None) => format!("Applied unstaged changes on {target_branch}."),
            };
            target.record(&state, WorktreeLandStatus::Landed);
            let mut cleaned_up = false;
            if req.cleanup.unwrap_or(true) {
                let delete_branch = req.mode != WorktreeLandMode::PushPr;
                stream_line(
                    &state,
                    &run_id,
                    if delete_branch {
                        "git worktree remove --force / git worktree prune / git branch -D"
                    } else {
                        "git worktree remove --force / git worktree prune"
                    },
                );
                match cleanup_worktree(&state, &target.root, &target.path, delete_branch) {
                    Ok(()) => cleaned_up = true,
                    Err(err) => message.push_str(&format!(" Cleanup incomplete. {err}")),
                }
            }
            stream_line(&state, &run_id, &message);
            Ok((target, WorktreeLandResponse {
                status: WorktreeLandStatus::Landed, mode: req.mode, target_branch, landed_commit,
                pr_url, cleaned_up, stream_run_id: run_id, post_verify_passed: None,
                post_verify_stream_id: None, message,
            }, verify))
        }).await.map_err(invalid)??;

        if let Some(command) = verify {
            let run_id = response.stream_run_id.clone();
            stream_line(&state, &run_id, format!("Post-landing verification: {command}"));
            let result = crate::worker_pool::run_shell_in_stream(&state, run_id.clone(), command, &target.root).await;
            let passed = result.is_ok_and(|result| result.passed);
            response.post_verify_passed = Some(passed);
            response.post_verify_stream_id = Some(run_id);
            if !passed {
                let rollback = match &response.landed_commit {
                    Some(commit) => format!("Review the failure and use git revert {commit} if rollback is needed."),
                    None => "Review the failure and undo the landing hunks in the diff if rollback is needed.".into(),
                };
                response.message.push_str(&format!(" Post-landing verification failed. {rollback}"));
            }
        } else {
            state.finish_stream(&response.stream_run_id, StreamStatus::Success, Some(0));
        }
        let metadata = json!({
            "kind": "worktree_landed", "worktree_path": target.path, "worker_id": target.worker_id,
            "job_id": target.job_id, "result": response, "post_verify_passed": response.post_verify_passed,
        });
        if !crate::worker_pool::update_landing_card(&state, target.job_id.as_deref(), &response.message, metadata.clone()) {
            state.post_board_message_with_meta("system", None, response.message.clone(), None, Some(metadata));
        }
        Ok(response)
    }).await.map_err(invalid)?
}

pub async fn discard_worktree(
    state: Arc<HubState>,
    req: WorktreeDiscardRequest,
) -> LandingResult<WorktreeLandStatus> {
    tokio::task::spawn_blocking(move || {
        let _operation = state.worktree_operations.lock().unwrap();
        let target = LandingTarget::resolve(&state, &WorktreePreflightRequest {
            worktree_path: req.worktree_path, worker_id: req.worker_id, job_id: req.job_id,
        })?;
        let mut message = format!("Discarded worktree {}.", target.path.display());
        if let Err(err) = cleanup_worktree(&state, &target.root, &target.path, req.delete_branch.unwrap_or(true)) {
            if target.path.exists() {
                return Err(err);
            }
            message.push_str(&format!(" Cleanup incomplete. {err}"));
        }
        target.record(&state, WorktreeLandStatus::Discarded);
        if state
            .config
            .read()
            .expect("config lock poisoned")
            .taste_compiler
            .enabled
        {
            crate::taste_compiler::record_signal_silent(
                &state,
                crate::models::TasteSignalKind::WorktreeRejected,
                format!(
                    "Discarded worktree from worker {}",
                    target.worker_id.as_deref().unwrap_or("unknown")
                ),
                Some(target.path.to_string_lossy().into_owned()),
                None,
                vec!["worktree_rejected".to_string()],
            );
        }
        let metadata = json!({
            "kind": "worktree_discarded", "worktree_path": target.path, "worker_id": target.worker_id,
            "job_id": target.job_id,
        });
        if !crate::worker_pool::update_landing_card(&state, target.job_id.as_deref(), &message, metadata.clone()) {
            state.post_board_message_with_meta("system", None, message, None, Some(metadata));
        }
        Ok(WorktreeLandStatus::Discarded)
    }).await.map_err(invalid)?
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

    struct LandingFixture {
        temp: LandingTemp,
        source: PathBuf,
    }

    impl LandingFixture {
        fn create(branch: &str) -> Self {
            let temp = LandingTemp::create().unwrap();
            let root = &temp.0;
            git(root, &["init", "-b", "main"]);
            git(root, &["config", "user.email", "test@example.com"]);
            git(root, &["config", "user.name", "Test"]);
            std::fs::write(root.join("tracked.txt"), "base\n").unwrap();
            std::fs::write(root.join("local.txt"), "base\n").unwrap();
            git(root, &["add", "."]);
            git(root, &["commit", "-m", "base"]);
            let source = root.join(".pineburst-worktrees/worker");
            git(
                root,
                &["worktree", "add", "-b", branch, source.to_str().unwrap()],
            );
            Self {
                temp,
                source: source.canonicalize().unwrap(),
            }
        }

        fn root(&self) -> &Path {
            &self.temp.0
        }

        fn state(&self) -> Arc<HubState> {
            Arc::new(HubState::new_with_registry_opts(
                self.root().to_path_buf(),
                0,
                Default::default(),
                false,
            ))
        }

        fn preview_request(&self) -> WorktreePreflightRequest {
            WorktreePreflightRequest {
                worktree_path: self.source.to_string_lossy().into_owned(),
                worker_id: None,
                job_id: None,
            }
        }

        fn land_request(&self, mode: WorktreeLandMode) -> WorktreeLandRequest {
            WorktreeLandRequest {
                worktree_path: self.preview_request().worktree_path,
                worker_id: None,
                job_id: None,
                mode,
                commit_message: Some("Squashed worker changes".into()),
                cleanup: None,
                run_post_verify: None,
                allow_dirty_target: None,
                automerge: None,
            }
        }

        fn edit(&self, cwd: &Path, path: &str, content: &str) {
            std::fs::write(cwd.join(path), content).unwrap();
        }

        fn head(&self, cwd: &Path) -> String {
            git_value(cwd, &["rev-parse", "HEAD"]).unwrap()
        }
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn squash_rolls_back_if_commit_hook_rejects_landing() {
        use std::os::unix::fs::PermissionsExt;

        let fixture = LandingFixture::create("pineburst/worker");
        let root = fixture.root();
        let state = fixture.state();
        let original = fixture.head(root);
        fixture.edit(&fixture.source, "tracked.txt", "worker change\n");
        fixture.edit(&fixture.source, "untracked.txt", "new file\n");
        let hook = git_path(root, "--git-dir")
            .unwrap()
            .join("hooks/pre-commit");
        std::fs::write(
            &hook,
            "#!/bin/sh\necho 'landing rejected by hook' >&2\nexit 1\n",
        )
        .unwrap();
        std::fs::set_permissions(&hook, std::fs::Permissions::from_mode(0o700)).unwrap();

        let result =
            land_worktree(state, fixture.land_request(WorktreeLandMode::SquashMerge)).await;

        assert!(result
            .unwrap_err()
            .to_string()
            .contains("landing rejected by hook"));
        assert_eq!(fixture.head(root), original);
        assert!(status_paths(root, true).unwrap().is_empty());
        assert!(fixture.source.join("untracked.txt").exists());
        assert!(!root.join("untracked.txt").exists());
    }

    #[tokio::test]
    async fn squash_lands_committed_staged_and_untracked_changes_and_cleans_up() {
        let fixture = LandingFixture::create("pineburst/worker");
        let root = fixture.root();
        let source = &fixture.source;
        let state = fixture.state();
        fixture.edit(source, "tracked.txt", "committed\n");
        git(source, &["commit", "-am", "worker commit"]);
        fixture.edit(source, "tracked.txt", "staged\n");
        git(source, &["add", "tracked.txt"]);
        fixture.edit(source, "tracked.txt", "unstaged\n");
        fixture.edit(source, "new file.txt", "untracked\n");
        fixture.edit(root, "local.txt", "independent main commit\n");
        git(root, &["commit", "-am", "main commit"]);
        std::fs::create_dir_all(root.join(".pineburst/cache")).unwrap();
        fixture.edit(root, ".pineburst/cache/index.json", "{}");
        fixture.edit(root, ".pineburst/reviews.json", "[]");
        state.config.write().unwrap().gatekeeper.protected_paths = vec!["tracked.txt".into()];
        state.config.write().unwrap().worker_pool.default_verify_cmd =
            Some("test -f 'new file.txt' && exit 7".into());
        let source_before = fixture.head(source);
        let target_before = fixture.head(root);
        let objects_before = git_value(root, &["count-objects", "-v"]).unwrap();
        let source_index =
            std::fs::read(git_path(source, "--git-dir").unwrap().join("index")).unwrap();

        let preview = preflight_worktree(state.clone(), fixture.preview_request())
            .await
            .unwrap();
        assert!(preview.can_land_squash && preview.can_land_patch);
        assert!(!preview.target_dirty);
        assert_eq!(preview.target_branch, "main");
        assert_eq!(preview.ahead_commits, 1);
        assert_eq!(preview.uncommitted_files, ["tracked.txt", "new file.txt"]);
        assert_eq!(preview.changed_files, ["new file.txt", "tracked.txt"]);
        assert_eq!(preview.protected_files_touched, ["tracked.txt"]);
        assert_eq!(
            (preview.diff_stat.insertions, preview.diff_stat.deletions),
            (2, 1)
        );
        assert_eq!(fixture.head(source), source_before);
        assert_eq!(fixture.head(root), target_before);
        assert_eq!(
            git_value(root, &["count-objects", "-v"]).unwrap(),
            objects_before
        );
        assert_eq!(
            std::fs::read(git_path(source, "--git-dir").unwrap().join("index")).unwrap(),
            source_index
        );
        assert!(!root.join("new file.txt").exists());

        let result = land_worktree(
            state.clone(),
            fixture.land_request(WorktreeLandMode::SquashMerge),
        )
        .await
        .unwrap();
        assert!(result.cleaned_up && !source.exists());
        assert_eq!(
            result.landed_commit.as_deref(),
            Some(fixture.head(root).as_str())
        );
        assert_eq!(
            git_value(root, &["rev-parse", "HEAD^"]).unwrap(),
            target_before
        );
        assert_eq!(
            git_value(root, &["log", "-1", "--format=%s"]).unwrap(),
            "Squashed worker changes"
        );
        assert_eq!(
            std::fs::read_to_string(root.join("tracked.txt")).unwrap(),
            "unstaged\n"
        );
        assert_eq!(
            std::fs::read_to_string(root.join("new file.txt")).unwrap(),
            "untracked\n"
        );
        assert_eq!(
            std::fs::read_to_string(root.join("local.txt")).unwrap(),
            "independent main commit\n"
        );
        assert!(status_paths(root, true).unwrap().is_empty());
        assert!(git_bytes(root, &["branch", "--list", "pineburst/worker"])
            .unwrap()
            .is_empty());
        assert_eq!(result.post_verify_passed, Some(false));
        assert_eq!(
            result.post_verify_stream_id.as_deref(),
            Some(result.stream_run_id.as_str())
        );
        assert!(result.message.contains("git revert"));
    }

    #[tokio::test]
    async fn conflict_preserves_target_head_index_and_existing_edits() {
        let fixture = LandingFixture::create("pineburst/worker");
        let root = fixture.root();
        fixture.edit(&fixture.source, "tracked.txt", "worker\n");
        fixture.edit(&fixture.source, "other.txt", "other\n");
        fixture.edit(root, "tracked.txt", "main\n");
        git(root, &["commit", "-am", "main change"]);
        fixture.edit(root, "local.txt", "staged\n");
        git(root, &["add", "local.txt"]);
        fixture.edit(root, "local.txt", "unstaged\n");
        let head = fixture.head(root);
        let index = git_path(root, "--git-dir").unwrap().join("index");
        let index_before = std::fs::read(&index).unwrap();
        let state = fixture.state();
        let preview = preflight_worktree(state.clone(), fixture.preview_request())
            .await
            .unwrap();
        assert_eq!(preview.conflicts, ["tracked.txt"]);
        assert!(!preview.can_land_squash && !preview.can_land_patch);

        let mut request = fixture.land_request(WorktreeLandMode::ApplyPatch);
        request.allow_dirty_target = Some(true);
        assert!(matches!(
            land_worktree(state, request).await,
            Err(LandingError::Conflict(_))
        ));
        assert_eq!(fixture.head(root), head);
        assert_eq!(std::fs::read(index).unwrap(), index_before);
        assert_eq!(
            std::fs::read_to_string(root.join("local.txt")).unwrap(),
            "unstaged\n"
        );
        assert_eq!(
            std::fs::read_to_string(root.join("tracked.txt")).unwrap(),
            "main\n"
        );
        assert!(!root.join("other.txt").exists());
        assert!(fixture.source.is_dir());
    }

    #[tokio::test]
    async fn dirty_target_rejects_squash_and_keeps_patch_unstaged() {
        let fixture = LandingFixture::create("pineburst/worker");
        let root = fixture.root();
        fixture.edit(root, "local.txt", "staged\n");
        git(root, &["add", "local.txt"]);
        fixture.edit(root, "local.txt", "unstaged\n");
        fixture.edit(&fixture.source, "tracked.txt", "worker\n");
        fixture.edit(&fixture.source, "new.txt", "untracked\n");
        let state = fixture.state();
        let preview = preflight_worktree(state.clone(), fixture.preview_request())
            .await
            .unwrap();
        assert_eq!(preview.target_dirty_files, ["local.txt"]);
        assert!(!preview.can_land_squash && preview.can_land_patch);
        let mut request = fixture.land_request(WorktreeLandMode::SquashMerge);
        request.allow_dirty_target = Some(true);
        assert!(matches!(
            land_worktree(state.clone(), request).await,
            Err(LandingError::Conflict(_))
        ));

        let index = git_path(root, "--git-dir").unwrap().join("index");
        let index_before = std::fs::read(&index).unwrap();
        let head = fixture.head(root);
        let mut request = fixture.land_request(WorktreeLandMode::ApplyPatch);
        assert!(matches!(
            land_worktree(state.clone(), request.clone()).await,
            Err(LandingError::Conflict(_))
        ));
        request.allow_dirty_target = Some(true);
        request.cleanup = Some(false);
        let result = land_worktree(state.clone(), request.clone()).await.unwrap();
        assert!(!result.cleaned_up && fixture.source.is_dir());
        assert!(matches!(
            land_worktree(state, request).await,
            Err(LandingError::Conflict(_))
        ));
        assert_eq!(fixture.head(root), head);
        assert_eq!(std::fs::read(index).unwrap(), index_before);
        assert_eq!(
            std::fs::read_to_string(root.join("tracked.txt")).unwrap(),
            "worker\n"
        );
        assert_eq!(
            std::fs::read_to_string(root.join("new.txt")).unwrap(),
            "untracked\n"
        );
        assert_eq!(
            std::fs::read_to_string(root.join("local.txt")).unwrap(),
            "unstaged\n"
        );
    }

    #[tokio::test]
    async fn patch_collision_preserves_untracked_and_tracked_edits() {
        let fixture = LandingFixture::create("pineburst/worker");
        let root = fixture.root();
        fixture.edit(&fixture.source, "tracked.txt", "worker\n");
        fixture.edit(&fixture.source, "new.txt", "worker's new file\n");
        fixture.edit(root, "new.txt", "user's untracked file\n");
        fixture.edit(root, "local.txt", "user's edit\n");
        let state = fixture.state();
        let preview = preflight_worktree(state.clone(), fixture.preview_request())
            .await
            .unwrap();
        assert!(preview.conflicts.is_empty());
        assert!(!preview.can_land_patch);
        let mut request = fixture.land_request(WorktreeLandMode::ApplyPatch);
        request.allow_dirty_target = Some(true);
        assert!(matches!(
            land_worktree(state, request).await,
            Err(LandingError::Conflict(_))
        ));
        for (path, expected) in [
            ("new.txt", "user's untracked file\n"),
            ("local.txt", "user's edit\n"),
            ("tracked.txt", "base\n"),
        ] {
            assert_eq!(std::fs::read_to_string(root.join(path)).unwrap(), expected);
        }
        assert!(fixture.source.is_dir());
    }

    #[tokio::test]
    async fn discard_rejects_outside_paths_and_preserves_normal_branches() {
        let fixture = LandingFixture::create("user/feature");
        let root = fixture.root();
        let outside = LandingTemp::create().unwrap();
        let external = outside.0.join("linked");
        git(
            root,
            &[
                "worktree",
                "add",
                "-b",
                "pineburst/external",
                external.to_str().unwrap(),
            ],
        );
        let state = fixture.state();
        for path in [root, external.as_path()] {
            let result = discard_worktree(
                state.clone(),
                WorktreeDiscardRequest {
                    worktree_path: path.to_string_lossy().into_owned(),
                    worker_id: None,
                    job_id: None,
                    delete_branch: Some(true),
                },
            )
            .await;
            assert!(matches!(result, Err(LandingError::Invalid(_))));
        }
        assert!(external.exists());
        assert_eq!(
            discard_worktree(
                state,
                WorktreeDiscardRequest {
                    worktree_path: fixture.preview_request().worktree_path,
                    worker_id: None,
                    job_id: None,
                    delete_branch: Some(true),
                }
            )
            .await
            .unwrap(),
            WorktreeLandStatus::Discarded
        );
        assert!(!fixture.source.exists());
        git(root, &["show-ref", "--verify", "refs/heads/user/feature"]);
        git(root, &["show-ref", "--verify", "refs/heads/main"]);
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
            Some(main_repo.canonicalize().unwrap().to_string_lossy().as_ref())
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
            Some(linked_wt.canonicalize().unwrap().to_string_lossy().as_ref())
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
        assert_eq!(
            normalize_project_root_with_opts(&base.join("does-not-exist"), false),
            None
        );
        assert_eq!(
            normalize_project_root_with_opts(Path::new("/tmp"), false),
            None
        );
        assert_eq!(
            normalize_project_root_with_opts(Path::new("/var"), false),
            None
        );
        assert_eq!(normalize_project_root_with_opts(&non_git, false), None);
        if let Some(home) = std::env::var_os("HOME").or_else(|| std::env::var_os("USERPROFILE")) {
            let home_p = PathBuf::from(home);
            assert_eq!(normalize_project_root_with_opts(&home_p, false), None);
            assert_eq!(normalize_project_root_with_opts(&home_p, true), None);
        }

        // Non-git folder falls back to canonical dir when allow_tmp = true
        let canon_non_git = non_git.canonicalize().unwrap();
        assert_eq!(
            normalize_project_root_with_opts(&non_git, true),
            Some(canon_non_git)
        );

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
        assert_eq!(
            normalize_project_root_with_opts(&main_repo, true),
            Some(canon_main.clone())
        );
        // Nested folder with its own .pineburst.json resolves as independent root
        assert_eq!(
            normalize_project_root_with_opts(&sub_pkg_src.join("main.rs"), true),
            Some(canon_sub)
        );

        // Linked git worktree (external) merges into parent main_repo even though .pineburst.json exists in it
        git(
            &main_repo,
            &[
                "worktree",
                "add",
                "-b",
                "feat/wt",
                linked_wt.to_str().unwrap(),
            ],
        );
        assert_eq!(
            normalize_project_root_with_opts(&linked_wt, true),
            Some(canon_main.clone())
        );

        // .pineburst-worktrees/* merges into parent main_repo
        git(
            &main_repo,
            &[
                "worktree",
                "add",
                "-b",
                "pineburst/worker-a",
                internal_wt.to_str().unwrap(),
            ],
        );
        assert_eq!(
            normalize_project_root_with_opts(&internal_wt, true),
            Some(canon_main)
        );

        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn status_paths_excludes_persisted_runtime_files() {
        let base = std::env::temp_dir().join(format!("pineburst-wt-ignore-{}", Uuid::new_v4()));
        std::fs::create_dir_all(base.join(".pineburst")).unwrap();
        git(&base, &["init"]);
        git(&base, &["config", "user.email", "test@example.com"]);
        git(&base, &["config", "user.name", "Test"]);
        std::fs::write(base.join("README.md"), "hello\n").unwrap();
        git(&base, &["add", "README.md"]);
        git(&base, &["commit", "-m", "init"]);

        std::fs::write(base.join(".pineburst/board.json"), "[]").unwrap();
        std::fs::write(base.join(".pineburst/worker-jobs.json"), "[]").unwrap();
        std::fs::write(base.join(".pineburst/qa-history.json"), "[]").unwrap();

        let paths = status_paths(&base, true).unwrap();
        assert!(paths.is_empty(), "expected clean target status, got {paths:?}");

        let _ = std::fs::remove_dir_all(&base);
    }
}
