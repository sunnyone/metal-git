//! The files of a commit as a tree: the entries of each of its folders, read
//! from the repository one folder at a time, as the folders are opened.

use git2::{Error, ObjectType, Oid, Repository, TreeEntry};
use std::cmp::Ordering;

/// The mode git gives a submodule, a commit inside a tree.
const SUBMODULE_MODE: i32 = 0o160000;
const SYMLINK_MODE: i32 = 0o120000;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CommitTreeKind {
    Folder,
    File,
    Symlink,
    Submodule,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CommitTreeEntry {
    /// The name in its folder
    pub name: String,
    /// The path from the top of the tree, with `/` between the names
    pub path: String,
    pub kind: CommitTreeKind,
    /// The tree of a folder, the blob of a file or a link, or the commit of a submodule
    pub oid: Oid,
}

impl CommitTreeEntry {
    /// The text of its row: a folder ends with `/`, as in `git ls-tree`'s
    /// listings that tell them apart, and a submodule shows its commit.
    pub fn label(&self) -> String {
        match self.kind {
            CommitTreeKind::Folder => format!("{}/", self.name),
            CommitTreeKind::Submodule => format!("{} @ {}", self.name, short_id(self.oid)),
            CommitTreeKind::File | CommitTreeKind::Symlink => self.name.clone(),
        }
    }
}

fn short_id(oid: Oid) -> String {
    oid.to_string().chars().take(7).collect()
}

/// The tree of a commit.
pub fn commit_tree_oid(repo: &Repository, commit: Oid) -> Result<Oid, Error> {
    Ok(repo.find_commit(commit)?.tree_id())
}

/// The entries of the tree `tree`, which is at `parent_path` ("" at the top):
/// the folders first, then the other entries, each by name.
pub fn list_tree(repo: &Repository, tree: Oid, parent_path: &str) -> Result<Vec<CommitTreeEntry>, Error> {
    let tree = repo.find_tree(tree)?;
    let mut entries = tree
        .iter()
        .map(|entry| tree_entry(&entry, parent_path))
        .collect::<Vec<_>>();
    entries.sort_by(compare_entries);
    Ok(entries)
}

fn tree_entry(entry: &TreeEntry, parent_path: &str) -> CommitTreeEntry {
    // A name need not be UTF-8; it is shown as well as it can be
    let name = String::from_utf8_lossy(entry.name_bytes()).into_owned();
    let path = if parent_path.is_empty() {
        name.clone()
    } else {
        format!("{parent_path}/{name}")
    };
    let kind = match (entry.kind(), entry.filemode()) {
        (Some(ObjectType::Tree), _) => CommitTreeKind::Folder,
        (Some(ObjectType::Commit), _) | (_, SUBMODULE_MODE) => CommitTreeKind::Submodule,
        (_, SYMLINK_MODE) => CommitTreeKind::Symlink,
        _ => CommitTreeKind::File,
    };
    CommitTreeEntry { name, path, kind, oid: entry.id() }
}

fn compare_entries(a: &CommitTreeEntry, b: &CommitTreeEntry) -> Ordering {
    let is_folder = |entry: &CommitTreeEntry| entry.kind == CommitTreeKind::Folder;
    is_folder(b)
        .cmp(&is_folder(a))
        .then_with(|| a.name.cmp(&b.name))
}

#[cfg(test)]
mod tests {
    use super::*;
    use git2::Signature;
    use tempfile::TempDir;

    fn blob(repo: &Repository, content: &str) -> Oid {
        repo.blob(content.as_bytes()).unwrap()
    }

    /// A commit with `README`, `link` to it, `src/main.rs`, `src/ui/view.rs`,
    /// `b.txt` and the submodule `vendor`.
    fn commit_with_folders(repo: &Repository) -> Oid {
        let mut ui = repo.treebuilder(None).unwrap();
        ui.insert("view.rs", blob(repo, "view"), 0o100644).unwrap();
        let ui = ui.write().unwrap();
        let mut src = repo.treebuilder(None).unwrap();
        src.insert("main.rs", blob(repo, "main"), 0o100644).unwrap();
        src.insert("ui", ui, 0o040000).unwrap();
        let src = src.write().unwrap();
        let mut root = repo.treebuilder(None).unwrap();
        root.insert("b.txt", blob(repo, "b"), 0o100644).unwrap();
        root.insert("README", blob(repo, "readme"), 0o100644).unwrap();
        root.insert("link", blob(repo, "README"), 0o120000).unwrap();
        root.insert("src", src, 0o040000).unwrap();
        let submodule = Oid::from_str("1234567890123456789012345678901234567890").unwrap();
        root.insert("vendor", submodule, 0o160000).unwrap();
        let tree = repo.find_tree(root.write().unwrap()).unwrap();
        let signature = Signature::now("test", "test@example.com").unwrap();
        repo.commit(None, &signature, &signature, "files", &tree, &[]).unwrap()
    }

    fn labels(entries: &[CommitTreeEntry]) -> Vec<String> {
        entries.iter().map(CommitTreeEntry::label).collect()
    }

    #[test]
    fn should_list_the_folders_first_then_the_files() {
        let temp_dir = TempDir::with_prefix("commit-tree").unwrap();
        let repo = Repository::init(temp_dir.path()).unwrap();
        let commit = commit_with_folders(&repo);

        let top = list_tree(&repo, commit_tree_oid(&repo, commit).unwrap(), "").unwrap();
        assert_eq!(vec!["src/", "README", "b.txt", "link", "vendor @ 1234567"], labels(&top));
        let kinds = top.iter().map(|entry| entry.kind).collect::<Vec<_>>();
        assert_eq!(
            vec![
                CommitTreeKind::Folder,
                CommitTreeKind::File,
                CommitTreeKind::File,
                CommitTreeKind::Symlink,
                CommitTreeKind::Submodule,
            ],
            kinds
        );
    }

    #[test]
    fn should_give_the_entries_of_a_folder_their_paths() {
        let temp_dir = TempDir::with_prefix("commit-tree-paths").unwrap();
        let repo = Repository::init(temp_dir.path()).unwrap();
        let commit = commit_with_folders(&repo);

        let top = list_tree(&repo, commit_tree_oid(&repo, commit).unwrap(), "").unwrap();
        let src = &top[0];
        assert_eq!("src", src.path);
        let src_entries = list_tree(&repo, src.oid, &src.path).unwrap();
        assert_eq!(vec!["ui/", "main.rs"], labels(&src_entries));
        let ui_entries = list_tree(&repo, src_entries[0].oid, &src_entries[0].path).unwrap();
        assert_eq!(
            vec!["src/ui/view.rs"],
            ui_entries.iter().map(|entry| entry.path.as_str()).collect::<Vec<_>>()
        );
    }
}
