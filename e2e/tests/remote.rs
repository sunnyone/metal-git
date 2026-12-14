//! Fetching, pulling and pushing with a remote on the same disk.

use metal_git_e2e::{DriverError, Fixture, GitCli, MetalGitApp, Result};

/// master pushed to origin and tracking it, and a second clone of origin
/// that can push what the work tree has not seen.
fn cloned_repository() -> (Fixture, GitCli) {
    let fixture = Fixture::new();
    fixture.commit_file("a.txt", "a\n", "first commit");
    let remote = fixture.add_remote("origin");
    fixture.git().git(&["push", "-q", "-u", "origin", "master"]);
    let other = fixture.other_clone(&remote);
    (fixture, other)
}

/// Commits a file in the other clone and pushes it to origin.
fn push_from_other(other: &GitCli, path: &str, message: &str) {
    std::fs::write(other.dir().join(path), format!("{message}\n")).unwrap();
    other.git(&["add", path]);
    other.git(&["commit", "-q", "-m", message]);
    other.git(&["push", "-q", "origin", "HEAD"]);
}

#[tokio::test(flavor = "multi_thread")]
async fn fetch_and_pull() -> Result<()> {
    let (fixture, other) = cloned_repository();
    push_from_other(&other, "b.txt", "remote commit");
    let app = MetalGitApp::launch(&fixture, "fetch_and_pull").await?;
    let result = async {
        let history = app.history_window();
        assert_eq!(
            "master is up to date with origin/master as of the last fetch",
            history.button_description("Pull").await?
        );

        let message = history.fetch().await?;
        assert!(message.starts_with("Fetched origin: "), "unexpected message: {message}");
        assert_eq!(
            "Pull 1 commit from origin/master into master (as of the last fetch)",
            history.button_description("Pull").await?
        );

        assert_eq!(
            "Pulled 1 commit from origin/master into master",
            history.pull().await?
        );
        history.wait_for_top_subject("remote commit").await?;
        Ok(())
    }
    .await;
    app.finish(result).await?;

    let git = fixture.git();
    assert_eq!(other.rev_parse("HEAD"), git.rev_parse("HEAD"));
    assert_eq!(Some("remote commit\n".to_string()), git.file("b.txt"));
    Ok(())
}

#[tokio::test(flavor = "multi_thread")]
async fn a_pull_that_cannot_fast_forward_is_reported() -> Result<()> {
    let (fixture, other) = cloned_repository();
    push_from_other(&other, "b.txt", "remote commit");
    fixture.commit_file("c.txt", "c\n", "local commit");
    let app = MetalGitApp::launch(&fixture, "a_pull_that_cannot_fast_forward_is_reported").await?;
    let result = async {
        let history = app.history_window();
        match history.pull().await {
            Err(DriverError::UnexpectedDialog(dialog)) => {
                assert!(dialog.message.starts_with("Pull failed: "), "unexpected dialog: {dialog}")
            }
            other => panic!("expected the app to report an error, got {:?}", other),
        }
        app.dialog().press("Close").await?;
        Ok(())
    }
    .await;
    app.finish(result).await?;

    // The pull fetched, then left master where it was
    let git = fixture.git();
    assert_eq!(vec!["local commit"], git.log_subjects("master", 1));
    assert_eq!(other.rev_parse("HEAD"), git.rev_parse("origin/master"));
    Ok(())
}

#[tokio::test(flavor = "multi_thread")]
async fn push_a_commit() -> Result<()> {
    let (fixture, _other) = cloned_repository();
    fixture.commit_file("b.txt", "b\n", "local commit");
    let app = MetalGitApp::launch(&fixture, "push_a_commit").await?;
    let result = async {
        let history = app.history_window();
        assert_eq!(
            "Push 1 commit from master to origin/master",
            history.button_description("Push").await?
        );

        let dialog = history.open_push_dialog().await?;
        assert_eq!("Push", dialog.push_button_label().await?);
        assert!(dialog.labels().await?.iter().any(|label| label == "local commit"));
        assert_eq!(
            "Pushed 1 commit from master to origin/master",
            dialog.push().await?
        );
        assert_eq!(
            "master is up to date with origin/master",
            history.button_description("Push").await?
        );
        Ok(())
    }
    .await;
    app.finish(result).await?;

    let git = fixture.git();
    assert_eq!(git.rev_parse("HEAD"), git.rev_parse("origin/master"));
    assert_eq!(git.rev_parse("HEAD"), git.rev_parse_in_remote("origin", "master"));
    Ok(())
}

#[tokio::test(flavor = "multi_thread")]
async fn push_a_new_branch_and_track_it() -> Result<()> {
    let (fixture, _other) = cloned_repository();
    fixture.git().git(&["switch", "-q", "-c", "feature"]);
    fixture.commit_file("b.txt", "b\n", "feature commit");
    let app = MetalGitApp::launch(&fixture, "push_a_new_branch_and_track_it").await?;
    let result = async {
        let history = app.history_window();
        assert_eq!(
            "feature has no upstream. Push it to a new remote branch",
            history.button_description("Push").await?
        );

        let dialog = history.open_push_dialog().await?;
        assert_eq!("Set origin/feature as upstream", dialog.upstream_label().await?);
        dialog.set_upstream(true).await?;
        assert_eq!(
            "Pushed feature to a new branch origin/feature",
            dialog.push().await?
        );
        Ok(())
    }
    .await;
    app.finish(result).await?;

    let git = fixture.git();
    assert_eq!(Some("origin/feature".to_string()), git.upstream("feature"));
    assert_eq!(git.rev_parse("feature"), git.rev_parse_in_remote("origin", "feature"));
    Ok(())
}

