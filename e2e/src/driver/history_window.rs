use std::sync::Arc;

use waydriver::{Locator, PointerButton, Session};

use super::{ensure_no_dialog, wait_for_status, xpath_literal, CommitWindowDriver, PushDialogDriver};
use crate::error::{DriverError, Result};

/// The main window's title ends with " - Metal Git"
const WINDOW: &str = "//Application[contains(@name, ' - Metal Git')]";
const HISTORY_ROWS: &str = "//List[@name='History']//ListItem";
const COMMIT_BUTTON: &str = "//Button[@name='Commit']";
/// Each row of the branch tree holds an expander named after the row
const BRANCH_ROW_NAMES: &str = "//List[@name='Branches']//ListItem/Button";
const CURRENT_BRANCH_DESCRIPTION: &str = "Current branch";
/// The context menus are popovers, outside the window in the tree
const MENU_ITEMS: &str = "//Menu//MenuItem";
const SUBMENU_ITEM: &str = "//Menu//MenuItem[@expandable='true']";
const SWITCHED_PREFIX: &str = "Switched to ";
const CHERRY_PICKED_PREFIX: &str = "Cherry-picked ";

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
        self.button_description("Commit").await
    }

    /// What a toolbar button says about its state (its tooltip): for Pull and
    /// Push, how many commits they would move and where.
    pub async fn button_description(&self, name: &str) -> Result<String> {
        Ok(self
            .window()
            .locate(&format!("//Button[@name={}]", xpath_literal(name)))
            .description()
            .await?
            .unwrap_or_default())
    }

    /// The message of the status bar.
    pub async fn status_message(&self) -> Result<String> {
        status_message(&self.session).await
    }

    /// The labels of the branch tree's rows on screen, top first: the scopes,
    /// the folders and the references.
    pub async fn branch_tree_labels(&self) -> Result<Vec<String>> {
        let rows = self.window().locate(BRANCH_ROW_NAMES).inspect_all().await?;
        Ok(rows.into_iter().filter_map(|row| row.name).collect())
    }

    /// The branch the branch tree marks as current.
    pub async fn current_branch_in_tree(&self) -> Result<Option<String>> {
        let rows = self.window().locate(BRANCH_ROW_NAMES).inspect_all().await?;
        Ok(rows
            .into_iter()
            .find(|row| row.description.as_deref() == Some(CURRENT_BRANCH_DESCRIPTION))
            .and_then(|row| row.name))
    }

    /// Checks out a branch by activating its row in the branch tree, as a
    /// double click or Enter does. Returns the branch HEAD is on afterwards,
    /// as the status bar reports it.
    pub async fn check_out_in_branch_tree(&self, label: &str) -> Result<String> {
        ensure_no_dialog(&self.session).await?;
        let before = self.status_message().await?;
        // Activating the row through AT-SPI does not reach the list view, so
        // select it and press Enter, as a keyboard user does
        let row = format!(
            "//List[@name='Branches']//ListItem[Button[@name={}]]",
            xpath_literal(label)
        );
        select_with_pointer(&self.window(), &row).await?;
        self.session.press_chord("Return").await?;
        self.wait_for_switch(&before).await
    }

    /// The number of branches the menu of a history row offers to switch to.
    /// GTK 4.14 gives menu items no accessible names, so they are counted
    /// and chosen by position: the order of the menu.
    pub async fn switch_candidate_count(&self, subject: &str) -> Result<usize> {
        self.open_switch_submenu(subject).await?;
        let count = self.candidates().all().await?.len();
        self.session.press_chord("Escape").await?;
        self.session.locate(MENU_ITEMS).wait_for_count(0).await.ok();
        Ok(count)
    }

    /// Switches with the menu of the history row with this subject, picking
    /// the candidate at `position` (from 0). The menu is opened from the
    /// keyboard, with Shift+F10. Returns the branch HEAD is on afterwards.
    pub async fn switch_from_history_row(&self, subject: &str, position: usize) -> Result<String> {
        ensure_no_dialog(&self.session).await?;
        let before = self.status_message().await?;
        self.open_switch_submenu(subject).await?;
        let candidates = self.candidates().all().await?;
        let candidate = candidates.get(position).ok_or_else(|| {
            DriverError::NotFound(format!(
                "candidate {} of {} in the menu of '{}'",
                position,
                candidates.len(),
                subject
            ))
        })?;
        candidate.click().await?;
        self.wait_for_switch(&before).await
    }

    /// Opens the menu of the history row whose subject contains `subject`,
    /// chooses "Cherry-pick" and waits until it finishes. Returns the status
    /// bar's message, like "Cherry-picked 1234567 onto master as 89abcde".
    pub async fn cherry_pick_from_history_row(&self, subject: &str) -> Result<String> {
        ensure_no_dialog(&self.session).await?;
        let before = self.status_message().await?;
        self.open_row_menu(subject).await?;
        // The items have no names to find them by. "Switch branch" comes
        // first and has the focus, and "Cherry-pick" is next.
        self.session.locate(MENU_ITEMS).first().wait_for_visible().await?;
        self.session.press_chord("Down").await?;
        self.session.press_chord("Return").await?;
        wait_for_status(&self.session, &before, "the cherry-pick to finish", |message| {
            message.starts_with(CHERRY_PICKED_PREFIX)
        })
        .await
    }

    /// Selects the row whose subject contains `subject` and opens its menu
    /// from the keyboard.
    async fn open_row_menu(&self, subject: &str) -> Result<()> {
        let row = format!(
            "{}[.//Label[contains(@name, {})]]",
            HISTORY_ROWS,
            xpath_literal(subject)
        );
        select_with_pointer(&self.window(), &row).await?;
        self.session.press_chord("Shift+F10").await?;
        Ok(())
    }

    /// Selects the row, opens its menu and enters "Switch branch".
    async fn open_switch_submenu(&self, subject: &str) -> Result<()> {
        self.open_row_menu(subject).await?;
        let submenu = self.session.locate(SUBMENU_ITEM).first();
        submenu.wait_for_visible().await?;
        self.session.press_chord("Right").await?;
        self.candidates().first().wait_for_visible().await?;
        Ok(())
    }

    /// The candidates of the open submenu, without its back button.
    fn candidates(&self) -> Locator {
        self.session
            .locate(&format!("{}[not(@expandable='true')]", MENU_ITEMS))
    }

    /// Waits until the status bar reports a finished switch, and returns the
    /// branch it names.
    async fn wait_for_switch(&self, before: &str) -> Result<String> {
        let message = wait_for_status(&self.session, before, "the switch to finish", |message| {
            message.starts_with(SWITCHED_PREFIX)
        })
        .await?;
        Ok(message[SWITCHED_PREFIX.len()..].to_string())
    }

    /// Presses Fetch and waits until it finishes. Returns the status bar's
    /// message, like "Fetched origin: 3 objects (250 B)".
    pub async fn fetch(&self) -> Result<String> {
        self.press_and_wait_for_status("Fetch", "the fetch to finish", |message| {
            message.starts_with("Fetched ") || message == "No remotes to fetch"
        })
        .await
    }

    /// Presses Pull and waits until it finishes. Returns the status bar's
    /// message, like "Pulled 1 commit from origin/master into master".
    pub async fn pull(&self) -> Result<String> {
        self.press_and_wait_for_status("Pull", "the pull to finish", |message| {
            message.starts_with("Pulled ") || message.contains(" is already up to date with ")
        })
        .await
    }

    /// Presses Push and returns the push dialog it opens.
    pub async fn open_push_dialog(&self) -> Result<PushDialogDriver> {
        ensure_no_dialog(&self.session).await?;
        let before = self.status_message().await?;
        self.window().locate("//Button[@name='Push']").click().await?;
        let dialog = PushDialogDriver::new(self.session.clone(), before);
        dialog.wait_until_ready().await?;
        Ok(dialog)
    }

    async fn press_and_wait_for_status(
        &self,
        button: &str,
        what: &str,
        finished: impl Fn(&str) -> bool,
    ) -> Result<String> {
        ensure_no_dialog(&self.session).await?;
        let before = self.status_message().await?;
        let button = self
            .window()
            .locate(&format!("//Button[@name={}]", xpath_literal(button)));
        button.wait_for_enabled().await?;
        button.click().await?;
        wait_for_status(&self.session, &before, what, finished).await
    }

    /// Presses Commit and returns the commit window it opens.
    pub async fn open_commit_window(&self) -> Result<CommitWindowDriver> {
        ensure_no_dialog(&self.session).await?;
        self.window().locate(COMMIT_BUTTON).click().await?;
        let commit_window = CommitWindowDriver::new(self.session.clone());
        commit_window.wait_until_shown().await?;
        Ok(commit_window)
    }
}

/// The message of the history window's status bar.
pub(super) async fn status_message(session: &Arc<Session>) -> Result<String> {
    Ok(session
        .locate(WINDOW)
        .locate("//Status//Label")
        .first()
        .name()
        .await?
        .unwrap_or_default())
}

/// Clicks the row `xpath` matches and waits until it holds the selection
/// and the keyboard focus, itself or in a child, so that keys pressed next
/// reach it.
async fn select_with_pointer(window: &Locator, xpath: &str) -> Result<()> {
    let row = window.locate(xpath);
    row.pointer_click(PointerButton::Left).await?;
    row.wait_for_selected().await?;
    window
        .locate(&format!("{xpath}[@focused='true' or .//*[@focused='true']]"))
        .wait_for_visible()
        .await?;
    Ok(())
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
