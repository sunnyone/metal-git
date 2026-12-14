use std::sync::Arc;

use waydriver::{Locator, Session};

use super::{ensure_no_alert, CommitWindowDriver};
use crate::error::{DriverError, Result};

/// The main window's title ends with " - Metal Git"
const WINDOW: &str = "//Application[contains(@name, ' - Metal Git')]";
/// The history is the list without buttons; the branch tree's rows are buttons
const HISTORY_ROWS: &str = "//List[not(.//Button)]//ListItem";
/// The toolbar button's name includes its badge ("Commit 1"), so match the start
const COMMIT_BUTTON: &str = "//Button[starts-with(@name, 'Commit')]";

/// The history window: the commit history, the branch tree and the toolbar.
pub struct HistoryWindowDriver {
    session: Arc<Session>,
}

impl HistoryWindowDriver {
    pub(crate) fn new(session: Arc<Session>) -> HistoryWindowDriver {
        HistoryWindowDriver { session }
    }

    fn window(&self) -> Locator {
        self.session.locate(WINDOW)
    }

    /// Waits until the window shows its toolbar.
    pub async fn wait_until_shown(&self) -> Result<()> {
        self.window()
            .locate("//Button[@name='Fetch']")
            .wait_for_visible()
            .await?;
        Ok(())
    }

    pub async fn title(&self) -> Result<String> {
        self.window()
            .name()
            .await?
            .ok_or_else(|| DriverError::NotFound("the history window's title".to_string()))
    }

    /// The subjects of the commits shown, top first, without the branch labels
    /// in front of them. Only the rows on screen are seen.
    pub async fn subjects(&self) -> Result<Vec<String>> {
        let rows = self.window().locate(HISTORY_ROWS).all().await?;
        let mut subjects = Vec::with_capacity(rows.len());
        for row in rows {
            let text = row.locate("//Label").first().name().await?.unwrap_or_default();
            subjects.push(strip_ref_labels(&text).to_string());
        }
        Ok(subjects)
    }

    /// Waits until the top commit of the history has this subject.
    pub async fn wait_for_top_subject(&self, subject: &str) -> Result<()> {
        let row = self.window().locate(HISTORY_ROWS).first();
        let label = row.locate("//Label").first();
        label
            .wait_for_text(|text| strip_ref_labels(text) == subject)
            .await
            .map_err(|error| match DriverError::from(error) {
                DriverError::Timeout(_) => {
                    DriverError::Timeout(format!("the top commit to be '{}'", subject))
                }
                other => other,
            })?;
        Ok(())
    }

    /// What the Commit button says about the changes (its tooltip).
    pub async fn commit_button_description(&self) -> Result<String> {
        Ok(self
            .window()
            .locate(COMMIT_BUTTON)
            .description()
            .await?
            .unwrap_or_default())
    }

    /// Presses Commit and returns the commit window it opens.
    pub async fn open_commit_window(&self) -> Result<CommitWindowDriver> {
        ensure_no_alert(&self.session).await?;
        self.window().locate(COMMIT_BUTTON).click().await?;
        let commit_window = CommitWindowDriver::new(self.session.clone());
        commit_window.wait_until_shown().await?;
        Ok(commit_window)
    }
}

/// "[master] [origin/master] subject" -> "subject"
fn strip_ref_labels(text: &str) -> &str {
    let mut rest = text;
    while rest.starts_with('[') {
        match rest.find("] ") {
            Some(end) => rest = &rest[end + 2..],
            None => break,
        }
    }
    rest
}

#[cfg(test)]
mod tests {
    use super::strip_ref_labels;

    #[test]
    fn ref_labels_are_stripped() {
        assert_eq!("first", strip_ref_labels("[master] first"));
        assert_eq!("first", strip_ref_labels("[master] [origin/master] first"));
        assert_eq!("first", strip_ref_labels("first"));
    }
}
