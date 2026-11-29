//! The diff view: a summary line and a choice of layout above the files of a diff.

mod diff_text_view;
mod gutter;
mod split;
mod text;
mod unified;

use gtk::prelude::*;
use gtk::{gio, glib};
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::Duration;

use crate::app_settings::{self, DiffLayout};
use crate::background_task::CancelToken;
use crate::diff::{
    DiffSettings, DiffTarget, Differ, FileDiff, FileStatus, LineKind, PreparedDiff, Reveal,
};
use split::SplitView;
use text::RevealFileGap;
use unified::UnifiedView;

const LAYOUTS: [DiffLayout; 2] = [DiffLayout::Unified, DiffLayout::Split];

/// How long a diff may take before the view shows that it is loading. A diff
/// that comes sooner replaces the one shown with no sign in between, so that
/// the view does not flicker.
const LOADING_DELAY: Duration = Duration::from_millis(150);

/// Opacity of the diff shown while the next one is loading
const LOADING_OPACITY: f64 = 0.6;

fn layout_label(layout: DiffLayout) -> &'static str {
    match layout {
        DiffLayout::Unified => "Unified",
        DiffLayout::Split => "Split",
    }
}

/// The color of the badge of a status, in the colors many Git clients use:
/// green for added, red for deleted, amber for modified, and blue for renamed
/// or copied. The letter on it is white.
pub fn status_color(status: FileStatus) -> &'static str {
    match status {
        FileStatus::Added => "#2ea043",
        FileStatus::Deleted => "#da3633",
        FileStatus::Modified => "#bf8700",
        FileStatus::Renamed | FileStatus::Copied => "#3878e6",
        FileStatus::Other => "#7f7f7f",
    }
}

/// Pango markup of the badge of a status: its letter, white and bold on its
/// color, one monospace letter wide so that what follows lines up.
pub fn status_badge_markup(status: FileStatus) -> String {
    format!(
        "<span font_family=\"monospace\" weight=\"bold\" foreground=\"white\" background=\"{}\"> {} </span>",
        status_color(status),
        status.letter()
    )
}

/// The files a viewer shows and which of them are open, shared by its layouts
/// so that a file opened in one stays open in the other.
#[derive(Default)]
struct Content {
    files: Vec<FileDiff>,
    open: Vec<bool>,
}

type SharedContent = Rc<RefCell<Content>>;

/// A diff being taken off the main thread
struct Loading {
    cancel: CancelToken,
    /// Shows that the diff is loading, until it fires
    timer: Option<glib::SourceId>,
}

pub struct DiffViewer {
    root: gtk::Box,
    summary: gtk::Label,
    spinner: gtk::Spinner,
    whitespace_check: gtk::CheckButton,
    layout_dropdown: gtk::DropDown,
    stack: gtk::Stack,
    unified: Rc<UnifiedView>,
    split: Rc<SplitView>,
    /// Kept to show again in the other layout
    content: SharedContent,
    /// Takes the diffs, and reads the old versions of files, which hold the
    /// unchanged lines that the diff leaves out
    differ: Differ,
    /// What is shown, taken again when the settings change
    target: RefCell<Option<DiffTarget>>,
    /// Set while the check follows the saved setting, so that it does not
    /// take the diff again
    syncing_whitespace: Cell<bool>,
    /// Told the files each time files are shown
    shown_callbacks: RefCell<Vec<Box<dyn Fn(&[FileDiff])>>>,
    /// Counts the diffs asked for, so that one that comes after another was
    /// asked for is dropped
    generation: Cell<u64>,
    loading: RefCell<Option<Loading>>,
}

