//! The diff view: a summary line and a choice of layout above the files of a diff.

mod diff_text_view;
mod gutter;
mod loading;
mod split;
mod text;
mod unified;

use futures::future::{self, OptionFuture};
use gtk::glib;
use gtk::prelude::*;
use std::cell::{Cell, RefCell};
use std::future::Future;
use std::rc::Rc;

use crate::app_settings::{self, DiffLayout};
use crate::diff::{
    DiffSettings, DiffTarget, Differ, FileDiff, FileStatus, FileTokens, LineKind, PreparedDiff,
    Reveal,
};
use loading::{wait_up_to, Ensure, PendingDiff, Waited, SLOW_DELAY};
use split::SplitView;
use text::RevealFileGap;
pub use text::{add_token_tags, token_tag_name};
use unified::UnifiedView;

const LAYOUTS: [DiffLayout; 2] = [DiffLayout::Unified, DiffLayout::Split];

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
    /// Whether the tokens of a file are still being found on another thread.
    /// Such a file is drawn plain, and colored when they come.
    awaiting_tokens: Vec<bool>,
}

impl Content {
    fn awaits_tokens(&self, file_index: usize) -> bool {
        self.awaiting_tokens.get(file_index).copied().unwrap_or(false)
    }
}

type SharedContent = Rc<RefCell<Content>>;

/// What looks different while a diff is loading.
struct LoadingLook {
    spinner: gtk::Spinner,
    stack: gtk::Stack,
}

impl LoadingLook {
    /// Spins the spinner and dims the diff shown during `body`.
    async fn with_loading<T>(&self, body: impl Future<Output = T>) -> T {
        self.set(true);
        let _ensure = Ensure(|| self.set(false));
        body.await
    }

    fn set(&self, loading: bool) {
        self.spinner.set_visible(loading);
        self.spinner.set_spinning(loading);
        self.stack
            .set_opacity(if loading { LOADING_OPACITY } else { 1.0 });
    }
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
    /// What the files shown are of, or the target whose diff could not be
    /// taken; taken again when the settings change
    shown: RefCell<Option<DiffTarget>>,
    /// The diff on its way, if any. Replacing it stops it.
    pending: RefCell<Option<PendingDiff>>,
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
            shown: RefCell::new(None),
            pending: RefCell::new(None),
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

    /// The text of the buffers of the layout shown, with the names of the tags
    /// of each character, a line per run of characters with the same tags.
    #[cfg(test)]
    pub fn tagged_text(&self) -> String {
        let buffers = match self.layout() {
            DiffLayout::Unified => self.unified.buffers(),
            DiffLayout::Split => self.split.buffers(),
        };
        let mut out = String::new();
        for buffer in buffers {
            let mut iter = buffer.start_iter();
            let mut last: Option<Vec<String>> = None;
            while !iter.is_end() {
                let mut tags: Vec<String> = iter
                    .tags()
                    .iter()
                    .filter_map(|tag| tag.name().map(|n| n.to_string()))
                    .collect();
                tags.sort();
                if last.as_ref() != Some(&tags) {
                    out.push_str(&format!("\n{:?}: ", tags));
                    last = Some(tags);
                }
                out.push(iter.char());
                iter.forward_char();
            }
            out.push_str("\n---\n");
        }
        out
    }

    /// Draws the files again, with the tokens found by now.
    #[cfg(test)]
    pub fn redraw(&self) {
        self.render();
    }

    #[cfg(test)]
    pub fn set_layout(&self, layout: DiffLayout) {
        self.layout_dropdown
            .set_selected(LAYOUTS.iter().position(|l| *l == layout).unwrap() as u32);
    }

    #[cfg(test)]
    pub fn set_hide_whitespace(&self, hide: bool) {
        self.whitespace_check.set_active(hide);
    }

    /// Shows the diff of a target, and takes it again when the settings change.
    /// The diff is taken off the main thread, and the one shown stays until its
    /// files come, when the callbacks of `connect_shown` are told. A diff asked
    /// for later replaces it, and then it never comes. A diff that cannot be
    /// taken shows why in place of the files.
    pub fn show(self: &Rc<Self>, target: &DiffTarget) {
        self.follow_saved_whitespace();
        self.load(target.clone());
    }

    /// The target the viewer is taking the diff of, or else the one it shows:
    /// what to compare a wanted target with.
    pub fn requested(&self) -> Option<DiffTarget> {
        match self.pending.borrow().as_ref() {
            Some(pending) => Some(pending.target.clone()),
            None => self.shown.borrow().clone(),
        }
    }

    #[cfg(test)]
    pub async fn test_with_loading<T>(&self, body: impl Future<Output = T>) -> T {
        self.loading_look().with_loading(body).await
    }

    #[cfg(test)]
    pub fn hides_whitespace(&self) -> bool {
        self.whitespace_check.is_active()
    }

