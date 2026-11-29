use git2::Oid;
use gtk::glib;
use gtk::prelude::*;
use gtk::subclass::prelude::*;
use std::rc::Rc;

use crate::diff::{DiffTarget, FileDiff};
use crate::diff_view::{self, DiffViewer};
use crate::history_state::HistoryState;
use crate::repository_manager::RepositoryManager;

mod imp {
    use super::*;
    use std::cell::{Cell, OnceCell};

    #[derive(Default)]
    pub struct CommitDiffPanel {
        pub diff_list_box: gtk::ListBox,
        pub diff_viewer: OnceCell<Rc<DiffViewer>>,
        pub history_state: OnceCell<Rc<HistoryState>>,
        /// The commit whose diff the panel shows, or tried to
        pub shown_oid: Cell<Option<Oid>>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for CommitDiffPanel {
        const NAME: &'static str = "MetalGitCommitDiffPanel";
        type Type = super::CommitDiffPanel;
        type ParentType = gtk::Box;
    }

    impl ObjectImpl for CommitDiffPanel {
        fn constructed(&self) {
            self.parent_constructed();
            self.diff_list_box
                .set_selection_mode(gtk::SelectionMode::Single);
        }
    }

    impl WidgetImpl for CommitDiffPanel {
        /// Shown, as when the "Diff" tab is chosen: the commit chosen while
        /// the panel was hidden is shown now.
        fn map(&self) {
            self.parent_map();
            self.obj().show_selected();
        }
    }
    impl BoxImpl for CommitDiffPanel {}
}

glib::wrapper! {
    /// The files and the diff of the commit chosen in the history, which it
    /// follows while it is visible. The widget tree owns it, like any widget.
    pub struct CommitDiffPanel(ObjectSubclass<imp::CommitDiffPanel>)
        @extends gtk::Box, gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget, gtk::Orientable;
}

impl CommitDiffPanel {
    pub fn new(
        repository_manager: Rc<RepositoryManager>,
        history_state: Rc<HistoryState>,
    ) -> CommitDiffPanel {
        let panel: CommitDiffPanel = glib::Object::new();
        let imp = panel.imp();

        let list_scrolled = gtk::ScrolledWindow::builder()
            .hscrollbar_policy(gtk::PolicyType::Automatic)
            .vscrollbar_policy(gtk::PolicyType::Automatic)
            .child(&imp.diff_list_box)
            .build();
        let diff_viewer = DiffViewer::new(repository_manager.differ());
        let paned = gtk::Paned::builder()
            .orientation(gtk::Orientation::Horizontal)
            .hexpand(true)
            .vexpand(true)
            .start_child(&list_scrolled)
            .end_child(&diff_viewer.widget())
            .build();
        panel.append(&paned);

        let _ = imp.diff_viewer.set(diff_viewer);
        let _ = imp.history_state.set(history_state);

        panel.setup_list_box();
        panel.follow_history();
        panel
    }

    fn diff_viewer(&self) -> &Rc<DiffViewer> {
        self.imp().diff_viewer.get().unwrap()
    }

    fn history_state(&self) -> &Rc<HistoryState> {
        self.imp().history_state.get().unwrap()
    }

    /// Shows the commit chosen in the history whenever it changes, as `map`
    /// does when the panel is shown, and lists the files of each diff shown,
    /// so that the list and the diff always match, even when the diff is
    /// taken again for other settings.
    fn follow_history(&self) {
        let weak = self.downgrade();
        self.history_state().connect_selected_commit_changed(move || {
            if let Some(panel) = weak.upgrade() {
                panel.show_selected();
            }
        });
        let weak = self.downgrade();
        self.diff_viewer().connect_shown(move |files| {
            if let Some(panel) = weak.upgrade() {
                panel.list_files(files);
            }
        });
    }

    /// Shows the diff of the chosen commit, unless it is shown or on its way
    /// already. Taking a diff is costly, so nothing is done while the panel is
    /// hidden, as when the "Commit" tab is chosen; it is done once the panel
    /// is shown.
    fn show_selected(&self) {
        let selected = self.history_state().selected_commit();
        let shown_oid = &self.imp().shown_oid;
        if !self.is_mapped() {
            // A diff on its way would be of a commit no longer chosen
            if self.diff_viewer().is_loading() && shown_oid.get() != selected {
                self.diff_viewer().cancel_loading();
                shown_oid.set(None);
            }
            return;
        }
        let Some(oid) = selected else {
            return;
        };
        if shown_oid.get() == Some(oid) {
            return;
        }
        // Set first, so that a commit whose diff cannot be taken is not tried
        // each time the panel is shown
        shown_oid.set(Some(oid));
        self.diff_viewer().show(&DiffTarget::Commit(oid));
    }

    fn list_files(&self, files: &[FileDiff]) {
        let list_box = &self.imp().diff_list_box;
        clear_list_box(list_box);
        for file in files {
            list_box.append(&file_row(file));
        }
        list_box.unselect_all();
    }

    /// Choosing a file in the list scrolls the diff to it, rather than showing
    /// only that file, so that the whole commit stays in view.
    fn setup_list_box(&self) {
        let list_box = &self.imp().diff_list_box;
        let weak = self.downgrade();
        list_box.connect_selected_rows_changed(move |list_box| {
            if let (Some(panel), Some(row)) = (weak.upgrade(), list_box.selected_row()) {
                panel.file_chosen(row.index());
            }
        });
        // Clicking the row that is selected already scrolls to it again
        let weak = self.downgrade();
        list_box.connect_row_activated(move |_, row| {
            if let Some(panel) = weak.upgrade() {
                panel.file_chosen(row.index());
            }
        });
    }

    fn file_chosen(&self, row_index: i32) {
        // The rows are made from the files shown, in their order
        if let Ok(file_index) = usize::try_from(row_index) {
            self.diff_viewer().scroll_to_file(file_index);
        }
    }

    #[cfg(test)]
    pub fn shown_oid(&self) -> Option<Oid> {
        self.imp().shown_oid.get()
    }

    #[cfg(test)]
    pub fn test_diff_viewer(&self) -> &DiffViewer {
        self.diff_viewer()
    }

    #[cfg(test)]
    pub fn listed_paths(&self) -> Vec<String> {
        let list_box = &self.imp().diff_list_box;
        let mut paths = Vec::new();
        while let Some(row) = list_box.row_at_index(paths.len() as i32) {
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
