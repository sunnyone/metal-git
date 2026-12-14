//! Taking a diff, apart from showing it. `take_diff` takes the diff on another
//! thread and gives it, or why there is none; `find_tokens` then finds the
//! tokens that color its files. They know nothing of the viewer.

use futures::future::{self, AbortHandle, Either};
use gtk::{gio, glib};
use std::future::Future;
use std::time::Duration;

use crate::background_task::CancelToken;
use crate::diff::{highlight_open_files, DiffJob, DiffTarget, FileTokens, PreparedDiff};

/// How long a diff may take before the viewer shows that it is loading. A diff
/// that comes sooner replaces the one shown with no sign in between, so that
/// the view does not flicker.
pub const SLOW_DELAY: Duration = Duration::from_millis(150);

/// Takes a diff on another thread, or gives why there is none to show.
/// Dropping the future tells the thread to stop.
pub async fn take_diff(job: DiffJob) -> Result<PreparedDiff, String> {
    let cancel = CancelToken::default();
    let token = cancel.clone();
    let _cancel = cancel.cancel_on_drop();

    match gio::spawn_blocking(move || job.take_files(&token)).await {
        Ok(Ok(Some(prepared))) => Ok(prepared),
        Ok(Ok(None)) => unreachable!("cancelled only when this future is dropped"),
        // Such as for a commit with no parent
        Ok(Err(err)) => Err(format!("No diff to show: {}", err.message())),
        Err(_) => Err("No diff to show: taking it failed".to_string()),
    }
}

/// Finds the tokens of the files of a diff that start open, on another thread,
/// and gives them by their index in the files; `None` if finding them failed.
/// The thread starts at once, so that it finds them while the viewer draws the
/// files plain. Dropping the future tells it to stop.
pub fn find_tokens(
    prepared: &PreparedDiff,
) -> impl Future<Output = Option<Vec<(usize, FileTokens)>>> + 'static {
    let (files, open) = (prepared.files.clone(), prepared.open.clone());
    let cancel = CancelToken::default();
    let token = cancel.clone();
    let thread = gio::spawn_blocking(move || highlight_open_files(files, &open, &token));
    // Moved into the future, so that dropping it stops the thread even before
    // it is polled
    let cancel = cancel.cancel_on_drop();
    async move {
        let _cancel = cancel;
        thread.await.ok().flatten()
    }
}

/// Calls the function when it goes out of scope, also when the future it is in
/// is dropped halfway.
pub struct Ensure<F: Fn()>(pub F);

impl<F: Fn()> Drop for Ensure<F> {
    fn drop(&mut self) {
        (self.0)();
    }
}

/// A diff on its way: the task on the main thread that waits for it and shows
/// it. Dropping it, by asking for another diff or by dropping the viewer, ends
/// the task when it is next woken, without showing the diff; the task drops
/// `take_diff` then, which stops taking it.
pub struct PendingDiff {
    pub target: DiffTarget,
    abort: AbortHandle,
}

impl PendingDiff {
    pub fn new(target: DiffTarget, abort: AbortHandle) -> PendingDiff {
        PendingDiff { target, abort }
    }
}

impl Drop for PendingDiff {
    fn drop(&mut self) {
        // Only marks the task: one dropping its own when it ends is not cut short
        self.abort.abort();
    }
}

/// What waiting up to a delay gave.
pub enum Waited<T, F> {
    /// It came within the delay
    Ready(T),
    /// It is taking longer: the rest of the wait
    Pending(F),
}

/// Waits for `future` up to `delay`. If it takes longer, it is handed back,
/// to be awaited on; so that it can be, it must be `Unpin`, as a future pinned
/// with `std::pin::pin!` is through its `Pin<&mut _>`.
pub async fn wait_up_to<F: Future + Unpin>(future: F, delay: Duration) -> Waited<F::Output, F> {
    match future::select(future, glib::timeout_future(delay)).await {
        Either::Left((output, _)) => Waited::Ready(output),
        Either::Right(((), future)) => Waited::Pending(future),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;
    use std::rc::Rc;

    fn run<T>(future: impl Future<Output = T>) -> T {
        let context = glib::MainContext::new();
        context
            .with_thread_default(|| context.block_on(future))
            .unwrap()
    }

    use crate::diff::{DiffSettings, DiffTarget};
    use crate::repository_manager::RepositoryManager;
    use futures::FutureExt;
    use git2::{Repository, Signature};
    use tempfile::TempDir;

    /// A repository with a root commit and a commit after it.
    fn repository() -> (TempDir, Rc<RepositoryManager>, git2::Oid, git2::Oid) {
        let dir = TempDir::with_prefix("loading").unwrap();
        let repo = Repository::init(dir.path()).unwrap();
        let signature = Signature::now("test", "test@example.com").unwrap();
        let mut commit = |content: &str| {
            let mut builder = repo.treebuilder(None).unwrap();
            builder
                .insert("a.rs", repo.blob(content.as_bytes()).unwrap(), 0o100644)
                .unwrap();
            let tree = repo.find_tree(builder.write().unwrap()).unwrap();
            let parent = repo.head().ok().and_then(|head| head.peel_to_commit().ok());
            let parents: Vec<&git2::Commit> = parent.iter().collect();
            repo.commit(Some("HEAD"), &signature, &signature, "c", &tree, &parents)
                .unwrap()
        };
        let root = commit("fn a() {}\n");
        let second = commit("fn b() {}\n");
        let manager = RepositoryManager::new();
        manager.set_work_dir_path(dir.path().to_str().unwrap());
        (dir, manager, root, second)
    }

    fn diff_of(manager: &Rc<RepositoryManager>, oid: git2::Oid) -> Result<PreparedDiff, String> {
        let job = manager
            .differ()
            .job(&DiffTarget::Commit(oid), DiffSettings::default());
        run(take_diff(job))
    }

    #[test]
    fn taking_a_diff_gives_its_files() {
        let (_dir, manager, _, second) = repository();
        assert_eq!(1, diff_of(&manager, second).unwrap().files.len());
    }

    #[test]
    fn a_diff_that_cannot_be_taken_gives_why() {
        let (_dir, manager, root, _) = repository();
        let message = diff_of(&manager, root).err().unwrap();
        assert!(message.starts_with("No diff to show"), "{}", message);
    }

    #[test]
    fn the_tokens_of_the_files_that_start_open_are_found() {
        let (_dir, manager, _, second) = repository();
        let prepared = diff_of(&manager, second).unwrap();
        let tokens = run(async { find_tokens(&prepared).await }).unwrap();
        let indexes: Vec<usize> = tokens.iter().map(|(index, _)| *index).collect();
        assert_eq!(vec![0], indexes);
    }

    #[test]
    fn ensure_is_called_when_its_future_is_dropped_halfway() {
        let called = Cell::new(false);
        let mut future = Box::pin(async {
            let _ensure = Ensure(|| called.set(true));
            future::pending::<()>().await;
        });
        assert!(future.as_mut().now_or_never().is_none());
        assert!(!called.get());
        drop(future);
        assert!(called.get());
    }

    #[test]
    fn what_comes_within_the_delay_is_ready() {
        let waited = run(wait_up_to(future::ready(1), Duration::from_millis(50)));
        assert!(matches!(waited, Waited::Ready(1)));
    }

    #[test]
    fn what_takes_longer_is_pending_with_the_rest_of_the_wait() {
        let waited = run(wait_up_to(future::pending::<()>(), Duration::from_millis(10)));
        assert!(matches!(waited, Waited::Pending(_)));
    }
}
