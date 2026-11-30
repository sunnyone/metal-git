//! Taking the diffs the windows show, all in one place.

use git2::{Error, Oid, Repository};
use std::fs;
use std::path::Path;
use std::rc::Rc;

use super::commit::{diff_trees, list_commit_diff_files, ListCommitDiffResult};
use super::context::read_old_content;
use super::from_git::{files_from_diff, DiffSettings};
use super::model::{initially_open, FileDiff};
use super::syntax::FileTokens;
use crate::background_task::CancelToken;
use crate::repository_manager::RepositoryManager;

/// What to take the diff of.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DiffTarget {
    /// A commit against its first parent
    Commit(Oid),
    /// A file of the work tree against the index, or all of it for a file
    /// that is not tracked yet
    WorkTree(String),
    /// A file of the index against HEAD
    Index(String),
}

/// Takes diffs from the repository. It holds only the repository manager, so
/// it is cheap to clone.
#[derive(Clone)]
pub struct Differ {
    repository_manager: Rc<RepositoryManager>,
}

impl Differ {
    pub fn new(repository_manager: Rc<RepositoryManager>) -> Differ {
        Differ { repository_manager }
    }

    /// The files of the diff of a target, taken as the settings say, with their
    /// changed words not marked yet. See `FileDiff::emphasize`.
    pub fn files(
        &self,
        target: &DiffTarget,
        settings: DiffSettings,
    ) -> Result<Vec<FileDiff>, Error> {
        files_of(&self.repository_manager.open()?, target, settings)
    }

    /// A job that takes the diff of a target off the main thread. See
    /// `DiffJob`.
    pub fn job(&self, target: &DiffTarget, settings: DiffSettings) -> DiffJob {
        DiffJob {
            work_dir: self.repository_manager.work_dir_path(),
            target: target.clone(),
            settings,
        }
    }

    /// The files a commit changed, in the order of `files` for the commit.
    pub fn commit_file_list(&self, oid: Oid) -> Result<ListCommitDiffResult, Error> {
        list_commit_diff_files(&self.repository_manager.open()?, oid)
    }

    /// Reads the lines of the old version of a file, for `FileDiff::reveal`.
    pub fn old_content(&self, file: &FileDiff) -> Result<Vec<String>, Error> {
        read_old_content(&self.repository_manager.open()?, file)
    }
}

/// A file that is not tracked yet, as all added. One that cannot be read
/// shows why in place of its lines.
fn untracked_file(repo: &Repository, path: &str) -> FileDiff {
    let text = match repo.workdir() {
        Some(workdir) => fs::read_to_string(workdir.join(path))
            .unwrap_or_else(|err| format!("This file is not browsable: {}", err)),
        None => "This file is not browsable: the repository has no work tree".to_string(),
    };
    FileDiff::all_added(path, &text)
}

/// The files of the diff of a target, taken as the settings say, with their
/// changed words not marked yet. See `FileDiff::emphasize`.
fn files_of(
    repo: &Repository,
    target: &DiffTarget,
    settings: DiffSettings,
) -> Result<Vec<FileDiff>, Error> {
    let mut files = match target {
        DiffTarget::Commit(oid) => {
            let commit = repo.find_commit(*oid)?;
            let parent_tree = commit.parent(0)?.tree()?;
            let tree = commit.tree()?;
            files_from_diff(&diff_trees(
                repo,
                Some(&parent_tree),
                Some(&tree),
                settings,
            )?)?
        }
        DiffTarget::WorkTree(path) => {
            // A file not tracked yet has no old version, so the settings
            // do not change it
            if repo.status_file(Path::new(path))? == git2::Status::WT_NEW {
                return Ok(vec![untracked_file(repo, path)]);
            }
            let mut options = settings.options();
            options.pathspec(path);
            files_from_diff(&repo.diff_index_to_workdir(None, Some(&mut options))?)?
        }
        DiffTarget::Index(path) => {
            let mut options = settings.options();
            options.pathspec(path);
            let head_tree = repo.head()?.peel_to_tree()?;
            files_from_diff(&repo.diff_tree_to_index(
                Some(&head_tree),
                None,
                Some(&mut options),
            )?)?
        }
    };
    for file in &mut files {
        file.whitespace_ignored = settings.ignore_whitespace;
    }
    Ok(files)
}

/// Takes the diff of a target and gets the files that start open ready to
/// draw plain, with their changed words marked; their tokens are found apart,
/// by `highlight_open_files`. It holds only plain data, so that it can run on
/// another thread, where it opens the repository again.
pub struct DiffJob {
    work_dir: String,
    target: DiffTarget,
    settings: DiffSettings,
}

/// The files of a diff, and which of them start open, as `initially_open`
/// says. The open ones have their changed words marked.
#[derive(Debug)]
pub struct PreparedDiff {
    pub files: Vec<FileDiff>,
    pub open: Vec<bool>,
}

impl DiffJob {
    pub fn target(&self) -> &DiffTarget {
        &self.target
    }

    /// Takes the diff, with the changed words of the files that start open
    /// marked, or gives `None` once the token is cancelled. It checks
    /// the token between files, so that a diff nobody waits for any more stops
    /// soon.
    pub fn take_files(&self, cancel: &CancelToken) -> Result<Option<PreparedDiff>, Error> {
        // A job may wait in the pool until after it is cancelled
        if cancel.is_cancelled() {
            return Ok(None);
        }
        let repo = Repository::discover(&self.work_dir)?;
        let mut files = files_of(&repo, &self.target, self.settings)?;
        if cancel.is_cancelled() {
            return Ok(None);
        }
        let open = initially_open(&files);
        for (file, &open) in files.iter_mut().zip(&open) {
            if cancel.is_cancelled() {
                return Ok(None);
            }
            if open {
                file.emphasize();
            }
        }
        if cancel.is_cancelled() {
            return Ok(None);
        }
        Ok(Some(PreparedDiff { files, open }))
    }
}

/// Finds the tokens of the files that start open, which is the costly part of
/// a diff, apart from the files shown so that it can run on another thread.
/// Gives `None` once the token is cancelled, which it checks between files.
pub fn highlight_open_files(
    mut files: Vec<FileDiff>,
    open: &[bool],
    cancel: &CancelToken,
) -> Option<Vec<(usize, FileTokens)>> {
    let mut tokens = Vec::new();
    for (index, (file, &open)) in files.iter_mut().zip(open).enumerate() {
        if cancel.is_cancelled() {
            return None;
        }
        if open {
            file.highlight();
            tokens.push((index, file.tokens()));
        }
    }
    Some(tokens)
}
