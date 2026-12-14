//! Staging, committing and amending through the commit window.

use metal_git_e2e::{DriverError, FileArea, Fixture, MetalGitApp, Result};

/// One commit, and a.txt changed in the work tree.
fn changed_repository() -> Fixture {
    let fixture = Fixture::new();
    fixture.commit_file("a.txt", "a\n", "first commit");
    fixture.write_file("a.txt", "changed\n");
    fixture
}

#[tokio::test(flavor = "multi_thread")]
async fn stage_and_commit_with_the_buttons() -> Result<()> {
    let fixture = changed_repository();
    let app = MetalGitApp::launch(&fixture, "stage_and_commit_with_the_buttons").await?;
    let result = async {
        let history = app.history_window();
        assert_eq!(
            "Commit: 1 changed file (0 staged)",
            history.commit_button_description().await?
        );

        let commit = history.open_commit_window().await?;
        assert_eq!(vec!["a.txt"], commit.files(FileArea::WorkingDirectory).await?);
        commit.stage(&["a.txt"]).await?;
        assert!(commit.files(FileArea::WorkingDirectory).await?.is_empty());
        commit.commit("second commit").await?;

        history.wait_for_top_subject("second commit").await?;
        assert_eq!(
            vec!["second commit", "first commit"],
            history.subjects().await?
        );
        assert_eq!("Commit: no changes", history.commit_button_description().await?);
        Ok(())
    }
    .await;
    app.finish(result).await?;

    let git = fixture.git();
    assert_eq!(vec!["second commit"], git.log_subjects("HEAD", 1));
    assert!(git.status_porcelain().is_empty());
    assert_eq!(Some("changed\n".to_string()), git.file("a.txt"));
    Ok(())
}

#[tokio::test(flavor = "multi_thread")]
async fn stage_with_a_double_click_and_commit_with_the_keyboard() -> Result<()> {
    let fixture = changed_repository();
    let app = MetalGitApp::launch(
        &fixture,
        "stage_with_a_double_click_and_commit_with_the_keyboard",
    )
    .await?;
    let result = async {
        let history = app.history_window();
        let commit = history.open_commit_window().await?;
        commit.double_click(FileArea::WorkingDirectory, "a.txt").await?;
        commit.commit_with_keyboard("second commit").await?;
        history.wait_for_top_subject("second commit").await?;
        Ok(())
    }
    .await;
    app.finish(result).await?;

    let git = fixture.git();
    assert_eq!(vec!["second commit"], git.log_subjects("HEAD", 1));
    assert!(git.status_porcelain().is_empty());
    Ok(())
}

#[tokio::test(flavor = "multi_thread")]
async fn amend_keeps_the_message_of_head() -> Result<()> {
    let fixture = changed_repository();
    let app = MetalGitApp::launch(&fixture, "amend_keeps_the_message_of_head").await?;
    let result = async {
        let history = app.history_window();
        let commit = history.open_commit_window().await?;
        commit.stage(&["a.txt"]).await?;
        // Turning amend on with an empty message brings in the message of HEAD
        commit.set_amend(true).await?;
        assert_eq!("first commit", commit.message().await?.trim_end());
        commit.press_commit().await?;
        history.wait_for_top_subject("first commit").await?;
        Ok(())
    }
    .await;
    app.finish(result).await?;

    let git = fixture.git();
    assert_eq!(1, git.commit_count("HEAD"));
    assert_eq!(vec!["first commit"], git.log_subjects("HEAD", 1));
    assert_eq!("changed\n", git.git(&["show", "HEAD:a.txt"]));
    assert!(git.status_porcelain().is_empty());
    Ok(())
}

#[tokio::test(flavor = "multi_thread")]
async fn amend_with_a_new_message() -> Result<()> {
    let fixture = changed_repository();
    let app = MetalGitApp::launch(&fixture, "amend_with_a_new_message").await?;
    let result = async {
        let history = app.history_window();
        let commit = history.open_commit_window().await?;
        commit.stage(&["a.txt"]).await?;
        commit.set_amend(true).await?;
        commit.commit("rewritten commit").await?;
        history.wait_for_top_subject("rewritten commit").await?;
        assert_eq!(vec!["rewritten commit"], history.subjects().await?);
        Ok(())
    }
    .await;
    app.finish(result).await?;

    let git = fixture.git();
    assert_eq!(1, git.commit_count("HEAD"));
    assert_eq!(vec!["rewritten commit"], git.log_subjects("HEAD", 1));
    Ok(())
}

#[tokio::test(flavor = "multi_thread")]
async fn unstage_and_revert() -> Result<()> {
    let fixture = Fixture::new();
    fixture.commit_file("a.txt", "a\n", "add a");
    fixture.commit_file("b.txt", "b\n", "add b");
    fixture.write_file("a.txt", "changed a\n");
    fixture.write_file("b.txt", "changed b\n");
    fixture.write_file("c.txt", "new c\n");

    let app = MetalGitApp::launch(&fixture, "unstage_and_revert").await?;
    let result = async {
        let commit = app.history_window().open_commit_window().await?;
        commit.stage(&["a.txt", "b.txt"]).await?;
        assert_eq!(vec!["a.txt", "b.txt"], commit.files(FileArea::StagingArea).await?);

        commit.unstage(&["b.txt"]).await?;
        assert_eq!(vec!["a.txt"], commit.files(FileArea::StagingArea).await?);

        // b.txt goes back to HEAD, and c.txt, which git does not track, is removed
        commit.revert(&["b.txt", "c.txt"]).await?;
        assert!(commit.files(FileArea::WorkingDirectory).await?.is_empty());
        Ok(())
    }
    .await;
    app.finish(result).await?;

    let git = fixture.git();
    assert_eq!(vec!["M  a.txt"], git.status_porcelain());
    assert_eq!(Some("b\n".to_string()), git.file("b.txt"));
    assert_eq!(None, git.file("c.txt"));
    Ok(())
}

#[tokio::test(flavor = "multi_thread")]
async fn a_failed_stage_is_reported() -> Result<()> {
    let fixture = changed_repository();
    let app = MetalGitApp::launch(&fixture, "a_failed_stage_is_reported").await?;
    let result = async {
        let commit = app.history_window().open_commit_window().await?;
        // Another git process holds the index
        std::fs::write(fixture.work().join(".git/index.lock"), "").unwrap();
        match commit.stage(&["a.txt"]).await {
            Err(DriverError::UnexpectedDialog(dialog)) => {
                assert!(dialog.message.contains("Failed to stage"), "unexpected dialog: {dialog}");
                assert_eq!(vec!["Close"], dialog.buttons);
            }
            other => panic!("expected the app to report an error, got {:?}", other),
        }
        // The dialog stays open until the scenario answers it
        app.dialog().press("Close").await?;
        assert_eq!(vec!["a.txt"], commit.files(FileArea::WorkingDirectory).await?);
        Ok(())
    }
    .await;
    app.finish(result).await?;

    std::fs::remove_file(fixture.work().join(".git/index.lock")).unwrap();
    assert!(fixture.git().staged_paths().is_empty());
    Ok(())
}
