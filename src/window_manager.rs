use std::rc::Rc;
use std::cell::RefCell;
use std::path::Path;
use gtk::prelude::*;
use crate::gtk_utils;
use crate::history_window::HistoryWindow;
use crate::commit_window::CommitWindow;
use crate::repository_manager::RepositoryManager;

pub struct WindowManager {
    app: gtk::Application,
    windows: RefCell<Option<Windows>>,
}

struct Windows {
    history_window: Rc<HistoryWindow>,
    commit_window: Rc<CommitWindow>,
}

impl WindowManager {
    pub fn new(app: &gtk::Application, repository_manager: Rc<RepositoryManager>) -> Rc<WindowManager> {
        let window_manager = Rc::new(WindowManager {
            app: app.clone(),
            windows: RefCell::new(None),
        });

        let windows = window_manager.create_windows(repository_manager);
        *window_manager.windows.borrow_mut() = Some(windows);

        window_manager
    }

    fn create_windows(self: &Rc<Self>, repository_manager: Rc<RepositoryManager>) -> Windows {
        Windows {
            history_window: HistoryWindow::new(&self.app, Rc::downgrade(self), repository_manager.clone()),
            commit_window: CommitWindow::new(&self.app, repository_manager),
        }
    }

    fn with_windows<F>(&self, func: F)
        where F: Fn(&Windows)
    {
        let windows_ref = self.windows.borrow();
        let windows = windows_ref.as_ref().unwrap();
        func(windows);
    }

    pub fn start(&self) {
        let app = self.app.clone();
        self.with_windows(|windows| {
            let app = app.clone();
            windows.history_window.connect_closed(move || {
                app.quit();
            });

            windows.history_window.show();
        });
    }

    /// Shows the repository found from `work_dir` in new windows, in place of
    /// the ones shown. The windows stay when there is no repository there.
    pub fn switch_repository(self: &Rc<Self>, work_dir: &Path) {
        let repository_manager = match RepositoryManager::open_local(&work_dir.to_string_lossy()) {
            Ok(repository_manager) => repository_manager,
            Err(err) => {
                gtk_utils::message_box_error(&format!("Cannot open {}: {}", work_dir.display(), err.message()));
                return;
            }
        };

        let windows = self.create_windows(repository_manager);
        let previous = self.windows.replace(Some(windows)).unwrap();
        self.with_windows(|windows| windows.history_window.follow(&previous.history_window));
        // Shown before the previous ones go, so that the application never has no window
        self.start();
        previous.commit_window.destroy();
        previous.history_window.destroy();
    }

    pub fn show_commit_window(&self) {
        self.with_windows(|windows| {
            // TODO: messaging should be done in another class
            let w = Rc::downgrade(&windows.history_window);
            windows.commit_window.connect_commited(move || {
                w.upgrade().unwrap().refresh();
            });

            windows.commit_window.show();
        });
    }
}
