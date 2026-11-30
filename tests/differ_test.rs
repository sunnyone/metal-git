extern crate git2;
extern crate metal_git;
extern crate tempdir;

use git2::{Oid, Repository, Signature};
use metal_git::background_task::CancelToken;
use metal_git::diff::{
	highlight_open_files, DiffSettings, DiffTarget, Differ, FileDiff, FileStatus, LineKind,
	MAX_OPEN_FILE_LINES,
};
use metal_git::repository_manager::RepositoryManager;
use std::fs;
use std::path::Path;
use tempdir::TempDir;

/// A repository in a temporary directory, with a differ that reads it.
struct Fixture {
	dir: TempDir,
	repo: Repository,
	differ: Differ,
}

impl Fixture {
	fn new() -> Fixture {
		let dir = TempDir::new("differ").unwrap();
		let repo = Repository::init(dir.path()).unwrap();
		let repository_manager = RepositoryManager::new();
		repository_manager.set_work_dir_path(dir.path().to_str().unwrap());
		let differ = repository_manager.differ();
		Fixture { dir, repo, differ }
	}

	fn write(&self, name: &str, content: &str) {
		fs::write(self.dir.path().join(name), content).unwrap();
	}

	fn stage(&self, name: &str) {
		let mut index = self.repo.index().unwrap();
		index.add_path(Path::new(name)).unwrap();
		index.write().unwrap();
	}

	/// Writes and stages files, and commits them on HEAD.
	fn commit(&self, files: &[(&str, &str)]) -> Oid {
		for (name, content) in files {
			self.write(name, content);
			self.stage(name);
		}
		let mut index = self.repo.index().unwrap();
		let tree = self.repo.find_tree(index.write_tree().unwrap()).unwrap();
		let signature = Signature::now("test", "test@example.com").unwrap();
		let parent = self.repo.head().ok().and_then(|head| head.peel_to_commit().ok());
		let parents: Vec<&git2::Commit> = parent.iter().collect();
		self.repo
			.commit(Some("HEAD"), &signature, &signature, "commit", &tree, &parents)
			.unwrap()
	}

	fn files(&self, target: DiffTarget) -> Vec<FileDiff> {
		self.differ.files(&target, DiffSettings::default()).unwrap()
	}
}

fn paths_and_statuses(files: &[FileDiff]) -> Vec<(String, FileStatus)> {
	files.iter().map(|f| (f.display_path(), f.status)).collect()
}

fn changed_lines(file: &FileDiff) -> Vec<(LineKind, String)> {
	file.hunks
		.iter()
		.flat_map(|h| &h.lines)
		.filter(|l| l.kind != LineKind::Context)
		.map(|l| (l.kind, l.content.clone()))
		.collect()
}

#[test]
pub fn a_commit_is_diffed_against_its_parent_in_the_order_of_its_file_list() {
	let fixture = Fixture::new();
	fixture.commit(&[("a.txt", "one\ntwo\n")]);
	let oid = fixture.commit(&[("a.txt", "one\nTWO\n"), ("b.txt", "new\n")]);

	let files = fixture.files(DiffTarget::Commit(oid));
	let list = fixture.differ.commit_file_list(oid).unwrap();

	assert_eq!(
		vec![("a.txt".to_string(), FileStatus::Modified), ("b.txt".to_string(), FileStatus::Added)],
		paths_and_statuses(&files)
	);
	let list_paths: Vec<Option<String>> = list.files.iter().map(|f| f.new_file_path.clone()).collect();
	assert_eq!(vec![Some("a.txt".to_string()), Some("b.txt".to_string())], list_paths);
}

#[test]
pub fn a_work_tree_file_is_diffed_against_the_index_alone() {
	let fixture = Fixture::new();
	fixture.commit(&[("a.txt", "one\n"), ("b.txt", "kept\n")]);
	fixture.write("a.txt", "one\nadded\n");
	fixture.write("b.txt", "changed too\n");

	let files = fixture.files(DiffTarget::WorkTree("a.txt".to_string()));

	assert_eq!(1, files.len());
	assert_eq!(vec![(LineKind::Added, "added".to_string())], changed_lines(&files[0]));
}

#[test]
pub fn an_untracked_work_tree_file_is_all_added() {
	let fixture = Fixture::new();
	fixture.commit(&[("a.txt", "one\n")]);
	fixture.write("new.txt", "first\nsecond\n");

	let files = fixture.files(DiffTarget::WorkTree("new.txt".to_string()));

	assert_eq!(vec![("new.txt".to_string(), FileStatus::Added)], paths_and_statuses(&files));
	assert_eq!(
		vec![(LineKind::Added, "first".to_string()), (LineKind::Added, "second".to_string())],
		changed_lines(&files[0])
	);
}

