//! Cherry-picking a commit of the history onto HEAD, kept apart from the
//! history window so that it can be tested without a display.

use crate::background_task::CancelToken;
use crate::branch::head_label;
use crate::long_running_operation::{describe_common, LongRunningEvent, LongRunningOperation, LongRunningStatus};
use git2::build::CheckoutBuilder;
use git2::{Commit, Error, MergeOptions, Oid, Repository, RepositoryState};
use std::path::PathBuf;

pub struct CherryPickOperation {
    pub git_dir: PathBuf,
    pub commit_id: Oid,
}

/// What a cherry-pick made, for the status bar.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CherryPickSummary {
    /// The short id of the commit that was picked
    pub picked: String,
    /// The short id of the commit made on HEAD
    pub created: String,
    /// What HEAD is on, as the branch button shows it
    pub onto: String,
}

impl LongRunningOperation for CherryPickOperation {
    const NAME: &'static str = "Cherry-pick";
    type Progress = ();
    type Output = CherryPickSummary;
    type Error = String;

    fn run(self, _cancel: &CancelToken, _report: &dyn Fn(())) -> Result<CherryPickSummary, String> {
        Repository::open(&self.git_dir)
            .and_then(|repo| cherry_pick(&repo, self.commit_id))
            .map_err(|err| err.message().to_string())
    }

    fn describe(event: &LongRunningEvent<(), CherryPickSummary, String>) -> LongRunningStatus {
        match event {
            // Stopping halfway would leave a partly updated work tree
            LongRunningEvent::Started => LongRunningStatus::Started {
                message: "Cherry-picking...".to_string(),
                cancellable: false,
            },
            LongRunningEvent::Succeeded(summary) => LongRunningStatus::Succeeded {
                message: format!(
                    "Cherry-picked {} onto {} as {}",
                    summary.picked, summary.onto, summary.created
                ),
                reload_history: true,
            },
            other => describe_common(Self::NAME, other),
        }
    }
}

/// Whether Cherry-pick is enabled in the history menu for the commit. It is
/// disabled for a merge commit, as git needs to be told which parent to
/// follow for it, and for the commit HEAD is on, which would change nothing.
pub fn can_cherry_pick(repo: &Repository, commit_id: Oid) -> Result<bool, Error> {
    let commit = repo.find_commit(commit_id)?;
    if commit.parent_count() > 1 {
        return Ok(false);
    }
    let head_id = repo.head().ok().and_then(|head| head.target());
    Ok(head_id.is_some_and(|head_id| head_id != commit_id))
}

/// Applies the changes of the commit on top of HEAD and commits them with the
/// author and message of the commit, as `git cherry-pick` does.
///
/// Only a cherry-pick that applies cleanly is made. When it conflicts, would
/// change nothing, or would overwrite changes in the work tree, an error is
/// returned and the repository is left as it was, since there is nothing yet
/// to resolve conflicts with.
pub fn cherry_pick(repo: &Repository, commit_id: Oid) -> Result<CherryPickSummary, Error> {
    if repo.state() != RepositoryState::Clean {
        return Err(Error::from_str(
            "Another operation such as a merge or rebase is in progress",
        ));
    }

    let commit = repo.find_commit(commit_id)?;
    let picked = short_id(&commit)?;
    if commit.parent_count() > 1 {
        return Err(Error::from_str(&format!(
            "Commit {} is a merge, which cannot be cherry-picked",
            picked
        )));
    }

    let mut head = repo.head()?;
    let head_commit = head.peel_to_commit()?;
    let head_tree = head_commit.tree()?;

    // As git does, staged changes stop the cherry-pick, so that they do not
    // end up in its commit
    let index_tree_id = repo.index()?.write_tree()?;
    if index_tree_id != head_tree.id() {
        return Err(Error::from_str(
            "There are staged changes. Commit or unstage them before cherry-picking",
        ));
    }

    let mut merged = repo.cherrypick_commit(&commit, &head_commit, 0, Some(&MergeOptions::new()))?;
    if merged.has_conflicts() {
        let paths = conflicted_paths(&merged)?;
        return Err(Error::from_str(&format!(
            "Commit {} conflicts with HEAD in {}",
            picked,
            paths.join(", ")
        )));
    }
    let tree_id = merged.write_tree_to(repo)?;
    if tree_id == head_tree.id() {
        return Err(Error::from_str(&format!(
            "The changes of commit {} are already on HEAD",
            picked
        )));
    }
    let tree = repo.find_tree(tree_id)?;

    let committer = repo.signature()?;
    let message = commit.message_raw()?;
    let new_id = repo.commit(None, &commit.author(), &committer, message, &tree, &[&head_commit])?;

    // The work tree first: it refuses to overwrite local changes, and then
    // HEAD has not moved yet
    repo.checkout_tree(tree.as_object(), Some(CheckoutBuilder::new().safe()))?;
    let reflog_message = format!("cherry-pick: {}", commit.summary().ok().flatten().unwrap_or(""));
    head.set_target(new_id, &reflog_message)?;

    Ok(CherryPickSummary {
        picked,
        created: short_id(&repo.find_commit(new_id)?)?,
        onto: head_label(repo)?,
    })
}

fn short_id(commit: &Commit<'_>) -> Result<String, Error> {
    let short_id = commit.as_object().short_id()?;
    Ok(short_id.as_str().map_or_else(|_| commit.id().to_string(), str::to_owned))
}

fn conflicted_paths(index: &git2::Index) -> Result<Vec<String>, Error> {
    let mut paths = Vec::new();
    for conflict in index.conflicts()? {
        let conflict = conflict?;
        let entry = conflict.our.or(conflict.their).or(conflict.ancestor);
        if let Some(entry) = entry {
            paths.push(String::from_utf8_lossy(&entry.path).into_owned());
        }
    }
    Ok(paths)
}
