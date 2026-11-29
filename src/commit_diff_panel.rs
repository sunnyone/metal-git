use gtk::prelude::*;
use std::rc::Rc;

use crate::diff::{DiffTarget, FileDiff};
use crate::diff_view::{self, DiffViewer};
use crate::history_state::HistoryState;
use crate::repository_manager::RepositoryManager;

/// The files and the diff of the commit chosen in the history, which it follows.
pub struct CommitDiffPanel {
    paned: gtk::Paned,
    diff_list_box: gtk::ListBox,
    diff_viewer: Rc<DiffViewer>,
    history_state: Rc<HistoryState>,
}

impl CommitDiffPanel {
    pub fn new(
        repository_manager: Rc<RepositoryManager>,
        history_state: Rc<HistoryState>,
    ) -> Rc<CommitDiffPanel> {
        let paned = gtk::Paned::builder()
            .orientation(gtk::Orientation::Horizontal)
            .build();

        let diff_list_box = gtk::ListBox::new();
        diff_list_box.set_selection_mode(gtk::SelectionMode::Single);

        let list_scrolled = gtk::ScrolledWindow::builder()
            .hscrollbar_policy(gtk::PolicyType::Automatic)
            .vscrollbar_policy(gtk::PolicyType::Automatic)
            .child(&diff_list_box)
            .build();
        paned.set_start_child(Some(&list_scrolled));

        let diff_viewer = DiffViewer::new(repository_manager.differ());
        paned.set_end_child(Some(&diff_viewer.widget()));

        let commit_diff_panel = Rc::new(CommitDiffPanel {
            paned,
            diff_list_box,
            diff_viewer,
            history_state,
        });

        commit_diff_panel.setup_list_box();
        commit_diff_panel.follow_history();
        commit_diff_panel
    }

    pub fn widget(&self) -> gtk::Widget {
        self.paned.clone().upcast::<gtk::Widget>()
    }

    /// Shows the commit chosen in the history whenever it changes, and lists
    /// the files of each diff shown, so that the list and the diff always
    /// match, even when the diff is taken again for other settings.
    fn follow_history(self: &Rc<Self>) {
        let w = Rc::downgrade(self);
        self.history_state.connect_selected_commit_changed(move || {
            if let Some(panel) = w.upgrade() {
                panel.show_selected();
            }
        });
        let w = Rc::downgrade(self);
        self.diff_viewer.connect_shown(move |files| {
            if let Some(panel) = w.upgrade() {
                panel.list_files(files);
            }
        });
    }

    /// Shows the diff of the chosen commit. A commit whose diff cannot be
    /// taken, such as one with no parent, leaves the diff shown as it is.
    fn show_selected(&self) {
        let Some(oid) = self.history_state.selected_commit() else {
            return;
        };
        let _ = self.diff_viewer.show(&DiffTarget::Commit(oid));
    }

    fn list_files(&self, files: &[FileDiff]) {
        clear_list_box(&self.diff_list_box);
        for file in files {
            self.diff_list_box.append(&file_row(file));
        }
        self.diff_list_box.unselect_all();
    }

    /// Choosing a file in the list scrolls the diff to it, rather than showing
    /// only that file, so that the whole commit stays in view.
    fn setup_list_box(self: &Rc<Self>) {
        let w = Rc::downgrade(self);
        self.diff_list_box.connect_selected_rows_changed(move |list_box| {
            if let (Some(panel), Some(row)) = (w.upgrade(), list_box.selected_row()) {
                panel.file_chosen(row.index());
            }
        });
        // Clicking the row that is selected already scrolls to it again
        let w = Rc::downgrade(self);
        self.diff_list_box.connect_row_activated(move |_, row| {
            if let Some(panel) = w.upgrade() {
                panel.file_chosen(row.index());
            }
        });
    }

    fn file_chosen(&self, row_index: i32) {
        // The rows are made from the files shown, in their order
        if let Ok(file_index) = usize::try_from(row_index) {
            self.diff_viewer.scroll_to_file(file_index);
        }
    }

    #[cfg(test)]
    pub fn diff_viewer(&self) -> &DiffViewer {
        &self.diff_viewer
    }

    #[cfg(test)]
    pub fn listed_paths(&self) -> Vec<String> {
        let mut paths = Vec::new();
        while let Some(row) = self.diff_list_box.row_at_index(paths.len() as i32) {
            let label = row
                .child()
                .and_then(|row_box| row_box.last_child())
                .and_downcast::<gtk::Label>()
                .unwrap();
            paths.push(label.text().to_string());
        }
        paths
    }
}

/// A row of the list: the badge of the status of a file, as on its head line
/// in the diff, then its path, as on its head line too.
fn file_row(file: &FileDiff) -> gtk::Box {
    let badge = gtk::Label::builder()
        .use_markup(true)
        .label(diff_view::status_badge_markup(file.status))
        .build();
    let path = gtk::Label::builder()
        .label(file.display_path())
        .xalign(0.0)
        .build();
    let row = gtk::Box::builder()
        .orientation(gtk::Orientation::Horizontal)
        .spacing(6)
        .build();
    row.append(&badge);
    row.append(&path);
    row
}

fn clear_list_box(list_box: &gtk::ListBox) {
    while let Some(row) = list_box.row_at_index(0) {
        list_box.remove(&row);
    }
}
