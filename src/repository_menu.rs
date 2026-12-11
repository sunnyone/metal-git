use crate::app_settings;
use gtk::prelude::*;
use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::rc::Rc;

// Keeps a long directory name from widening the toolbar
const LABEL_MAX_WIDTH_CHARS: i32 = 24;

/// The button beside the branch button that names the repository. Its menu
/// switches to one of the repositories opened recently, or to one in a
/// folder chosen.
pub struct RepositoryMenu {
    button: gtk::Button,
    label: gtk::Label,
    popover: gtk::Popover,
    content: gtk::Box,
    work_dir: RefCell<Option<PathBuf>>,
    is_busy: Box<dyn Fn() -> bool>,
    on_switch: Rc<dyn Fn(PathBuf)>,
}

impl RepositoryMenu {
    pub fn new(
        is_busy: impl Fn() -> bool + 'static,
        on_switch: impl Fn(PathBuf) + 'static,
    ) -> Rc<RepositoryMenu> {
        let label = gtk::Label::builder()
            .ellipsize(gtk::pango::EllipsizeMode::Middle)
            .max_width_chars(LABEL_MAX_WIDTH_CHARS)
            .build();
        let button_content = gtk::Box::builder()
            .orientation(gtk::Orientation::Horizontal)
            .spacing(6)
            .build();
        button_content.append(&label);
        button_content.append(&gtk::Image::from_icon_name("pan-down-symbolic"));
        let button = gtk::Button::builder().child(&button_content).build();

        let content = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .build();
        let popover = gtk::Popover::builder()
            .child(&content)
            .position(gtk::PositionType::Bottom)
            .build();
        popover.set_parent(&button);

        let menu = Rc::new(RepositoryMenu {
            button,
            label,
            popover,
            content,
            work_dir: RefCell::new(None),
            is_busy: Box::new(is_busy),
            on_switch: Rc::new(on_switch),
        });

        let weak = Rc::downgrade(&menu);
        menu.button.connect_clicked(move |_| {
            if let Some(menu) = weak.upgrade() {
                menu.open();
            }
        });

        menu
    }

    pub fn widget(&self) -> gtk::Button {
        self.button.clone()
    }

    /// Names the repository by the directory of its work tree, as read
    /// whenever the window refreshes.
    pub fn set_work_dir(&self, work_dir: Option<&str>) {
        let work_dir = work_dir.map(PathBuf::from);
        self.label.set_text(&work_dir.as_deref().map(directory_name).unwrap_or_else(|| "Repository".to_string()));
        // The label is only the last directory, and may be cut short
        self.button.set_tooltip_text(work_dir.as_deref().and_then(Path::to_str));
        *self.work_dir.borrow_mut() = work_dir;
    }

    /// The rows are made again on each opening, as another window may have
    /// opened a repository since.
    fn open(self: &Rc<Self>) {
        while let Some(child) = self.content.first_child() {
            self.content.remove(&child);
        }

        let current = self.work_dir.borrow().clone();
        if let Some(current) = &current {
            let current_row = gtk::Label::builder()
                .label(format!("\u{2714} {}", directory_name(current)))
                .tooltip_text(current.to_string_lossy())
                .xalign(0.0)
                .css_classes(["branch-menu-current"])
                .build();
            self.content.append(&current_row);
        }

        let recent: Vec<PathBuf> = app_settings::load_recent_repositories(&app_settings::recent_repositories_path())
            .into_iter()
            .filter(|work_dir| Some(work_dir) != current.as_ref())
            .collect();
        if !recent.is_empty() {
            let header = gtk::Label::builder()
                .label("Recent")
                .xalign(0.0)
                .css_classes(["branch-menu-header"])
                .build();
            self.content.append(&header);
        }
        // Switching waits until the running operation ends, like the other buttons
        let busy = (self.is_busy)();
        for work_dir in recent {
            self.content.append(&self.recent_row(work_dir, busy));
        }

        self.content.append(&gtk::Separator::new(gtk::Orientation::Horizontal));
        let open_folder_row = gtk::Button::builder()
            .child(&gtk::Label::builder().label("Open Folder\u{2026} (Ctrl+O)").xalign(0.0).build())
            .css_classes(["flat", "branch-menu-row"])
            .sensitive(!busy)
            .build();
        let weak = Rc::downgrade(self);
        open_folder_row.connect_clicked(move |_| {
            let Some(menu) = weak.upgrade() else { return };
            menu.popover.popdown();
            menu.choose_folder();
        });
        self.content.append(&open_folder_row);

        self.popover.popup();
    }

    fn recent_row(self: &Rc<Self>, work_dir: PathBuf, busy: bool) -> gtk::Button {
        let row_content = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .build();
        row_content.append(&gtk::Label::builder().label(directory_name(&work_dir)).xalign(0.0).build());
        // Repositories of the same name are told apart by where they are
        row_content.append(
            &gtk::Label::builder()
                .label(work_dir.to_string_lossy())
                .xalign(0.0)
                .css_classes(["dim-label"])
                .build(),
        );
        let row = gtk::Button::builder()
            .child(&row_content)
            .css_classes(["flat", "branch-menu-row"])
            .sensitive(!busy)
            .build();
        let weak = Rc::downgrade(self);
        row.connect_clicked(move |_| {
            let Some(menu) = weak.upgrade() else { return };
            menu.popover.popdown();
            (menu.on_switch)(work_dir.clone());
        });
        row
    }

    /// Asks for a folder of a repository, then switches to it.
    pub fn choose_folder(self: &Rc<Self>) {
        if (self.is_busy)() {
            return;
        }
        let parent = self.button.root().and_downcast::<gtk::Window>();
        let dialog = gtk::FileDialog::builder()
            .title("Open Repository")
            .accept_label("Open")
            .modal(true)
            .build();
        if let Some(work_dir) = self.work_dir.borrow().as_deref() {
            dialog.set_initial_folder(Some(&gtk::gio::File::for_path(work_dir)));
        }
        let on_switch = Rc::clone(&self.on_switch);
        dialog.select_folder(parent.as_ref(), None::<&gtk::gio::Cancellable>, move |result| {
            // Cancelling the dialog is an error too, which needs no telling
            if let Some(path) = result.ok().and_then(|folder| folder.path()) {
                on_switch(path);
            }
        });
    }
}

fn directory_name(work_dir: &Path) -> String {
    work_dir
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_else(|| work_dir.to_string_lossy().into_owned())
}