impl DiffViewer {
    pub fn new(differ: Differ) -> Rc<DiffViewer> {
        let summary = gtk::Label::builder()
            .xalign(0.0)
            .hexpand(true)
            .css_classes(["dim-label"])
            .build();

        let spinner = gtk::Spinner::builder().visible(false).build();

        let whitespace_check = gtk::CheckButton::builder()
            .label("Hide whitespace")
            .tooltip_text("Leave out changes of whitespace")
            .active(app_settings::load_hide_whitespace(
                &app_settings::whitespace_path(),
            ))
            .build();

        let labels: Vec<&str> = LAYOUTS.iter().map(|l| layout_label(*l)).collect();
        let layout_dropdown = gtk::DropDown::from_strings(&labels);
        layout_dropdown.set_tooltip_text(Some("Diff layout"));

        let toolbar = gtk::Box::builder()
            .orientation(gtk::Orientation::Horizontal)
            .spacing(8)
            .margin_start(6)
            .margin_end(6)
            .margin_top(4)
            .margin_bottom(4)
            .build();
        toolbar.append(&summary);
        toolbar.append(&spinner);
        toolbar.append(&whitespace_check);
        toolbar.append(&layout_dropdown);

        let content = SharedContent::default();
        let unified = UnifiedView::new(content.clone());
        let split = SplitView::new(content.clone());
        let stack = gtk::Stack::builder().hexpand(true).vexpand(true).build();
        stack.add_named(&unified.widget(), Some(layout_label(DiffLayout::Unified)));
        stack.add_named(&split.widget(), Some(layout_label(DiffLayout::Split)));

        let root = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .hexpand(true)
            .vexpand(true)
            .build();
        root.append(&toolbar);
        root.append(&gtk::Separator::new(gtk::Orientation::Horizontal));
        root.append(&stack);

        let layout = app_settings::load_diff_layout(&app_settings::diff_layout_path());
        layout_dropdown.set_selected(LAYOUTS.iter().position(|l| *l == layout).unwrap() as u32);
        stack.set_visible_child_name(layout_label(layout));

        let viewer = Rc::new(DiffViewer {
            root,
            summary,
            spinner,
            whitespace_check,
            layout_dropdown,
            stack,
            unified,
            split,
            content,
            differ,
            target: RefCell::new(None),
            syncing_whitespace: Cell::new(false),
            shown_callbacks: RefCell::new(Vec::new()),
            generation: Cell::new(0),
            loading: RefCell::new(None),
        });

        let w = Rc::downgrade(&viewer);
        viewer.whitespace_check.connect_toggled(move |_| {
            if let Some(viewer) = w.upgrade() {
                viewer.whitespace_toggled();
            }
        });

        let w = Rc::downgrade(&viewer);
        let reveal: RevealFileGap = Rc::new(move |file_index, before_hunk, how| {
            if let Some(viewer) = w.upgrade() {
                dialog_when_error!(
                    "Failed to show the unchanged lines: {}",
                    viewer.reveal(file_index, before_hunk, how)
                );
            }
        });
        viewer.unified.connect_reveal(reveal.clone());
        viewer.split.connect_reveal(reveal);

        let w = Rc::downgrade(&viewer);
        viewer.layout_dropdown.connect_selected_notify(move |_| {
            if let Some(viewer) = w.upgrade() {
                viewer.layout_changed();
            }
        });

        viewer
    }

    pub fn widget(&self) -> gtk::Widget {
        self.root.clone().upcast()
    }

    /// Calls `callback` with the files each time files are shown: those of a
    /// target, and those taken again when the settings change. The files are
    /// borrowed meanwhile, so `callback` must not change what the viewer shows.
    pub fn connect_shown(&self, callback: impl Fn(&[FileDiff]) + 'static) {
        self.shown_callbacks.borrow_mut().push(Box::new(callback));
    }

    #[cfg(test)]
    pub fn summary(&self) -> String {
        self.summary.text().to_string()
    }

    #[cfg(test)]
    pub fn set_hide_whitespace(&self, hide: bool) {
        self.whitespace_check.set_active(hide);
    }

    /// Shows the diff of a target, and takes it again when the settings change.
    /// The diff is taken off the main thread, and the one shown stays until it
    /// comes, when the callbacks of `connect_shown` are told. A diff asked for
    /// later replaces it, and then it never comes. A diff that cannot be taken
    /// shows why, as `show_message` does.
    pub fn show(self: &Rc<Self>, target: &DiffTarget) {
        self.follow_saved_whitespace();
        self.target.replace(Some(target.clone()));
        self.load();
    }

    /// Stops taking the diff asked for last, if it has not come yet. The diff
    /// shown stays.
    pub fn cancel_loading(&self) {
        self.generation.set(self.generation.get() + 1);
        self.stop_loading();
    }

    /// Whether the diff asked for last has not come yet.
    pub fn is_loading(&self) -> bool {
        self.loading.borrow().is_some()
    }

    /// Checks "Hide whitespace" as saved, which another window may have
    /// changed since this one was made.
    fn follow_saved_whitespace(&self) {
        let hide = app_settings::load_hide_whitespace(&app_settings::whitespace_path());
        if self.whitespace_check.is_active() != hide {
            self.syncing_whitespace.set(true);
            self.whitespace_check.set_active(hide);
            self.syncing_whitespace.set(false);
        }
    }

    fn settings(&self) -> DiffSettings {
        DiffSettings {
            ignore_whitespace: self.whitespace_check.is_active(),
        }
    }

    /// Takes the diff of the target shown again.
    fn refresh(self: &Rc<Self>) {
        self.load();
    }

