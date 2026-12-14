use gtk::prelude::*;

#[macro_export]
macro_rules! dialog_when_error {
	($message_template:expr, $e:expr) => (
		if let Err(err) = $e {
			let msg = format!($message_template, err);
			$crate::gtk_utils::message_box_error(&msg)
		}
	)
}

pub fn message_box_error(message: &str) {
    gtk::AlertDialog::builder()
        .modal(true)
        .message(message)
        .build()
        .show(None::<&gtk::Window>);
}

pub fn icon_button(icon_name: &str, label: &str) -> gtk::Button {
    let content = icon_button_content(icon_name, label);
    let button = gtk::Button::builder()
        .child(&content)
        .tooltip_text(label)
        .build();
    set_accessible_label(&button, label);
    button
}

/// Names a widget for assistive technologies. A button otherwise takes its
/// name from everything it shows, a badge included ("Commit 1"), or from
/// its label as written ("v Stage").
pub fn set_accessible_label(widget: &impl IsA<gtk::Accessible>, label: &str) {
    // A button made with a label is named by that label, which would win
    widget.reset_relation(gtk::AccessibleRelation::LabelledBy);
    widget.update_property(&[gtk::accessible::Property::Label(label)]);
}

fn icon_button_content(icon_name: &str, label: &str) -> gtk::Box {
    let content = gtk::Box::builder()
        .orientation(gtk::Orientation::Horizontal)
        .spacing(6)
        .build();
    content.append(&gtk::Image::from_icon_name(icon_name));
    content.append(&gtk::Label::new(Some(label)));
    content
}

/// The CSS class of the badge on a `BadgeButton`. The window that uses one styles it.
pub const BUTTON_BADGE_CSS_CLASS: &str = "button-badge";

/// An icon button that can show a small badge after its label, like `↑3`.
pub struct BadgeButton {
    button: gtk::Button,
    badge: gtk::Label,
}

impl BadgeButton {
    /// The badge is hidden until `set_badge` gives it a text.
    pub fn new(icon_name: &str, label: &str) -> BadgeButton {
        let content = icon_button_content(icon_name, label);
        let badge = gtk::Label::builder()
            .css_classes([BUTTON_BADGE_CSS_CLASS])
            .valign(gtk::Align::Center)
            .visible(false)
            .build();
        content.append(&badge);

        let button = gtk::Button::builder()
            .child(&content)
            .tooltip_text(label)
            .build();
        // The badge and the tooltip, which tells what it counts, reach
        // assistive technologies as the description
        set_accessible_label(&button, label);
        BadgeButton { button, badge }
    }

    pub fn button(&self) -> &gtk::Button {
        &self.button
    }

    /// Shows the badge with the text, or hides it with `None`.
    pub fn set_badge(&self, text: Option<&str>) {
        match text {
            Some(text) => {
                self.badge.set_text(text);
                self.badge.set_visible(true);
            }
            None => self.badge.set_visible(false),
        }
    }
}