    #[cfg(test)]
    pub fn is_dimmed(&self) -> bool {
        self.stack.opacity() < 1.0
    }

    /// Whether a diff is on its way.
    #[cfg(test)]
    pub fn is_loading(&self) -> bool {
        self.pending.borrow().is_some()
    }

    /// Checks "Hide whitespace" as saved, which another window may have
    /// changed since this one was made. Gives whether it changed.
    fn follow_saved_whitespace(&self) -> bool {
        let hide = app_settings::load_hide_whitespace(&app_settings::whitespace_path());
        if self.whitespace_check.is_active() == hide {
            return false;
        }
        self.syncing_whitespace.set(true);
        self.whitespace_check.set_active(hide);
        self.syncing_whitespace.set(false);
        true
    }

    /// Follows the settings saved by another window, taking the diff asked
    /// for again if they changed, as when a viewer is shown again.
    pub fn follow_saved_settings(self: &Rc<Self>) {
        if self.follow_saved_whitespace() {
            self.refresh();
        }
    }

    fn settings(&self) -> DiffSettings {
        DiffSettings {
            ignore_whitespace: self.whitespace_check.is_active(),
        }
    }

    /// Takes the diff asked for again, as for other settings.
    fn refresh(self: &Rc<Self>) {
        if let Some(target) = self.requested() {
            self.load(target);
        }
    }

    /// Takes the diff of a target and shows it: its files, drawn plain, then
    /// their tokens, which color them. The diff asked for before, if still on
    /// its way, stops, its tokens too: its `PendingDiff` is dropped when this
    /// one replaces it.
    fn load(self: &Rc<Self>, target: DiffTarget) {
        let diff = loading::take_diff(self.differ.job(&target, self.settings()));
        let look = self.loading_look();
        // The task keeps the viewer only weakly while it waits, so that
        // dropping the viewer drops its `PendingDiff`, which ends the task
        let viewer = Rc::downgrade(self);

        let (task, abort) = future::abortable(async move {
            let diff = std::pin::pin!(diff);
            let result = match wait_up_to(diff, SLOW_DELAY).await {
                Waited::Ready(result) => result,
                Waited::Pending(rest) => look.with_loading(rest).await,
            };
            // Found on another thread while the files are drawn plain
            let tokens = result.as_ref().ok().map(loading::find_tokens);
            if let Some(viewer) = viewer.upgrade() {
                viewer.show_result(result);
            }
            let tokens = OptionFuture::from(tokens).await.flatten();
            if let Some(viewer) = viewer.upgrade() {
                viewer.finish_loading(tokens);
            }
        });
        glib::spawn_future_local(task);
        self.pending.replace(Some(PendingDiff::new(target, abort)));
    }

    fn loading_look(&self) -> LoadingLook {
        LoadingLook {
            spinner: self.spinner.clone(),
            stack: self.stack.clone(),
        }
    }

    /// Shows the files of the diff on its way, drawn plain, or why there are
    /// none. It stays on its way until the tokens of its files come.
    fn show_result(&self, result: Result<PreparedDiff, String>) {
        if let Some(pending) = self.pending.borrow().as_ref() {
            self.shown.replace(Some(pending.target.clone()));
        }
        match result {
            Ok(prepared) => self.show_prepared(prepared),
            Err(message) => self.show_note(&message),
        }
    }

    /// Ends the diff on its way, coloring its files if their tokens came.
    fn finish_loading(&self, tokens: Option<Vec<(usize, FileTokens)>>) {
        drop(self.pending.take());
        if let Some(tokens) = tokens {
            self.color(tokens);
        }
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
        // The tokens of the files that start open come later
        let awaiting_tokens = open.clone();
        self.content.replace(Content {
            files,
            open,
            awaiting_tokens,
        });
        self.render();
        self.tell_shown();
    }

    /// Colors the files drawn plain with the tokens found for them. A file
    /// whose lines changed in the meantime, by revealing unchanged lines, was
    /// highlighted when it was drawn again, so it keeps those tokens.
    fn color(&self, tokens: Vec<(usize, FileTokens)>) {
        let layout = self.layout();
        for (file_index, file_tokens) in tokens {
            let colored = {
                let mut content = self.content.borrow_mut();
                if !content.awaits_tokens(file_index) {
                    continue;
                }
                content.awaiting_tokens[file_index] = false;
                content.files[file_index].set_tokens(file_tokens)
            };
            if colored {
                match layout {
                    DiffLayout::Unified => self.unified.color_file(file_index),
                    DiffLayout::Split => self.split.color_file(file_index),
                }
            }
        }
    }

    /// Shows a message in place of the summary and no files.
    fn show_note(&self, message: &str) {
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
            // Its lines changed, so it is highlighted again when it is drawn,
            // and the tokens on their way no longer fit
            if let Some(awaits) = content.awaiting_tokens.get_mut(file_index) {
                *awaits = false;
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
