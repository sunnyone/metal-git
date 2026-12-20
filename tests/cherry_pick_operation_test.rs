extern crate metal_git;

use git2::build::CheckoutBuilder;
use git2::{Commit, Oid, Repository, Signature, Time};
use metal_git::background_task::CancelToken;
use metal_git::cherry_pick_operation::{can_cherry_pick, cherry_pick, CherryPickOperation, CherryPickSummary};
use metal_git::long_running_operation::{LongRunningEvent, LongRunningOperation, LongRunningStatus};
use std::fs;
use std::path::Path;
use tempfile::TempDir;

type Event = LongRunningEvent<(), CherryPickSummary, String>;

struct CherryPickRepo {
	temp_dir: TempDir,
	repo: Repository,
	base: Oid,
	/// On master, changes a.txt
	master_tip: Oid,
	/// On feature, changes b.txt, written by somebody else
	feature_tip: Oid,
}

fn author() -> Signature<'static> {
	Signature::new("feature author", "author@example.com", &Time::new(1_700_000_000, 0)).unwrap()
}

/// Commits files over the tree of the parent without touching the work tree.
fn commit_files(repo: &Repository, update_ref: &str, parents: &[&Commit<'_>], files: &[(&str, &str)], message: &str, signature: &Signature<'_>) -> Oid {
	let parent_tree = parents.first().map(|parent| parent.tree().unwrap());
	let mut builder = repo.treebuilder(parent_tree.as_ref()).unwrap();
	for (path, content) in files {
		let blob = repo.blob(content.as_bytes()).unwrap();
		builder.insert(path, blob, 0o100644).unwrap();
	}
	let tree = repo.find_tree(builder.write().unwrap()).unwrap();
	repo.commit(Some(update_ref), signature, signature, message, &tree, parents).unwrap()
}

/// master: base - change a; feature: base - change b. HEAD is on master.
fn repo_with_feature_branch() -> CherryPickRepo {
	let temp_dir = TempDir::with_prefix("cherry-pick-operation").unwrap();
	let repo = Repository::init(temp_dir.path()).unwrap();
	{
		let mut config = repo.config().unwrap();
		config.set_str("user.name", "picker").unwrap();
		config.set_str("user.email", "picker@example.com").unwrap();
	}
	repo.set_head("refs/heads/master").unwrap();
	let me = Signature::now("picker", "picker@example.com").unwrap();

	let base = commit_files(&repo, "refs/heads/master", &[], &[("a.txt", "a\n"), ("b.txt", "b\n")], "base\n", &me);
	let base_commit = repo.find_commit(base).unwrap();
	repo.branch("feature", &base_commit, false).unwrap();
	let feature_tip = commit_files(&repo, "refs/heads/feature", &[&base_commit], &[("b.txt", "feature\n")], "change b\n\nWith a body.\n", &author());
	let master_tip = commit_files(&repo, "refs/heads/master", &[&base_commit], &[("a.txt", "master\n")], "change a\n", &me);
	repo.checkout_head(Some(CheckoutBuilder::new().force())).unwrap();
	drop(base_commit);

	CherryPickRepo { temp_dir, repo, base, master_tip, feature_tip }
}

impl CherryPickRepo {
	fn path(&self, name: &str) -> std::path::PathBuf {
		self.temp_dir.path().join(name)
	}

	fn file(&self, name: &str) -> String {
		fs::read_to_string(self.path(name)).unwrap()
	}

	fn head(&self) -> Oid {
		self.repo.head().unwrap().target().unwrap()
	}

	fn head_name(&self) -> String {
		self.repo.head().unwrap().shorthand().unwrap().to_string()
	}

	fn assert_untouched(&self) {
		assert_eq!(self.master_tip, self.head());
		assert_eq!("master", self.head_name());
	}
}

fn run(git_dir: &Path, commit_id: Oid) -> Result<CherryPickSummary, String> {
	let operation = CherryPickOperation { git_dir: git_dir.to_path_buf(), commit_id };
	operation.run(&CancelToken::default(), &|_| {})
}

#[test]
pub fn applies_the_commit_on_head_with_its_author_and_message() {
	let test_repo = repo_with_feature_branch();

	let summary = cherry_pick(&test_repo.repo, test_repo.feature_tip).unwrap();

	let head = test_repo.repo.head().unwrap().peel_to_commit().unwrap();
	assert_eq!("master", test_repo.head_name());
	assert_eq!(vec![test_repo.master_tip], head.parent_ids().collect::<Vec<_>>());
	assert_eq!("change b\n\nWith a body.\n", head.message().unwrap());
	assert_eq!("feature author", head.author().name().unwrap());
	assert_eq!(1_700_000_000, head.author().when().seconds());
	assert_eq!("picker", head.committer().name().unwrap());
	// The feature branch stays where it was
	let feature = test_repo.repo.find_branch("feature", git2::BranchType::Local).unwrap();
	assert_eq!(Some(test_repo.feature_tip), feature.get().target());

	assert_eq!("master\n", test_repo.file("a.txt"));
	assert_eq!("feature\n", test_repo.file("b.txt"));
	let statuses = test_repo.repo.statuses(None).unwrap();
	assert_eq!(0, statuses.len());

	assert_eq!("master", summary.onto);
	assert!(test_repo.feature_tip.to_string().starts_with(&summary.picked));
	assert!(head.id().to_string().starts_with(&summary.created));
}

#[test]
pub fn writes_a_reflog_entry_like_git() {
	let test_repo = repo_with_feature_branch();

	cherry_pick(&test_repo.repo, test_repo.feature_tip).unwrap();

	let reflog = test_repo.repo.reflog("HEAD").unwrap();
	assert_eq!(Some("cherry-pick: change b"), reflog.get(0).unwrap().message().unwrap());
}

#[test]
pub fn keeps_unstaged_changes_to_other_files() {
	let test_repo = repo_with_feature_branch();
	fs::write(test_repo.path("a.txt"), "edited\n").unwrap();
	fs::write(test_repo.path("new.txt"), "new\n").unwrap();

	cherry_pick(&test_repo.repo, test_repo.feature_tip).unwrap();

	assert_eq!("edited\n", test_repo.file("a.txt"));
	assert_eq!("new\n", test_repo.file("new.txt"));
	assert_eq!("feature\n", test_repo.file("b.txt"));
	let head = test_repo.repo.head().unwrap().peel_to_commit().unwrap();
	let a_in_head = head.tree().unwrap().get_name("a.txt").unwrap().id();
	assert_eq!("master\n".as_bytes(), test_repo.repo.find_blob(a_in_head).unwrap().content());
}

#[test]
pub fn refuses_to_overwrite_unstaged_changes_to_the_same_file() {
	let test_repo = repo_with_feature_branch();
	fs::write(test_repo.path("b.txt"), "edited\n").unwrap();

	assert!(cherry_pick(&test_repo.repo, test_repo.feature_tip).is_err());

	test_repo.assert_untouched();
	assert_eq!("edited\n", test_repo.file("b.txt"));
}

#[test]
pub fn refuses_staged_changes() {
	let test_repo = repo_with_feature_branch();
	fs::write(test_repo.path("new.txt"), "new\n").unwrap();
	let mut index = test_repo.repo.index().unwrap();
	index.add_path(Path::new("new.txt")).unwrap();
	index.write().unwrap();

	let error = cherry_pick(&test_repo.repo, test_repo.feature_tip).unwrap_err();

	assert!(error.message().contains("staged changes"), "{}", error.message());
	test_repo.assert_untouched();
	assert!(test_repo.repo.index().unwrap().get_path(Path::new("new.txt"), 0).is_some());
}

#[test]
pub fn refuses_a_conflicting_commit_and_leaves_everything_as_it_was() {
	let test_repo = repo_with_feature_branch();
	let me = Signature::now("picker", "picker@example.com").unwrap();
	let feature_tip = test_repo.repo.find_commit(test_repo.feature_tip).unwrap();
	let conflicting = commit_files(&test_repo.repo, "refs/heads/feature", &[&feature_tip], &[("a.txt", "feature\n")], "change a on feature\n", &me);

	let error = cherry_pick(&test_repo.repo, conflicting).unwrap_err();

	assert!(error.message().contains("conflicts with HEAD in a.txt"), "{}", error.message());
	test_repo.assert_untouched();
	assert_eq!("master\n", test_repo.file("a.txt"));
	assert_eq!(0, test_repo.repo.statuses(None).unwrap().len());
}

#[test]
pub fn refuses_a_commit_whose_changes_are_already_on_head() {
	let test_repo = repo_with_feature_branch();
	cherry_pick(&test_repo.repo, test_repo.feature_tip).unwrap();
	let picked_head = test_repo.head();

	let error = cherry_pick(&test_repo.repo, test_repo.feature_tip).unwrap_err();

	assert!(error.message().contains("already on HEAD"), "{}", error.message());
	assert_eq!(picked_head, test_repo.head());
}

#[test]
pub fn refuses_a_merge_commit() {
	let test_repo = repo_with_feature_branch();
	let me = Signature::now("picker", "picker@example.com").unwrap();
	let master_tip = test_repo.repo.find_commit(test_repo.master_tip).unwrap();
	let feature_tip = test_repo.repo.find_commit(test_repo.feature_tip).unwrap();
	let tree = feature_tip.tree().unwrap();
	let merge = test_repo.repo.commit(None, &me, &me, "merge\n", &tree, &[&feature_tip, &master_tip]).unwrap();

	let error = cherry_pick(&test_repo.repo, merge).unwrap_err();

	assert!(error.message().contains("is a merge"), "{}", error.message());
	assert!(!can_cherry_pick(&test_repo.repo, merge).unwrap());
	test_repo.assert_untouched();
}

#[test]
pub fn cherry_picks_onto_a_detached_head() {
	let test_repo = repo_with_feature_branch();
	test_repo.repo.set_head_detached(test_repo.master_tip).unwrap();

	let summary = cherry_pick(&test_repo.repo, test_repo.feature_tip).unwrap();

	assert!(test_repo.repo.head_detached().unwrap());
	let head = test_repo.repo.head().unwrap().peel_to_commit().unwrap();
	assert_eq!(vec![test_repo.master_tip], head.parent_ids().collect::<Vec<_>>());
	assert!(summary.onto.starts_with("HEAD detached at "));
	let master = test_repo.repo.find_branch("master", git2::BranchType::Local).unwrap();
	assert_eq!(Some(test_repo.master_tip), master.get().target());
}

#[test]
pub fn enables_any_commit_but_head_and_merges() {
	let test_repo = repo_with_feature_branch();

	assert!(can_cherry_pick(&test_repo.repo, test_repo.feature_tip).unwrap());
	assert!(can_cherry_pick(&test_repo.repo, test_repo.base).unwrap());
	assert!(!can_cherry_pick(&test_repo.repo, test_repo.master_tip).unwrap());
}

#[test]
pub fn operation_runs_on_the_git_dir() {
	let test_repo = repo_with_feature_branch();

	let summary = run(test_repo.repo.path(), test_repo.feature_tip).unwrap();

	assert_eq!("master", summary.onto);
	assert_eq!("feature\n", test_repo.file("b.txt"));
}

#[test]
pub fn operation_reports_the_error_message() {
	let test_repo = repo_with_feature_branch();
	let master_tip = test_repo.master_tip;

	let error = run(test_repo.repo.path(), master_tip).unwrap_err();

	assert!(error.contains("already on HEAD"), "{}", error);
}

#[test]
pub fn started_is_not_cancellable() {
	assert_eq!(
		LongRunningStatus::Started { message: "Cherry-picking...".to_string(), cancellable: false },
		CherryPickOperation::describe(&Event::Started)
	);
}

#[test]
pub fn success_names_the_commits_and_reloads_history() {
	let summary = CherryPickSummary {
		picked: "1234567".to_string(),
		created: "89abcde".to_string(),
		onto: "master".to_string(),
	};
	assert_eq!(
		LongRunningStatus::Succeeded {
			message: "Cherry-picked 1234567 onto master as 89abcde".to_string(),
			reload_history: true,
		},
		CherryPickOperation::describe(&Event::Succeeded(summary))
	);
}

#[test]
pub fn failure_uses_common_message() {
	assert_eq!(
		LongRunningStatus::Failed { message: "Cherry-pick failed: conflict".to_string() },
		CherryPickOperation::describe(&Event::Failed("conflict".to_string()))
	);
}
