extern crate metal_git;

use git2::{Oid, Repository, Signature};
use metal_git::commit_operation::{commit_index, is_empty_message, EMPTY_MESSAGE_ERROR};
use std::fs;
use tempfile::TempDir;

/// A repository with one commit and a new file staged on it.
fn repo_with_staged_file() -> (TempDir, Repository) {
	let temp_dir = TempDir::with_prefix("commit-operation").unwrap();
	let repo = Repository::init(temp_dir.path()).unwrap();
	{
		let mut config = repo.config().unwrap();
		config.set_str("user.name", "test").unwrap();
		config.set_str("user.email", "test@example.com").unwrap();
	}

	{
		let signature = Signature::now("test", "test@example.com").unwrap();
		let tree_oid = repo.treebuilder(None).unwrap().write().unwrap();
		let tree = repo.find_tree(tree_oid).unwrap();
		repo.commit(Some("HEAD"), &signature, &signature, "root\n", &tree, &[]).unwrap();
	}

	fs::write(temp_dir.path().join("staged.txt"), "staged\n").unwrap();
	let mut index = repo.index().unwrap();
	index.add_path(std::path::Path::new("staged.txt")).unwrap();
	index.write().unwrap();

	(temp_dir, repo)
}

fn head_oid(repo: &Repository) -> Oid {
	repo.head().unwrap().target().unwrap()
}

fn head_message(repo: &Repository) -> String {
	repo.head().unwrap().peel_to_commit().unwrap().message().unwrap().to_string()
}

#[test]
pub fn empty_message_is_empty() {
	assert!(is_empty_message(""));
}

#[test]
pub fn message_of_only_whitespace_is_empty() {
	assert!(is_empty_message(" "));
	assert!(is_empty_message("\n\n"));
	assert!(is_empty_message(" \t\r\n  \n"));
}

#[test]
pub fn message_with_text_is_not_empty() {
	assert!(!is_empty_message("a"));
	assert!(!is_empty_message("\n  subject  \n"));
}

#[test]
pub fn commits_with_message() {
	let (_temp_dir, repo) = repo_with_staged_file();
	let root = head_oid(&repo);

	commit_index(&repo, "add staged\n", false).unwrap();

	let head = repo.head().unwrap().peel_to_commit().unwrap();
	assert_eq!("add staged\n", head.message().unwrap());
	assert_eq!(vec![root], head.parent_ids().collect::<Vec<_>>());
	assert!(head.tree().unwrap().get_name("staged.txt").is_some());
}

#[test]
pub fn refuses_commit_with_empty_message() {
	let (_temp_dir, repo) = repo_with_staged_file();
	let root = head_oid(&repo);

	let error = commit_index(&repo, "", false).unwrap_err();

	assert_eq!(EMPTY_MESSAGE_ERROR, error.message());
	assert_eq!(root, head_oid(&repo));
}

#[test]
pub fn refuses_commit_with_message_of_only_whitespace() {
	let (_temp_dir, repo) = repo_with_staged_file();
	let root = head_oid(&repo);

	let error = commit_index(&repo, "  \n\n", false).unwrap_err();

	assert_eq!(EMPTY_MESSAGE_ERROR, error.message());
	assert_eq!(root, head_oid(&repo));
}

#[test]
pub fn amends_with_message() {
	let (_temp_dir, repo) = repo_with_staged_file();
	let root = head_oid(&repo);

	commit_index(&repo, "root amended\n", true).unwrap();

	let head = repo.head().unwrap().peel_to_commit().unwrap();
	assert_ne!(root, head.id());
	assert_eq!("root amended\n", head.message().unwrap());
	assert_eq!(0, head.parent_count());
	assert!(head.tree().unwrap().get_name("staged.txt").is_some());
}

#[test]
pub fn refuses_amend_with_empty_message() {
	let (_temp_dir, repo) = repo_with_staged_file();
	let root = head_oid(&repo);

	let error = commit_index(&repo, " \n", true).unwrap_err();

	assert_eq!(EMPTY_MESSAGE_ERROR, error.message());
	assert_eq!(root, head_oid(&repo));
	assert_eq!("root\n", head_message(&repo));
}
