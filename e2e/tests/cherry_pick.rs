//! Cherry-picking a commit from the history.

use metal_git_e2e::{Fixture, MetalGitApp, Result};

#[tokio::test(flavor = "multi_thread")]
async fn cherry_pick_from_a_history_row() -> Result<()> {
    let fixture = Fixture::new();
    fixture.commit_file("a.txt", "a\n", "first commit");
    let git = fixture.git();
    git.git(&["switch", "-q", "-c", "feature"]);
    fixture.commit_file("b.txt", "b\n", "feature commit");
    git.git(&["switch", "-q", "master"]);
    fixture.commit_file("a.txt", "master\n", "master commit");
    let master_before = git.rev_parse("master");

    let app = MetalGitApp::launch(&fixture, "cherry_pick_from_a_history_row").await?;
    let result = async {
        let history = app.history_window();
        let message = history.cherry_pick_from_history_row("feature commit").await?;
        assert!(message.contains(" onto master as "), "{}", message);
        history.wait_for_top_subject("feature commit").await?;
        Ok(())
    }
    .await;
    app.finish(result).await?;

    assert_eq!(Some("master".to_string()), git.current_branch());
    assert_eq!(vec!["feature commit".to_string(), "master commit".to_string()], git.log_subjects("master", 2));
    assert_eq!(master_before, git.rev_parse("master~1"));
    assert_eq!(Some("b\n".to_string()), git.file("b.txt"));
    assert_eq!(Some("master\n".to_string()), git.file("a.txt"));
    assert!(git.status_porcelain().is_empty());
    Ok(())
}
