use std::sync::Arc;

use waydriver::Session;

use super::{open_dialog, xpath_literal, DIALOG};
use crate::error::{Dialog, DriverError, Result};

/// The dialog the app has open. Drivers leave a dialog they did not expect
/// open, and a scenario that expects one reads and answers it here.
pub struct DialogDriver {
    session: Arc<Session>,
}

impl DialogDriver {
    pub(crate) fn new(session: Arc<Session>) -> DialogDriver {
        DialogDriver { session }
    }

    /// Waits until a dialog is open and reads it.
    pub async fn wait_until_shown(&self) -> Result<Dialog> {
        self.session.locate(DIALOG).first().wait_for_visible().await?;
        self.read().await
    }

    /// The dialog that is open now.
    pub async fn read(&self) -> Result<Dialog> {
        open_dialog(&self.session)
            .await?
            .ok_or_else(|| DriverError::NotFound("an open dialog".to_string()))
    }

    /// Presses the button with this name and waits until its dialog closes.
    /// Another dialog may open in its place, such as an error after a
    /// confirmation: read that one next.
    pub async fn press(&self, button: &str) -> Result<()> {
        let dialog = format!("{}[.//Button[@name={}]]", DIALOG, xpath_literal(button));
        self.session
            .locate(&format!("({dialog})[1]//Button[@name={}]", xpath_literal(button)))
            .click()
            .await?;
        self.session.locate(&dialog).wait_for_count(0).await?;
        Ok(())
    }
}