    /// Takes the diff of the target on another thread, and shows it when it
    /// comes, unless another was asked for in the meantime.
    fn load(self: &Rc<Self>) {
        let Some(target) = self.target.borrow().clone() else {
            return;
        };
        self.cancel_loading();
        let generation = self.generation.get();

        let cancel = CancelToken::default();
        let job = self.differ.job(&target, self.settings());
        let worker_cancel = cancel.clone();
        let handle = gio::spawn_blocking(move || job.run(&worker_cancel));

        let w = Rc::downgrade(self);
        let timer = glib::timeout_add_local_once(LOADING_DELAY, move || {
            if let Some(viewer) = w.upgrade() {
                // The source is gone once it fires, so it must not be removed
                if let Some(loading) = viewer.loading.borrow_mut().as_mut() {
                    loading.timer = None;
                }
                viewer.set_loading_look(true);
            }
        });
        self.loading.replace(Some(Loading {
            cancel,
            timer: Some(timer),
        }));

        let w = Rc::downgrade(self);
        glib::spawn_future_local(async move {
            let result = handle.await;
            let Some(viewer) = w.upgrade() else {
                return;
            };
            if viewer.generation.get() != generation {
                return;
            }
            viewer.stop_loading();
            match result {
                Ok(Ok(Some(prepared))) => viewer.show_prepared(prepared),
                Ok(Ok(None)) => {}
                // Such as for a commit with no parent
                Ok(Err(err)) => {
                    viewer.show_message(&format!("No diff to show: {}", err.message()))
                }
                Err(_) => viewer.show_message("No diff to show: taking it failed"),
            }
        });
    }

    /// Forgets the diff being taken, telling its thread to stop.
    fn stop_loading(&self) {
        if let Some(loading) = self.loading.take() {
            loading.cancel.cancel();
            if let Some(timer) = loading.timer {
                timer.remove();
            }
        }
        self.set_loading_look(false);
    }

    /// Dims the diff shown and spins the spinner while the next one loads.
    fn set_loading_look(&self, loading: bool) {
        self.stack
            .set_opacity(if loading { LOADING_OPACITY } else { 1.0 });
        self.spinner.set_visible(loading);
        self.spinner.set_spinning(loading);
    }

    fn whitespace_toggled(self: &Rc<Self>) {
        if self.syncing_whitespace.get() {
            return;
        }
        let hide = self.whitespace_check.is_active();
        if let Err(err) = app_settings::save_hide_whitespace(&app_settings::whitespace_path(), hide)
        {
            eprintln!("Failed to save whether whitespace is hidden: {}", err);
        }
        self.refresh();
    }

    /// Shows the files of a diff, those of a large diff closed at first. See
    /// `diff::initially_open`.
    fn show_prepared(&self, prepared: PreparedDiff) {
        let PreparedDiff { files, open } = prepared;
        self.summary.set_text(&summary_text(&files));
        self.content.replace(Content { files, open });
        self.render();
        self.tell_shown();
    }

    /// Shows no files but a message in place of the summary, such as why there
    /// is no diff to show. Nothing is taken again when the settings change.
    pub fn show_message(&self, message: &str) {
        self.cancel_loading();
        self.target.replace(None);
        self.summary.set_text(message);
        self.content.replace(Content::default());
        self.render();
        self.tell_shown();
    }

    fn tell_shown(&self) {
        let content = self.content.borrow();
        for callback in self.shown_callbacks.borrow().iter() {
            callback(&content.files);
        }
    }

    /// Opens the file at an index of the files shown, and scrolls to it.
    pub fn scroll_to_file(&self, file_index: usize) {
        match self.layout() {
            DiffLayout::Unified => self.unified.scroll_to_file(file_index),
            DiffLayout::Split => self.split.scroll_to_file(file_index),
        }
    }

    /// Reveals unchanged lines of a gap of a file, reading its old version
    /// the first time, and draws the file again. The other layout draws the
    /// revealed lines when it is shown.
    fn reveal(
        &self,
        file_index: usize,
        before_hunk: usize,
        how: Reveal,
    ) -> Result<(), git2::Error> {
        {
            let mut content = self.content.borrow_mut();
            let Some(file) = content.files.get_mut(file_index) else {
                return Ok(());
            };
            if file.old_content.is_none() {
                file.old_content = Some(self.differ.old_content(file)?);
            }
            if !file.reveal(before_hunk, how) {
                return Ok(());
            }
        }
        match self.layout() {
            DiffLayout::Unified => self.unified.reload_file(file_index),
            DiffLayout::Split => self.split.reload_file(file_index),
        }
        Ok(())
    }

    fn layout(&self) -> DiffLayout {
        LAYOUTS[self.layout_dropdown.selected() as usize]
    }

    fn layout_changed(&self) {
        if let Err(err) =
            app_settings::save_diff_layout(&app_settings::diff_layout_path(), self.layout())
        {
            eprintln!("Failed to save the diff layout: {}", err);
        }
        self.render();
    }

    fn render(&self) {
        let layout = self.layout();
        match layout {
            DiffLayout::Unified => self.unified.show(),
            DiffLayout::Split => self.split.show(),
        }
        self.stack.set_visible_child_name(layout_label(layout));
    }
}

fn summary_text(files: &[FileDiff]) -> String {
    let added: usize = files.iter().map(|f| f.count_lines(LineKind::Added)).sum();
    let removed: usize = files.iter().map(|f| f.count_lines(LineKind::Removed)).sum();
    let noun = if files.len() == 1 { "file" } else { "files" };
    format!("{} {}  +{} −{}", files.len(), noun, added, removed)
}