#[test]
pub fn an_index_file_is_diffed_against_head() {
	let fixture = Fixture::new();
	fixture.commit(&[("a.txt", "one\n")]);
	fixture.write("a.txt", "one\nstaged\n");
	fixture.stage("a.txt");
	fixture.write("a.txt", "one\nstaged\nnot staged\n");

	let files = fixture.files(DiffTarget::Index("a.txt".to_string()));

	assert_eq!(vec![(LineKind::Added, "staged".to_string())], changed_lines(&files[0]));
}

#[test]
pub fn the_old_version_of_a_file_is_read_for_its_unchanged_lines() {
	let fixture = Fixture::new();
	fixture.commit(&[("a.txt", "one\ntwo\nthree\n")]);
	let oid = fixture.commit(&[("a.txt", "one\nTWO\nthree\n")]);

	let files = fixture.files(DiffTarget::Commit(oid));

	assert_eq!(
		vec!["one".to_string(), "two".to_string(), "three".to_string()],
		fixture.differ.old_content(&files[0]).unwrap()
	);
}

#[test]
pub fn hiding_whitespace_leaves_a_file_whose_whitespace_alone_changed_with_no_hunks() {
	let fixture = Fixture::new();
	fixture.commit(&[("a.txt", "x = 1\n")]);
	fixture.write("a.txt", "x  =  1\n");
	let hide = DiffSettings { ignore_whitespace: true };

	let shown = fixture.files(DiffTarget::WorkTree("a.txt".to_string()));
	let hidden = fixture.differ.files(&DiffTarget::WorkTree("a.txt".to_string()), hide).unwrap();

	assert_eq!(1, shown[0].hunks.len());
	assert!(!shown[0].whitespace_ignored);
	assert_eq!(0, hidden[0].hunks.len());
	assert!(hidden[0].whitespace_ignored);
}

#[test]
pub fn a_job_gets_the_open_files_marked_and_their_tokens_are_found_apart() {
	let fixture = Fixture::new();
	fixture.commit(&[("a.rs", "fn one() {}\n")]);
	let large: String = (0..=MAX_OPEN_FILE_LINES).map(|i| format!("let x{} = 1;\n", i)).collect();
	let oid = fixture.commit(&[("a.rs", "fn two() {}\n"), ("b.rs", &large)]);

	let job = fixture.differ.job(&DiffTarget::Commit(oid), DiffSettings::default());
	// The job holds only plain data, so that it can run on another thread
	let mut prepared = std::thread::spawn(move || job.take_files(&CancelToken::default()))
		.join()
		.unwrap()
		.unwrap()
		.unwrap();

	assert_eq!(vec![true, false], prepared.open);
	// Marked to draw at once, but not highlighted, which is the costly part
	assert!(prepared.files[0].emphasized);
	assert!(!prepared.files[0].highlighted);

	let tokens = highlight_open_files(prepared.files.clone(), &prepared.open, &CancelToken::default()).unwrap();
	// Only of the file that starts open
	let indices: Vec<usize> = tokens.iter().map(|(index, _)| *index).collect();
	assert_eq!(vec![0], indices);
	let (_, file_tokens) = tokens.into_iter().next().unwrap();
	let small = &mut prepared.files[0];
	assert!(small.set_tokens(file_tokens));
	assert!(small.hunks.iter().flat_map(|h| &h.lines).any(|l| !l.syntax.is_empty()));
}

#[test]
pub fn finding_tokens_stops_once_cancelled() {
	let fixture = Fixture::new();
	fixture.commit(&[("a.rs", "fn one() {}\n")]);
	let oid = fixture.commit(&[("a.rs", "fn two() {}\n")]);
	let prepared = fixture
		.differ
		.job(&DiffTarget::Commit(oid), DiffSettings::default())
		.take_files(&CancelToken::default())
		.unwrap()
		.unwrap();
	let cancel = CancelToken::default();
	cancel.cancel();

	assert!(highlight_open_files(prepared.files, &prepared.open, &cancel).is_none());
}

#[test]
pub fn a_cancelled_job_gives_nothing() {
	let fixture = Fixture::new();
	fixture.commit(&[("a.rs", "fn one() {}\n")]);
	let oid = fixture.commit(&[("a.rs", "fn two() {}\n")]);

	let job = fixture.differ.job(&DiffTarget::Commit(oid), DiffSettings::default());
	let cancel = CancelToken::default();
	cancel.cancel();

	assert!(job.take_files(&cancel).unwrap().is_none());
}

#[test]
pub fn a_job_cancelled_before_it_runs_does_not_take_the_diff() {
	let fixture = Fixture::new();
	// A commit with no parent: taking its diff fails, so a job that took it
	// would give the error rather than nothing
	let root = fixture.commit(&[("a.rs", "fn one() {}\n")]);

	let job = fixture.differ.job(&DiffTarget::Commit(root), DiffSettings::default());
	let cancel = CancelToken::default();
	cancel.cancel();

	assert!(matches!(job.take_files(&cancel), Ok(None)));
}
