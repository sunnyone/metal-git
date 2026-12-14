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

    /// Presses the button with this name and waits until the dialog closes.
    pub async fn press(&self, button: &str) -> Result<()> {
        let first = format!("({})[1]", DIALOG);
        self.session
            .locate(&format!("{first}//Button[@name={}]", xpath_literal(button)))
            .click()
            .await?;
        self.session.locate(DIALOG).wait_for_count(0).await?;
        Ok(())
    }
}
