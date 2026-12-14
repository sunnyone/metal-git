//! Committing the staged files, kept apart from the commit window so that it
//! can be tested without a display.

use git2::{Error, Repository};

/// What the user is told when a commit is refused for its empty message, in
/// git's own words.
pub const EMPTY_MESSAGE_ERROR: &str = "Aborting commit due to empty commit message.";

/// Whether a commit message is empty. Like git, a message of only spaces and
/// newlines is empty too.
pub fn is_empty_message(message: &str) -> bool {
    message.trim().is_empty()
}

/// Commits the index on HEAD with the message, or with `to_amend` replaces
/// HEAD with the index and the message. An empty message is refused either
/// way, as git refuses it, and then nothing is written.
pub fn commit_index(repo: &Repository, message: &str, to_amend: bool) -> Result<(), Error> {
    if is_empty_message(message) {
        return Err(Error::from_str(EMPTY_MESSAGE_ERROR));
    }

    let signature = repo.signature()?;

    let head_ref = repo.head()?;
    let head_commit = head_ref.peel_to_commit()?;

    let mut index = repo.index()?;
    let tree_oid = index.write_tree()?;
    let tree = repo.find_tree(tree_oid)?;

    if !to_amend {
        repo.commit(
            Some("HEAD"),
            &signature,
            &signature,
            message,
            &tree,
            &[&head_commit],
        )?;
    } else {
        head_commit.amend(
            Some("HEAD"),
            Some(&signature),
            Some(&signature),
            None,
            Some(message),
            Some(&tree),
        )?;
    }

    Ok(())
}
