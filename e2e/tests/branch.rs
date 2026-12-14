//! Switching branches from the branch tree and from the history.

use metal_git_e2e::{DriverError, Fixture, MetalGitApp, Result};

/// master has two commits; feature points at the first one.
fn two_branches() -> Fixture {
    let fixture = Fixture::new();
    fixture.commit_file("a.txt", "a\n", "first commit");
    fixture.git().git(&["branch", "feature"]);
    fixture.commit_file("a.txt", "b\n", "second commit");
    fixture
}

#[tokio::test(flavor = "multi_thread")]
async fn check_out_from_the_branch_tree() -> Result<()> {
    let fixture = two_branches();
    let app = MetalGitApp::launch(&fixture, "check_out_from_the_branch_tree").await?;
    let result = async {
        let history = app.history_window();
        assert_eq!(Some("master".to_string()), history.current_branch_in_tree().await?);

        assert_eq!("feature", history.check_out_in_branch_tree("feature").await?);
        assert_eq!(Some("feature".to_string()), history.current_branch_in_tree().await?);
        assert!(history.title().await?.starts_with("[feature] "));
        Ok(())
    }
    .await;
    app.finish(result).await?;

    let git = fixture.git();
    assert_eq!(Some("feature".to_string()), git.current_branch());
    assert_eq!(Some("a\n".to_string()), git.file("a.txt"));
    Ok(())
}

#[tokio::test(flavor = "multi_thread")]
async fn switch_from_a_history_row() -> Result<()> {
    let fixture = two_branches();
    let app = MetalGitApp::launch(&fixture, "switch_from_a_history_row").await?;
    let result = async {
        let history = app.history_window();
        // Only feature points at the first commit
        assert_eq!(1, history.switch_candidate_count("first commit").await?);
        assert_eq!("feature", history.switch_from_history_row("first commit", 0).await?);
        assert_eq!(Some("feature".to_string()), history.current_branch_in_tree().await?);
        Ok(())
    }
    .await;
    app.finish(result).await?;

    let git = fixture.git();
    assert_eq!(Some("feature".to_string()), git.current_branch());
    assert_eq!(Some("a\n".to_string()), git.file("a.txt"));
    Ok(())
}

#[tokio::test(flavor = "multi_thread")]
async fn switch_to_a_remote_branch_creates_a_tracking_branch() -> Result<()> {
    let fixture = Fixture::new();
    fixture.commit_file("a.txt", "a\n", "first commit");
    let remote = fixture.add_remote("origin");
    let git = fixture.git();
    git.git(&["push", "-q", "origin", "master"]);
    // Somebody else pushes topic; the work tree has only fetched it
    let other = fixture.other_clone(&remote);
    other.git(&["switch", "-q", "-c", "topic"]);
    std::fs::write(other.dir().join("t.txt"), "t\n").unwrap();
    other.git(&["add", "t.txt"]);
    other.git(&["commit", "-q", "-m", "topic commit"]);
    other.git(&["push", "-q", "origin", "topic"]);
    git.git(&["fetch", "-q", "origin"]);

    let app = MetalGitApp::launch(
        &fixture,
        "switch_to_a_remote_branch_creates_a_tracking_branch",
    )
    .await?;
    let result = async {
        let history = app.history_window();
        assert_eq!(1, history.switch_candidate_count("topic commit").await?);
        assert_eq!("topic", history.switch_from_history_row("topic commit", 0).await?);
        Ok(())
    }
    .await;
    app.finish(result).await?;

    assert_eq!(Some("topic".to_string()), git.current_branch());
    assert_eq!(Some("origin/topic".to_string()), git.upstream("topic"));
    assert_eq!(Some("t\n".to_string()), git.file("t.txt"));
    Ok(())
}

#[tokio::test(flavor = "multi_thread")]
async fn a_switch_that_would_lose_changes_is_reported() -> Result<()> {
    let fixture = two_branches();
    // feature has a different a.txt, so checking it out would overwrite this
    fixture.write_file("a.txt", "changed\n");
    let app = MetalGitApp::launch(&fixture, "a_switch_that_would_lose_changes_is_reported").await?;
    let result = async {
        let history = app.history_window();
        match history.check_out_in_branch_tree("feature").await {
            Err(DriverError::UnexpectedDialog(dialog)) => assert!(
                dialog.message.contains("Switch branch failed") && dialog.message.contains("conflict"),
                "unexpected dialog: {dialog}"
            ),
            other => panic!("expected the app to report an error, got {:?}", other),
        }
        app.dialog().press("Close").await?;
        assert_eq!(Some("master".to_string()), history.current_branch_in_tree().await?);
        Ok(())
    }
    .await;
    app.finish(result).await?;

    let git = fixture.git();
    assert_eq!(Some("master".to_string()), git.current_branch());
    assert_eq!(Some("changed\n".to_string()), git.file("a.txt"));
    Ok(())
}
