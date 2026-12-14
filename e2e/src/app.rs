use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::Arc;
use std::time::Duration;

use waydriver::{CompositorRuntime, GSettingEntry, GSettingsConfig, Session, SessionConfig};
use waydriver_capture_mutter::MutterCapture;
use waydriver_compositor_mutter::MutterCompositor;
use waydriver_input_mutter::MutterInput;

use crate::driver::{DialogDriver, HistoryWindowDriver};
use crate::error::{DriverError, Result};
use crate::fixture::Fixture;

const DEFAULT_TIMEOUT_SECS: u64 = 10;

/// metal-git running as its own process in a headless Mutter session.
pub struct MetalGitApp {
    session: Arc<Session>,
    report_dir: PathBuf,
}

impl MetalGitApp {
    /// Starts metal-git in the fixture's repository and waits for the history window.
    ///
    /// `name` names the directory the report of a failure is written to.
    pub async fn launch(fixture: &Fixture, name: &str) -> Result<MetalGitApp> {
        let bin = metal_git_bin();
        if !bin.exists() {
            return Err(DriverError::Setup(format!(
                "{} does not exist. Build it with `cargo build`, or set METAL_GIT_BIN",
                bin.display()
            )));
        }

        // waydriver finds the app on the shared AT-SPI bus by its name, which GTK
        // takes from the program name. Launching through a link with a name of
        // its own keeps tests that run at the same time from finding each
        // other's app. The name must not contain another one, since waydriver
        // matches names by substring.
        let app_name = unique_app_name();
        let link = fixture.root().join(&app_name);
        std::os::unix::fs::symlink(&bin, &link).map_err(|error| {
            DriverError::Setup(format!("failed to link {}: {}", link.display(), error))
        })?;

        // waydriver turns AT-SPI's window-relative positions into screen
        // positions by assuming the window is centered on the screen, so let
        // mutter center every window it places
        let mut compositor = MutterCompositor::new().with_gsettings(GSettingsConfig {
            isolated: true,
            initial: vec![GSettingEntry {
                schema: "org.gnome.mutter".to_string(),
                key: "center-new-windows".to_string(),
                value: "true".to_string(),
            }],
        });
        compositor.start(None, None).await?;
        let state = compositor
            .state()
            .ok_or_else(|| DriverError::Setup("mutter started without a state".to_string()))?;
        let input = MutterInput::new(state.clone());
        let capture = MutterCapture::new(state);

        let config = SessionConfig {
            command: link.to_string_lossy().into_owned(),
            args: vec![],
            // metal-git opens the repository of its working directory
            cwd: Some(fixture.work().to_string_lossy().into_owned()),
            app_name,
            video_output: None,
            video_bitrate: None,
            video_fps: None,
            prewarm_visual: false,
            visual_region_tuning: Default::default(),
            visual_text_tuning: Default::default(),
            visual_click_tuning: Default::default(),
            gsettings_isolated: true,
            // Also gives the app its own XDG directories, so app_settings stays per test
            xdg_isolated: true,
            extra_env: vec![
                ("HOME".to_string(), path_string(fixture.home())),
                ("XDG_CONFIG_HOME".to_string(), path_string(&fixture.home().join(".config"))),
                ("GIT_CONFIG_NOSYSTEM".to_string(), "1".to_string()),
            ],
            capture_external_effects: false,
        };

        let session = Session::start(
            Box::new(compositor),
            Box::new(input),
            Box::new(capture),
            config,
        )
        .await?;
        session.set_default_timeout(timeout());

        let app = MetalGitApp {
            session: Arc::new(session),
            report_dir: report_root().join(name),
        };
        if let Err(error) = app.history_window().wait_until_shown().await {
            return Err(app.finish::<()>(Err(error)).await.unwrap_err());
        }
        Ok(app)
    }

    pub fn history_window(&self) -> HistoryWindowDriver {
        HistoryWindowDriver::new(self.session.clone())
    }

    /// The dialog the app has open, such as an error a driver left open.
    pub fn dialog(&self) -> DialogDriver {
        DialogDriver::new(self.session.clone())
    }

    /// The waydriver session, for what the window drivers do not cover yet.
    pub fn session(&self) -> &Arc<Session> {
        &self.session
    }

    /// Stops the app and its session. When `result` is an error, first writes
    /// the AT-SPI tree, a screenshot and the app's output to the report directory.
    pub async fn finish<T>(self, result: Result<T>) -> Result<T> {
        if result.is_err() {
            self.write_report().await;
        }
        let session = self.session;
        match Arc::try_unwrap(session) {
            Ok(session) => {
                if let Err(error) = session.kill().await {
                    eprintln!("failed to stop the session: {}", error);
                }
            }
            Err(_) => eprintln!("a driver still holds the session, so it was not stopped"),
        }
        result
    }

    async fn write_report(&self) {
        if let Err(error) = std::fs::create_dir_all(&self.report_dir) {
            eprintln!("failed to create {}: {}", self.report_dir.display(), error);
            return;
        }
        if let Ok(tree) = self.session.dump_tree().await {
            std::fs::write(self.report_dir.join("tree.xml"), tree).ok();
        }
        if let Ok(png) = self.session.take_screenshot().await {
            std::fs::write(self.report_dir.join("screenshot.png"), png).ok();
        }
        std::fs::write(
            self.report_dir.join("stdout.txt"),
            self.session.stdout_lines().join("\n"),
        )
        .ok();
        eprintln!("report written to {}", self.report_dir.display());
    }
}

/// "mge2e<pid>x<n>": the same length within a run, so no name contains another.
fn unique_app_name() -> String {
    static NEXT: AtomicU32 = AtomicU32::new(0);
    let n = NEXT.fetch_add(1, Ordering::SeqCst);
    format!("mge2e{}x{:04}", std::process::id(), n)
}

fn metal_git_bin() -> PathBuf {
    match std::env::var_os("METAL_GIT_BIN") {
        Some(path) => PathBuf::from(path),
        None => Path::new(env!("CARGO_MANIFEST_DIR")).join("../target/debug/metal-git"),
    }
}

fn report_root() -> PathBuf {
    match std::env::var_os("METAL_GIT_E2E_REPORT_DIR") {
        Some(path) => PathBuf::from(path),
        None => Path::new(env!("CARGO_MANIFEST_DIR")).join("../target/e2e-report"),
    }
}

fn timeout() -> Duration {
    let secs = std::env::var("METAL_GIT_E2E_TIMEOUT")
        .ok()
        .and_then(|value| value.parse().ok())
        .unwrap_or(DEFAULT_TIMEOUT_SECS);
    Duration::from_secs(secs)
}

fn path_string(path: &Path) -> String {
    path.to_string_lossy().into_owned()
}
