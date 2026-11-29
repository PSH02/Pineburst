use std::path::{Component, Path};

use chrono::Utc;
use uuid::Uuid;

use crate::models::{
    CreateReviewRequest, HubEvent, ReviewFilter, ReviewItem, ReviewQuery, ReviewStatus,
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
