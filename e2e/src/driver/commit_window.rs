use std::sync::Arc;

use waydriver::{Locator, PointerButton, Session};

use super::{ensure_no_alert, wait_for_outcome, xpath_literal};
use crate::error::Result;

const WINDOW: &str = "//Application[@name='Commit Window']";
/// The diff view is a text box too, but only the message is editable
const MESSAGE: &str = "//TextBox[@editable='true']";
const CONTROL_L: u32 = 0xffe3;

/// The two file lists of the commit window.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FileArea {
    WorkingDirectory,
    StagingArea,
}

impl FileArea {
    fn title(self) -> &'static str {
        match self {
            FileArea::WorkingDirectory => "Working Directory",
            FileArea::StagingArea => "Staging Area",
        }
    }
}

/// The commit window: the changed files, the stage buttons and the message.
pub struct CommitWindowDriver {
    session: Arc<Session>,
}

impl CommitWindowDriver {
    pub(crate) fn new(session: Arc<Session>) -> CommitWindowDriver {
        CommitWindowDriver { session }
    }

    fn window(&self) -> Locator {
        self.session.locate(WINDOW)
    }

    fn list(&self, area: FileArea) -> Locator {
        // Each list sits in a frame whose title is a label
        self.window().locate(&format!(
            "//Group[Label[@name={}]]//List",
            xpath_literal(area.title())
        ))
    }

    fn row(&self, area: FileArea, path: &str) -> Locator {
        self.list(area)
            .locate(&format!("//ListItem[.//Label[@name={}]]", xpath_literal(path)))
    }

    pub(crate) async fn wait_until_shown(&self) -> Result<()> {
        self.window().wait_for_visible().await?;
        Ok(())
    }

    /// The files listed in one of the two lists, top first.
    pub async fn files(&self, area: FileArea) -> Result<Vec<String>> {
        let labels = self.list(area).locate("//ListItem//Label").inspect_all().await?;
        Ok(labels.into_iter().filter_map(|label| label.name).collect())
    }

    pub async fn message(&self) -> Result<String> {
        Ok(self.window().locate(MESSAGE).text().await?)
    }

    /// Selects the files in a list with the pointer, as a user does: a click
    /// on the first, and Ctrl+click on the rest.
    ///
    /// AT-SPI's click on a row is its default action, which activates the row
    /// like a double click (and stages or unstages the file at once), so it
    /// is not used here.
    pub async fn select(&self, area: FileArea, paths: &[&str]) -> Result<()> {
        for (index, path) in paths.iter().enumerate() {
            let row = self.row(area, path);
            if index == 0 {
                row.pointer_click(PointerButton::Left).await?;
            } else {
                self.session.key_down(CONTROL_L).await?;
                let clicked = row.pointer_click(PointerButton::Left).await;
                self.session.key_up(CONTROL_L).await?;
                clicked?;
            }
        }
        Ok(())
    }

    /// Selects the files in the working directory list and presses Stage.
    pub async fn stage(&self, paths: &[&str]) -> Result<()> {
        ensure_no_alert(&self.session).await?;
        self.select(FileArea::WorkingDirectory, paths).await?;
        self.window().locate("//Button[@name='v Stage']").click().await?;
        self.wait_for_files(FileArea::StagingArea, paths, true, "the files to be staged")
            .await
    }

    /// Selects the files in the staging area list and presses Unstage.
    pub async fn unstage(&self, paths: &[&str]) -> Result<()> {
        ensure_no_alert(&self.session).await?;
        self.select(FileArea::StagingArea, paths).await?;
        self.window().locate("//Button[@name='^ Unstage']").click().await?;
        self.wait_for_files(FileArea::StagingArea, paths, false, "the files to be unstaged")
            .await
    }

    /// Selects the files in the working directory list and presses Revert.
    pub async fn revert(&self, paths: &[&str]) -> Result<()> {
        ensure_no_alert(&self.session).await?;
        self.select(FileArea::WorkingDirectory, paths).await?;
        self.window().locate("//Button[@name='Revert']").click().await?;
        self.wait_for_files(FileArea::WorkingDirectory, paths, false, "the files to be reverted")
            .await
    }

    /// Double-clicks a file in a list, which stages or unstages it.
    pub async fn double_click(&self, area: FileArea, path: &str) -> Result<()> {
        ensure_no_alert(&self.session).await?;
        self.row(area, path).double_click().await?;
        let (other, what) = match area {
            FileArea::WorkingDirectory => (FileArea::StagingArea, "the file to be staged"),
            FileArea::StagingArea => (FileArea::WorkingDirectory, "the file to be unstaged"),
        };
        self.wait_for_files(other, &[path], true, what).await
    }

    pub async fn is_amend(&self) -> Result<bool> {
        let info = self.window().locate("//Checkbox[@name='amend']").inspect_all().await?;
        Ok(info
            .first()
            .map(|info| info.states.iter().any(|state| state == "checked"))
            .unwrap_or(false))
    }

    pub async fn set_amend(&self, amend: bool) -> Result<()> {
        ensure_no_alert(&self.session).await?;
        if self.is_amend().await? != amend {
            self.window().locate("//Checkbox[@name='amend']").click().await?;
        }
        wait_for_outcome(&self.session, "the amend check box to change", || async {
            Ok(self.is_amend().await? == amend)
        })
        .await
    }

    /// Types the message into the message box, replacing what is there.
    pub async fn type_message(&self, message: &str) -> Result<()> {
        let message_box = self.window().locate(MESSAGE);
        message_box.fill(message).await?;
        message_box.wait_for_text(|text| text == message).await?;
        Ok(())
    }

    /// Types the message and presses Commit.
    pub async fn commit(&self, message: &str) -> Result<()> {
        ensure_no_alert(&self.session).await?;
        self.type_message(message).await?;
        self.window().locate("//Button[@name='Commit']").click().await?;
        self.wait_for_commit().await
    }

    /// Types the message and presses Ctrl+Enter in the message box.
    pub async fn commit_with_keyboard(&self, message: &str) -> Result<()> {
        ensure_no_alert(&self.session).await?;
        self.type_message(message).await?;
        self.session.press_chord("Ctrl+Return").await?;
        self.wait_for_commit().await
    }

    /// Presses Commit with whatever the message box holds.
    pub async fn press_commit(&self) -> Result<()> {
        ensure_no_alert(&self.session).await?;
        self.window().locate("//Button[@name='Commit']").click().await?;
        self.wait_for_commit().await
    }

    /// A commit clears the message box once it has refreshed both windows.
    async fn wait_for_commit(&self) -> Result<()> {
        wait_for_outcome(&self.session, "the commit to clear the message", || async {
            Ok(self.message().await?.is_empty())
        })
        .await
    }

    async fn wait_for_files(
        &self,
        area: FileArea,
        paths: &[&str],
        present: bool,
        what: &str,
    ) -> Result<()> {
        wait_for_outcome(&self.session, what, || async {
            let files = self.files(area).await?;
            Ok(paths
                .iter()
                .all(|path| files.iter().any(|file| file == path) == present))
        })
        .await
    }
}
