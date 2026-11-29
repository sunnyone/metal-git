//! The diff view: a summary line and a choice of layout above the files of a diff.

mod diff_text_view;
mod gutter;
mod split;
mod text;
mod unified;

use gtk::prelude::*;
use std::cell::{Cell, RefCell};
use std::rc::Rc;

use crate::app_settings::{self, DiffLayout};
use crate::diff::{self, DiffSettings, DiffTarget, Differ, FileDiff, FileStatus, LineKind, Reveal};
use split::SplitView;
use text::RevealFileGap;
use unified::UnifiedView;

const LAYOUTS: [DiffLayout; 2] = [DiffLayout::Unified, DiffLayout::Split];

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

pub struct DiffViewer {
    root: gtk::Box,
    summary: gtk::Label,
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
}

impl DiffViewer {
    pub fn new(differ: Differ) -> Rc<DiffViewer> {
        let summary = gtk::Label::builder()
            .xalign(0.0)
            .hexpand(true)
            .css_classes(["dim-label"])
            .build();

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
    pub fn show(&self, target: &DiffTarget) -> Result<(), git2::Error> {
        self.follow_saved_whitespace();
        self.target.replace(Some(target.clone()));
        self.refresh()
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
    fn refresh(&self) -> Result<(), git2::Error> {
        let Some(target) = self.target.borrow().clone() else {
            return Ok(());
        };
        self.show_files(self.differ.files(&target, self.settings())?);
        Ok(())
    }

    fn whitespace_toggled(&self) {
        if self.syncing_whitespace.get() {
            return;
        }
        let hide = self.whitespace_check.is_active();
        if let Err(err) = app_settings::save_hide_whitespace(&app_settings::whitespace_path(), hide)
        {
            eprintln!("Failed to save whether whitespace is hidden: {}", err);
        }
        dialog_when_error!("Failed to show the diff: {}", self.refresh());
    }

    /// Shows files, those of a large diff closed at first. See
    /// `diff::initially_open`.
    fn show_files(&self, files: Vec<FileDiff>) {
        self.summary.set_text(&summary_text(&files));
        let open = diff::initially_open(&files);
        self.content.replace(Content { files, open });
        self.render();
        self.tell_shown();
    }

    /// Shows no files but a message in place of the summary, such as why there
    /// is no diff to show. Nothing is taken again when the settings change.
    pub fn show_message(&self, message: &str) {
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