#[tokio::test(flavor = "multi_thread")]
async fn a_rejected_push_is_reported() -> Result<()> {
    let (fixture, other) = cloned_repository();
    // origin moved on, and the work tree has not fetched it
    push_from_other(&other, "b.txt", "remote commit");
    fixture.commit_file("c.txt", "c\n", "local commit");
    let app = MetalGitApp::launch(&fixture, "a_rejected_push_is_reported").await?;
    let result = async {
        let dialog = app.history_window().open_push_dialog().await?;
        match dialog.push().await {
            Err(DriverError::UnexpectedDialog(dialog)) => {
                assert!(dialog.message.starts_with("Push failed: "), "unexpected dialog: {dialog}")
            }
            other => panic!("expected the app to report an error, got {:?}", other),
        }
        app.dialog().press("Close").await?;
        Ok(())
    }
    .await;
    app.finish(result).await?;

    let git = fixture.git();
    assert_eq!(other.rev_parse("HEAD"), git.rev_parse_in_remote("origin", "master"));
    Ok(())
}

/// master pushed as "draft", then rewritten locally as "final", so a plain
/// push cannot go and a force push would replace "draft".
fn rewritten_repository() -> (Fixture, GitCli) {
    let (fixture, other) = cloned_repository();
    fixture.commit_file("b.txt", "draft\n", "draft");
    let git = fixture.git();
    git.git(&["push", "-q", "origin", "master"]);
    fixture.write_file("b.txt", "final\n");
    git.git(&["commit", "-q", "-a", "--amend", "-m", "final"]);
    (fixture, other)
}

#[tokio::test(flavor = "multi_thread")]
async fn force_push_after_confirming() -> Result<()> {
    let (fixture, _other) = rewritten_repository();
    let app = MetalGitApp::launch(&fixture, "force_push_after_confirming").await?;
    let result = async {
        let dialog = app.history_window().open_push_dialog().await?;
        dialog.set_force(true).await?;
        assert_eq!("Force Push…", dialog.push_button_label().await?);

        let confirmation = dialog.force_push().await?;
        let question = confirmation.read().await?;
        assert!(
            question.message.contains("Force push master to origin/master?"),
            "unexpected confirmation: {question}"
        );
        assert_eq!(vec!["Cancel", "Force Push"], question.buttons);
        assert_eq!("Force pushed master to origin/master", confirmation.confirm().await?);
        Ok(())
    }
    .await;
    app.finish(result).await?;

    let git = fixture.git();
    assert_eq!(git.rev_parse("HEAD"), git.rev_parse_in_remote("origin", "master"));
    Ok(())
}

#[tokio::test(flavor = "multi_thread")]
async fn cancelling_a_force_push_changes_nothing() -> Result<()> {
    let (fixture, _other) = rewritten_repository();
    let draft = fixture.git().rev_parse("origin/master");
    let app = MetalGitApp::launch(&fixture, "cancelling_a_force_push_changes_nothing").await?;
    let result = async {
        let dialog = app.history_window().open_push_dialog().await?;
        dialog.set_force(true).await?;
        // Cancel answers only the confirmation; the push dialog stays
        let dialog = dialog.force_push().await?.cancel().await?;
        dialog.cancel().await?;
        Ok(())
    }
    .await;
    app.finish(result).await?;

    assert_eq!(draft, fixture.git().rev_parse_in_remote("origin", "master"));
    Ok(())
}

#[tokio::test(flavor = "multi_thread")]
async fn a_force_push_is_refused_when_origin_moved_since_the_fetch() -> Result<()> {
    let (fixture, other) = rewritten_repository();
    // Somebody builds on "draft" after the work tree last fetched
    other.git(&["pull", "-q", "origin", "master"]);
    push_from_other(&other, "c.txt", "other commit");
    let app = MetalGitApp::launch(
        &fixture,
        "a_force_push_is_refused_when_origin_moved_since_the_fetch",
    )
    .await?;
    let result = async {
        let dialog = app.history_window().open_push_dialog().await?;
        dialog.set_force(true).await?;
        match dialog.force_push().await?.confirm().await {
            Err(DriverError::UnexpectedDialog(dialog)) => {
                assert!(dialog.message.starts_with("Push failed: "), "unexpected dialog: {dialog}")
            }
            other => panic!("expected the app to refuse the push, got {:?}", other),
        }
        app.dialog().press("Close").await?;
        Ok(())
    }
    .await;
    app.finish(result).await?;

    // The other user's commit is still there
    assert_eq!(other.rev_parse("HEAD"), fixture.git().rev_parse_in_remote("origin", "master"));
    Ok(())
}
