use std::sync::Arc;

use waydriver::{Locator, Session};

use super::{wait_for_status, xpath_literal};
use crate::error::Result;

const WINDOW: &str = "//Application[@name='Push']";
const PUSH_BUTTON: &str = "//Button[@name='Push' or @name='Force Push…']";
const UPSTREAM_CHECK: &str = "//Checkbox[starts-with(@name, 'Set ')]";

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

    pub async fn set_upstream(&self, upstream: bool) -> Result<()> {
        let check = self.window().locate(UPSTREAM_CHECK);
        if check.is_checked().await? != upstream {
            check.click().await?;
            if upstream {
                check.wait_for_checked().await?;
            }
        }
        Ok(())
    }

    /// Presses Push and waits until the push finishes. Returns the history
    /// window's status message, like "Pushed 1 commit from master to origin/master".
    pub async fn push(self) -> Result<String> {
        self.window().locate(PUSH_BUTTON).click().await?;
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
