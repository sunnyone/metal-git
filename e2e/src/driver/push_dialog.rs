use std::sync::Arc;

use waydriver::{Locator, Session};

use super::{wait_for_status, xpath_literal, DialogDriver};
use crate::error::{Dialog, Result};

const WINDOW: &str = "//Application[@name='Push']";
const PUSH_BUTTON: &str = "//Button[@name='Push' or @name='Force Push…']";
const UPSTREAM_CHECK: &str = "//Checkbox[starts-with(@name, 'Set ')]";
const FORCE_CHECK: &str = "//Checkbox[@name='Force push (with lease)']";
/// The confirmation the dialog asks before a force push
const CONFIRMATION: &str = "//Dialog[.//Button[@name='Force Push']]";

/// The push dialog: where to push, the options, and the commits it would send.
pub struct PushDialogDriver {
    session: Arc<Session>,
    /// The history window's status before the dialog opened
    status_before: String,
}

impl PushDialogDriver {
    pub(crate) fn new(session: Arc<Session>, status_before: String) -> PushDialogDriver {
        PushDialogDriver {
            session,
            status_before,
        }
    }

    fn window(&self) -> Locator {
        self.session.locate(WINDOW)
    }

    /// Waits until the dialog has looked at the remote and can push.
    pub(crate) async fn wait_until_ready(&self) -> Result<()> {
        self.window().locate(PUSH_BUTTON).wait_for_enabled().await?;
        Ok(())
    }

    /// The label of the button that pushes: "Push", or "Force Push…".
    pub async fn push_button_label(&self) -> Result<String> {
        Ok(self
            .window()
            .locate(PUSH_BUTTON)
            .name()
            .await?
            .unwrap_or_default())
    }

    /// The labels the dialog shows: the destination, the options and the
    /// commits it would send, top first.
    pub async fn labels(&self) -> Result<Vec<String>> {
        let labels = self.window().locate("//Label").inspect_all().await?;
        Ok(labels.into_iter().filter_map(|label| label.name).collect())
    }

    /// The text of the upstream check box, like "Set origin/feature as upstream".
    pub async fn upstream_label(&self) -> Result<String> {
        Ok(self
            .window()
            .locate(UPSTREAM_CHECK)
            .name()
            .await?
            .unwrap_or_default())
    }

    /// Toggles "Set … as upstream" with its mnemonic, Alt+U.
    pub async fn set_upstream(&self, upstream: bool) -> Result<()> {
        self.set_checked(UPSTREAM_CHECK, "Alt+u", upstream).await
    }

    /// Toggles "Force push (with lease)" with its mnemonic, Alt+F.
    pub async fn set_force(&self, force: bool) -> Result<()> {
        self.set_checked(FORCE_CHECK, "Alt+f", force).await
    }

    /// Toggles a check box from the keyboard. GTK 4.14's check buttons offer
    /// no AT-SPI action and cannot be focused through AT-SPI, and a pointer
    /// click misses in this second window: waydriver places the pointer as
    /// if the main window were the only one.
    async fn set_checked(&self, xpath: &str, mnemonic: &str, checked: bool) -> Result<()> {
        let check = self.window().locate(xpath);
        if check.is_checked().await? == checked {
            return Ok(());
        }
        check.wait_for_enabled().await?;
        self.session.press_chord(mnemonic).await?;
        let wanted = format!("{xpath}[@checked='true']");
        let count = if checked { 1 } else { 0 };
        self.window().locate(&wanted).wait_for_count(count).await?;
        Ok(())
    }

    /// Presses "Force Push…" and returns the confirmation it asks. Nothing
    /// is pushed until the scenario confirms it.
    pub async fn force_push(self) -> Result<ForcePushConfirmation> {
        // The button turns into "Force Push…" once the force option is on
        let button = self.window().locate("//Button[@name='Force Push…']");
        button.wait_for_enabled().await?;
        button.click().await?;
        self.session.locate(CONFIRMATION).first().wait_for_visible().await?;
        Ok(ForcePushConfirmation { push_dialog: self })
    }

    /// Presses Push and waits until the push finishes. Returns the history
    /// window's status message, like "Pushed 1 commit from master to origin/master".
    pub async fn push(self) -> Result<String> {
        self.window().locate(PUSH_BUTTON).click().await?;
        self.wait_for_push().await
    }

    async fn wait_for_push(&self) -> Result<String> {
        self.window().wait_for_count(0).await?;
        wait_for_status(&self.session, &self.status_before, "the push to finish", |message| {
            message.starts_with("Pushed ")
                || message.starts_with("Force pushed ")
                || message.ends_with(" is already up to date")
        })
        .await
    }

    /// Presses Cancel and waits until the dialog closes.
    pub async fn cancel(self) -> Result<()> {
        self.window()
            .locate(&format!("//Button[@name={}]", xpath_literal("Cancel")))
            .click()
            .await?;
        self.window().wait_for_count(0).await?;
        Ok(())
    }
}

/// The question the push dialog asks before a force push: what will be
/// overwritten, with Cancel and Force Push.
pub struct ForcePushConfirmation {
    push_dialog: PushDialogDriver,
}

impl ForcePushConfirmation {
    fn dialog(&self) -> DialogDriver {
        DialogDriver::new(self.push_dialog.session.clone())
    }

    pub async fn read(&self) -> Result<Dialog> {
        self.dialog().read().await
    }

    /// Presses Force Push and waits until the push finishes. Returns the
    /// history window's status message, like "Force pushed master to origin/master".
    pub async fn confirm(self) -> Result<String> {
        self.dialog().press("Force Push").await?;
        self.push_dialog.wait_for_push().await
    }

    /// Presses Cancel, which leaves the push dialog open.
    pub async fn cancel(self) -> Result<PushDialogDriver> {
        self.dialog().press("Cancel").await?;
        self.push_dialog.wait_until_ready().await?;
        Ok(self.push_dialog)
    }
}
