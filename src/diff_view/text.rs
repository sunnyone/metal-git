use gtk::prelude::*;
use std::cell::RefCell;
use std::rc::Rc;

use super::diff_text_view::{DiffTextView, Expander, Row, RowRecorder};
use crate::diff::{DiffHunk, DiffLine, FileDiff, FileStatus, Gap, GapButtons, LineKind, Reveal, Token};

const BASE: &str = "base";
pub const FILE_HEADER: &str = "file-header";
const HUNK_HEADER: &str = "hunk-header";
pub const ADDED: &str = "added";
pub const REMOVED: &str = "removed";
pub const ADDED_EMPHASIS: &str = "added-emphasis";
pub const REMOVED_EMPHASIS: &str = "removed-emphasis";
pub const NOTE: &str = "note";
/// The line counts on the head line of a file, which matter less than its path
const NOTE_COUNTS: &str = "note-counts";
/// Carried by the lines of a file below its head line, which it indents
pub const FILE_BODY: &str = "file-body";
/// The line that stands for unchanged lines left out of a diff
const GAP: &str = "gap";
const LINK: &str = "link";
/// Makes room on the head line of a hunk for two buttons of a gap, one over
/// the other
const TWO_EXPANDERS: &str = "two-expanders";

// Translucent so that they read well on light and dark themes
pub const FILE_HEADER_BACKGROUND: &str = "rgba(127,127,127,0.22)";
pub const HUNK_HEADER_BACKGROUND: &str = "rgba(90,140,255,0.12)";
pub const GAP_BACKGROUND: &str = "rgba(90,140,255,0.06)";
pub const ADDED_BACKGROUND: &str = "rgba(46,160,67,0.16)";
pub const REMOVED_BACKGROUND: &str = "rgba(248,81,73,0.16)";
pub const FILLER_BACKGROUND: &str = "rgba(127,127,127,0.10)";
pub const FILE_SEPARATOR_COLOR: &str = "rgba(127,127,127,0.65)";
/// How far the lines of a file are indented from its head line
const FILE_BODY_INDENT: i32 = 20;
/// Added above and below a line that has two buttons of a gap beside it
const TWO_EXPANDERS_PADDING: i32 = 6;
pub const LINENO_COLOR: &str = "rgba(127,127,127,0.85)";

const OPEN_MARKER: &str = "▾";
const CLOSED_MARKER: &str = "▸";

fn create_tag_table() -> gtk::TextTagTable {
    let table = gtk::TextTagTable::new();
    let tags = [
        // Defined first so that every other tag overrides it
        gtk::TextTag::new(Some(BASE)),
        gtk::TextTag::builder()
            .name(FILE_HEADER)
            .weight(700)
            .pixels_above_lines(10)
            .pixels_below_lines(4)
            .build(),
        gtk::TextTag::builder()
            .name(HUNK_HEADER)
            .foreground("rgba(90,130,210,1)")
            .build(),
        // Only mark the lines; DiffTextView draws their backgrounds
        gtk::TextTag::new(Some(ADDED)),
        gtk::TextTag::new(Some(REMOVED)),
        gtk::TextTag::builder()
            .name(FILE_BODY)
            .left_margin(FILE_BODY_INDENT)
            .build(),
        gtk::TextTag::builder()
            .name(NOTE)
            .foreground("rgba(127,127,127,1)")
            .style(gtk::pango::Style::Italic)
            .build(),
        gtk::TextTag::builder()
            .name(GAP)
            .foreground("rgba(127,127,127,1)")
            .build(),
        gtk::TextTag::builder()
            .name(TWO_EXPANDERS)
            .pixels_above_lines(TWO_EXPANDERS_PADDING)
            .pixels_below_lines(TWO_EXPANDERS_PADDING)
            .build(),
        gtk::TextTag::builder()
            .name(LINK)
            .foreground("rgba(70,120,220,1)")
            .underline(gtk::pango::Underline::Single)
            .build(),
        gtk::TextTag::builder()
            .name(NOTE_COUNTS)
            .foreground("rgba(127,127,127,1)")
            .weight(400)
            .build(),
        // Defined last so that they draw over the line backgrounds
        gtk::TextTag::builder()
            .name(ADDED_EMPHASIS)
            .background("rgba(46,160,67,0.45)")
            .build(),
        gtk::TextTag::builder()
            .name(REMOVED_EMPHASIS)
            .background("rgba(248,81,73,0.45)")
            .build(),
    ];
    for tag in &tags {
        table.add(tag);
    }
    // Colors of tokens, which set only the foreground so that the line
    // backgrounds and the emphasis show through
    add_token_tags(&table);
    // Badges of the status of a file, drawn over the line backgrounds
    for status in FileStatus::ALL {
        table.add(&status_tag(status));
    }
    table
}

/// Adds the tags that color the kinds of tokens, named by `token_tag_name`.
pub fn add_token_tags(table: &gtk::TextTagTable) {
    for token in Token::ALL {
        table.add(&token_tag(token));
    }
}

pub fn token_tag_name(token: Token) -> &'static str {
    match token {
        Token::Comment => "token-comment",
        Token::String => "token-string",
        Token::Keyword => "token-keyword",
        Token::Constant => "token-constant",
        Token::Type => "token-type",
        Token::Function => "token-function",
    }
}

/// The color of a kind of token, of a middle lightness so that it reads on
/// light and dark themes, as the other colors of the view do.
fn token_color(token: Token) -> &'static str {
    match token {
        Token::Comment => "rgba(127,127,127,1)",
        Token::String => "rgba(196,110,30,1)",
        Token::Keyword => "rgba(170,80,210,1)",
        Token::Constant => "rgba(40,130,215,1)",
        Token::Type => "rgba(20,150,150,1)",
        Token::Function => "rgba(150,130,20,1)",
    }
}

fn token_tag(token: Token) -> gtk::TextTag {
    let tag = gtk::TextTag::builder()
        .name(token_tag_name(token))
        .foreground(token_color(token))
        .build();
    if token == Token::Comment {
        tag.set_style(gtk::pango::Style::Italic);
    }
    tag
}

fn status_tag_name(status: FileStatus) -> String {
    format!("status-{}", status.letter())
}

/// A badge of white bold text on the color of a status.
fn status_tag(status: FileStatus) -> gtk::TextTag {
    gtk::TextTag::builder()
        .name(status_tag_name(status))
        .foreground("white")
        .background(super::status_color(status))
        .weight(700)
        .build()
}

pub fn create_text_view() -> DiffTextView {
    let buffer = gtk::TextBuffer::builder()
        .tag_table(&create_tag_table())
        .build();
    let view = DiffTextView::new(&buffer);
    view.set_editable(false);
    view.set_cursor_visible(false);
    view.set_monospace(true);
    view.set_top_margin(4);
    view.set_bottom_margin(4);

    if let Some(family) = latin_monospace_family(view.upcast_ref()) {
        let base = buffer.tag_table().lookup(BASE).unwrap();
        base.set_family(Some(&family));
    }
    view
}

/// The font that the generic monospace family resolves to for Latin text.
///
/// Digits, spaces and punctuation belong to no script, so Pango draws them in
/// the font of the text around them, or in the font of the locale on a line
/// with nothing else, such as an empty line. In a Japanese locale that is a
/// Japanese font with other widths, which shifts indentation and columns.
/// Naming the Latin font keeps them in one font, while the characters it does
/// not have still fall back to the other fonts.
fn latin_monospace_family(view: &gtk::TextView) -> Option<String> {
    let context = view.pango_context();
    let mut desc = gtk::pango::FontDescription::new();
    desc.set_family("monospace");
    let fontset = context.load_fontset(&desc, &gtk::pango::Language::from_string("en"))?;
    let font = fontset.font('0' as u32);
    font.describe().family().map(|f| f.to_string())
}

/// The font the text of the view is drawn in, apart from the characters that
/// fall back to other fonts.
pub fn text_font(view: &gtk::TextView) -> gtk::pango::FontDescription {
    let mut font = view.pango_context().font_description().unwrap_or_default();
    if let Some(family) = latin_monospace_family(view) {
        font.set_family(&family);
    }
    font
}

/// Gives the whole buffer the base font. Call it after filling the buffer.
pub fn apply_base_font(buffer: &gtk::TextBuffer) {
    buffer.apply_tag_by_name(BASE, &buffer.start_iter(), &buffer.end_iter());
}

/// Finishes lines inserted between two file head lines: gives them the base
/// font, and takes off the style of the head lines. Adjacent ranges of a tag
/// join into one, so the lines inserted between two head lines fall inside
/// the range of `FILE_HEADER`.
pub fn finish_file_body(buffer: &gtk::TextBuffer, start: &gtk::TextIter, end: &gtk::TextIter) {
    buffer.remove_tag_by_name(FILE_HEADER, start, end);
    buffer.apply_tag_by_name(BASE, start, end);
}

pub fn scrolled(child: &impl IsA<gtk::Widget>) -> gtk::ScrolledWindow {
    gtk::ScrolledWindow::builder()
        .hscrollbar_policy(gtk::PolicyType::Automatic)
        .vscrollbar_policy(gtk::PolicyType::Automatic)
        .hexpand(true)
        .vexpand(true)
        .child(child)
        .build()
}

pub fn insert(buffer: &gtk::TextBuffer, iter: &mut gtk::TextIter, text: &str, tags: &[&str]) {
    buffer.insert_with_tags_by_name(iter, text, tags);
}

pub fn line_tags(kind: LineKind) -> (Option<&'static str>, &'static str) {
    match kind {
        LineKind::Added => (Some(ADDED), ADDED_EMPHASIS),
        LineKind::Removed => (Some(REMOVED), REMOVED_EMPHASIS),
        LineKind::Context => (None, ADDED_EMPHASIS),
    }
}

/// Inserts the content of a line and its line break, emphasizing its changed
/// words and coloring its tokens. `tags` apply to the whole line.
pub fn insert_content(
    buffer: &gtk::TextBuffer,
    iter: &mut gtk::TextIter,
    line: &DiffLine,
    tags: &[&str],
) {
    let (_, emphasis_tag) = line_tags(line.kind);
    for segment in line.segments() {
        let mut segment_tags = tags.to_vec();
        if segment.emphasized {
            segment_tags.push(emphasis_tag);
        }
        if let Some(token) = segment.token {
            segment_tags.push(token_tag_name(token));
        }
        insert(buffer, iter, &line.content[segment.range], &segment_tags);
    }
    insert(buffer, iter, "\n", tags);
}

/// The label of the head line of a file, in segments with the tags of each:
/// a badge of its status, which is one letter wide so that the paths line up,
/// then its path, which matters most, then its line counts.
pub fn file_header_segments(file: &FileDiff) -> Vec<(String, Vec<String>)> {
    vec![
        (
            format!(" {} ", file.status.letter()),
            vec![status_tag_name(file.status)],
        ),
        (format!(" {}", file.display_path()), vec![]),
        (
            format!(
                "    +{} −{}",
                file.count_lines(LineKind::Added),
                file.count_lines(LineKind::Removed)
            ),
            vec![NOTE_COUNTS.to_string()],
        ),
    ]
}

/// A note shown in place of the lines of a file that has none to show: a
/// binary file, one whose whitespace alone changed while whitespace is hidden,
/// or one whose content did not change, such as a file that was only renamed.
pub fn body_note(file: &FileDiff) -> Option<&'static str> {
    if file.binary {
        Some("Binary file\n")
    } else if file.hunks.is_empty()
        && file.whitespace_ignored
        && file.status == FileStatus::Modified
    {
        Some("Only whitespace changed\n")
    } else if file.hunks.is_empty() {
        Some("No changes in the content\n")
    } else {
        None
    }
}

/// Where a file is in a view, and whether its lines are in the buffer yet.
pub struct FileSlot {
    /// The fold that the head line of the file opens and closes
    pub fold: usize,
    /// At the start of the head line. It has right gravity, so that it stays on
    /// its line when the lines of the file before are inserted.
    pub head: gtk::TextMark,
    /// The tag that the lines of the file carry
    pub body: String,
    /// The lines of a closed file are inserted only when it is opened
    pub loaded: bool,
    /// Where the lines of the file are, to color them once their tokens come
    pub content_rows: Vec<ContentRow>,
}

/// Where a line of a file is in a buffer: the index of its hunk and its index
/// in the hunk, then its line in the buffer counted from the start of the
/// lines of the file, which stays when the files before open or close.
pub type ContentRow = (usize, usize, i32);

/// The index of a line of a hunk, from a reference to it.
pub fn line_index(hunk: &DiffHunk, line: &DiffLine) -> usize {
    let start = hunk.lines.as_ptr() as usize;
    (line as *const DiffLine as usize - start) / std::mem::size_of::<DiffLine>()
}

/// Colors the tokens of the lines of a file, which were inserted plain before
/// their tokens were found.
pub fn color_file_body(buffer: &gtk::TextBuffer, slot: &FileSlot, file: &FileDiff) {
    if !slot.loaded {
        return;
    }
    let base = file_body_iter(buffer, slot).line();
    for &(hunk_index, line_index, row) in &slot.content_rows {
        let Some(line) = file.hunks.get(hunk_index).and_then(|h| h.lines.get(line_index)) else {
            continue;
        };
        for (range, token) in &line.syntax {
            let start = buffer.iter_at_line_index(base + row, range.start as i32);
            let end = buffer.iter_at_line_index(base + row, range.end as i32);
            if let (Some(start), Some(end)) = (start, end) {
                buffer.apply_tag_by_name(token_tag_name(*token), &start, &end);
            }
        }
    }
}

/// Inserts the head line of a file, which opens and closes the file when clicked.
pub fn insert_file_head(
    folds: &Folds,
    iter: &mut gtk::TextIter,
    file: &FileDiff,
    open: bool,
) -> FileSlot {
    let buffer = iter.buffer();
    let start = iter.offset();
    let fold = folds.len();
    let segments = file_header_segments(file);
    let tag_refs: Vec<Vec<&str>> = segments
        .iter()
        .map(|(_, tags)| tags.iter().map(|t| t.as_str()).collect())
        .collect();
    let segment_refs: Vec<(&str, &[&str])> = segments
        .iter()
        .zip(&tag_refs)
        .map(|((text, _), tags)| (text.as_str(), tags.as_slice()))
        .collect();
    let body = folds.insert_head_segments(iter, &segment_refs, &[FILE_HEADER], open);
    let head = buffer.create_mark(None, &buffer.iter_at_offset(start), false);
    FileSlot {
        fold,
        head,
        body,
        loaded: false,
        content_rows: Vec::new(),
    }
}

/// Scrolls the head line of a file to the top. Lines that are not laid out yet
/// have an estimated height, so the view scrolls once more after the layout of
/// the buffer is done, which runs at a higher priority than the default idle.
pub fn scroll_to_file_head(view: &gtk::TextView, slot: &FileSlot) {
    view.scroll_to_mark(&slot.head, 0.0, true, 0.0, 0.0);
    let view = view.clone();
    let head = slot.head.clone();
    gtk::glib::idle_add_local_once(move || {
        if !head.is_deleted() {
            view.scroll_to_mark(&head, 0.0, true, 0.0, 0.0);
        }
    });
}

/// Deletes the marks of the files shown before. Call it before showing others.
pub fn forget_file_slots(buffer: &gtk::TextBuffer, slots: &mut Vec<FileSlot>) {
    for slot in slots.drain(..) {
        buffer.delete_mark(&slot.head);
    }
}

/// Where the lines of a file go: the start of the line after its head line.
pub fn file_body_iter(buffer: &gtk::TextBuffer, slot: &FileSlot) -> gtk::TextIter {
    let mut iter = buffer.iter_at_mark(&slot.head);
    iter.forward_line();
    iter
}

/// Deletes the lines of a file, so that they can be inserted again, and
/// returns the range of lines they took. `next` is the slot of the file after.
pub fn delete_file_body(
    buffer: &gtk::TextBuffer,
    slot: &FileSlot,
    next: Option<&FileSlot>,
) -> std::ops::Range<usize> {
    let mut start = file_body_iter(buffer, slot);
    let mut end = match next {
        Some(next) => buffer.iter_at_mark(&next.head),
        None => buffer.end_iter(),
    };
    let lines = start.line() as usize..end.line() as usize;
    buffer.delete(&mut start, &mut end);
    lines
}

/// Scrolls a view back to where it was before its lines changed, so that the
/// lines above the change stay in place. The layout of the changed lines
/// finishes later, so it scrolls back once more then.
pub fn restore_scroll(adjustment: &gtk::Adjustment, value: f64) {
    adjustment.set_value(value);
    let adjustment = adjustment.clone();
    gtk::glib::idle_add_local_once(move || adjustment.set_value(value));
}

/// Called with the index of a hunk, as a `Gap` gives it, and which lines of
/// the gap before it to reveal.
pub type RevealGap = Rc<dyn Fn(usize, Reveal)>;

/// Called with the index of a file as well as what `RevealGap` gets.
pub type RevealFileGap = Rc<dyn Fn(usize, usize, Reveal)>;

/// The `RevealGap` of one file.
pub fn reveal_gap_of(handler: &RevealFileGap, file_index: usize) -> RevealGap {
    let handler = handler.clone();
    Rc::new(move |before_hunk, how| handler(file_index, before_hunk, how))
}

/// The gaps of a file at an index, each with the buttons that reveal its lines.
pub fn expandable_gaps(file: &FileDiff, file_index: usize) -> Vec<(Gap, Expander)> {
    let hunk_count = file.hunks.len();
    file.gaps()
        .into_iter()
        .map(|gap| {
            let expander = Expander {
                file_index,
                before_hunk: gap.before_hunk,
                buttons: gap.buttons(hunk_count),
            };
            (gap, expander)
        })
        .collect()
}

/// Inserts the head line of a hunk, which opens and closes it when clicked,
/// and returns the name of the tag that its lines must carry. The gutter draws
/// the buttons of the gap before the hunk beside it.
pub fn insert_hunk_head(
    folds: &Folds,
    rows: &mut RowRecorder,
    iter: &mut gtk::TextIter,
    header: &str,
    expander: Option<Expander>,
    tags: &[&str],
) -> String {
    rows.set(iter, Row::HunkHeader(expander));
    let mut head_tags = tags.to_vec();
    head_tags.push(HUNK_HEADER);
    if expander.is_some_and(|e| e.buttons == GapButtons::Both) {
        head_tags.push(TWO_EXPANDERS);
    }
    folds.insert_head(iter, header, &head_tags, true)
}

/// Inserts the line that stands for the gap after the last hunk, whose
/// buttons the gutter draws beside it.
pub fn insert_trailing_gap(
    rows: &mut RowRecorder,
    iter: &mut gtk::TextIter,
    expander: Expander,
    tags: &[&str],
) {
    rows.set(iter, Row::Gap(expander));
    let mut gap_tags = tags.to_vec();
    gap_tags.push(GAP);
    insert(&iter.buffer(), iter, "\n", &gap_tags);
}

/// Adds a link that reveals the whole of a gap to the end of the line just
/// inserted before `iter`, unless the button of the gap already does.
pub fn insert_show_all(
    links: &Links,
    iter: &mut gtk::TextIter,
    gap: &Gap,
    expander: Expander,
    tags: &[&str],
    reveal: &RevealGap,
) {
    if expander.buttons == GapButtons::All {
        return;
    }
    let label = match gap.count {
        Some(count) => format!("Show all {} lines", count),
        None => "Show all".to_string(),
    };
    let mut gap_tags = tags.to_vec();
    gap_tags.push(GAP);

    // Before the line break, outside the head of a fold, so that the click
    // does not also close the hunk
    iter.backward_char();
    if !iter.starts_line() {
        insert(&iter.buffer(), iter, "    ", &gap_tags);
    }
    let reveal = reveal.clone();
    let before_hunk = gap.before_hunk;
    links.insert(
        iter,
        &label,
        &gap_tags,
        "Show all the hidden lines here",
        move || reveal(before_hunk, Reveal::All),
    );
    iter.forward_char();
}

/// Hides the lines of a closed fold. An open one leaves their visibility unset
/// rather than visible, so that a closed fold around it, such as a file around
/// a hunk, still hides them whatever the priorities of the tags.
fn set_body_open(body: &gtk::TextTag, open: bool) {
    body.set_invisible(!open);
    body.set_property("invisible-set", !open);
}

struct Fold {
    head: gtk::TextTag,
    body: gtk::TextTag,
    head_tags: Vec<String>,
}

/// Called with the index of a fold and whether it is now open.
type ToggledCallback = Box<dyn Fn(usize, bool)>;

/// Sections of a text view that open and close when their head line is clicked.
pub struct Folds {
    view: gtk::TextView,
    folds: RefCell<Vec<Fold>>,
    on_toggled: RefCell<Option<ToggledCallback>>,
}

impl Folds {
    pub fn new(view: &gtk::TextView) -> Rc<Folds> {
        let folds = Rc::new(Folds {
            view: view.clone(),
            folds: RefCell::new(Vec::new()),
            on_toggled: RefCell::new(None),
        });

        let click = gtk::GestureClick::new();
        let w = Rc::downgrade(&folds);
        click.connect_released(move |_, _, x, y| {
            if let Some(folds) = w.upgrade() {
                folds.clicked(x, y);
            }
        });
        view.add_controller(click);

        folds
    }

    /// Calls `callback` with the index of a fold and whether it is now open,
    /// whenever a click opens or closes it.
    pub fn connect_toggled(&self, callback: impl Fn(usize, bool) + 'static) {
        self.on_toggled.replace(Some(Box::new(callback)));
    }

    /// Forgets the folds of the previous content. Call it before clearing the buffer.
    pub fn clear(&self) {
        let table = self.view.buffer().tag_table();
        for fold in self.folds.borrow_mut().drain(..) {
            table.remove(&fold.head);
            table.remove(&fold.body);
        }
    }

    /// The number of folds, which is the index the next one gets.
    pub fn len(&self) -> usize {
        self.folds.borrow().len()
    }

    /// Inserts a head line and returns the name of the tag that the lines of the
    /// section must carry.
    pub fn insert_head(
        &self,
        iter: &mut gtk::TextIter,
        label: &str,
        tags: &[&str],
        open: bool,
    ) -> String {
        self.insert_head_segments(iter, &[(label, &[])], tags, open)
    }

    /// Inserts a head line whose label is in segments, each with tags of its
    /// own on top of `tags`, and returns the name of the tag that the lines of
    /// the section must carry.
    pub fn insert_head_segments(
        &self,
        iter: &mut gtk::TextIter,
        label: &[(&str, &[&str])],
        tags: &[&str],
        open: bool,
    ) -> String {
        let buffer = self.view.buffer();
        let table = buffer.tag_table();
        let mut folds = self.folds.borrow_mut();
        let index = folds.len();

        let head = gtk::TextTag::new(Some(&format!("fold-head-{}", index)));
        let body = gtk::TextTag::new(Some(&format!("fold-body-{}", index)));
        set_body_open(&body, open);
        table.add(&head);
        table.add(&body);

        let mut head_tags: Vec<String> = tags.iter().map(|t| t.to_string()).collect();
        head_tags.push(head.name().unwrap().to_string());
        let head_tag_refs: Vec<&str> = head_tags.iter().map(|t| t.as_str()).collect();

        let marker = if open { OPEN_MARKER } else { CLOSED_MARKER };
        insert(&buffer, iter, marker, &head_tag_refs);
        insert(&buffer, iter, " ", &head_tag_refs);
        for (text, extra_tags) in label {
            let mut segment_tags = head_tag_refs.clone();
            segment_tags.extend_from_slice(extra_tags);
            insert(&buffer, iter, text, &segment_tags);
        }
        insert(&buffer, iter, "\n", &head_tag_refs);

        let body_name = body.name().unwrap().to_string();
        folds.push(Fold {
            head,
            body,
            head_tags,
        });
        body_name
    }

    fn clicked(&self, x: f64, y: f64) {
        let (bx, by) =
            self.view
                .window_to_buffer_coords(gtk::TextWindowType::Widget, x as i32, y as i32);
        let Some(iter) = self.view.iter_at_location(bx, by) else {
            return;
        };

        let found = self
            .folds
            .borrow()
            .iter()
            .enumerate()
            .find(|(_, f)| iter.has_tag(&f.head))
            .map(|(index, f)| (index, f.body.is_invisible()));
        let Some((index, open)) = found else {
            return;
        };

        self.set_open(index, open);
        if let Some(callback) = self.on_toggled.borrow().as_ref() {
            callback(index, open);
        }
    }

    /// Opens or closes a fold, without notifying `connect_toggled`.
    pub fn set_open(&self, index: usize, open: bool) {
        let folds = self.folds.borrow();
        let Some(fold) = folds.get(index) else {
            return;
        };
        if fold.body.is_invisible() != open {
            return;
        }
        set_body_open(&fold.body, open);

        let buffer = self.view.buffer();
        let mut start = buffer.start_iter();
        // The head line is gone once the lines of its file are drawn again
        if !start.starts_tag(Some(&fold.head)) && !start.forward_to_tag_toggle(Some(&fold.head)) {
            return;
        }
        let mut end = start;
        end.forward_char();
        buffer.delete(&mut start, &mut end);
        let marker = if open { OPEN_MARKER } else { CLOSED_MARKER };
        let tag_refs: Vec<&str> = fold.head_tags.iter().map(|t| t.as_str()).collect();
        insert(&buffer, &mut start, marker, &tag_refs);
    }
}

struct Link {
    tag: gtk::TextTag,
    tooltip: String,
    action: Rc<dyn Fn()>,
}

/// Clickable spans of a text view, each running an action, with a tooltip.
pub struct Links {
    view: gtk::TextView,
    links: RefCell<Vec<Link>>,
}

impl Links {
    pub fn new(view: &gtk::TextView) -> Rc<Links> {
        let links = Rc::new(Links {
            view: view.clone(),
            links: RefCell::new(Vec::new()),
        });

        let click = gtk::GestureClick::new();
        let w = Rc::downgrade(&links);
        click.connect_released(move |_, _, x, y| {
            let Some(links) = w.upgrade() else {
                return;
            };
            // Cloned out first, as the action redraws the lines and their links
            let action = links.find(x, y, |link| link.action.clone());
            if let Some(action) = action {
                action();
            }
        });
        view.add_controller(click);

        let motion = gtk::EventControllerMotion::new();
        let w = Rc::downgrade(&links);
        motion.connect_motion(move |_, x, y| {
            if let Some(links) = w.upgrade() {
                let over = links.find(x, y, |_| ()).is_some();
                links
                    .view
                    .set_cursor_from_name(Some(if over { "pointer" } else { "text" }));
            }
        });
        view.add_controller(motion);

        view.set_has_tooltip(true);
        let w = Rc::downgrade(&links);
        view.connect_query_tooltip(move |_, x, y, _, tooltip| {
            let Some(links) = w.upgrade() else {
                return false;
            };
            match links.find(x as f64, y as f64, |link| link.tooltip.clone()) {
                Some(text) => {
                    tooltip.set_text(Some(&text));
                    true
                }
                None => false,
            }
        });

        links
    }

    /// Forgets the links of the previous content. Call it before clearing the buffer.
    pub fn clear(&self) {
        let table = self.view.buffer().tag_table();
        for link in self.links.borrow_mut().drain(..) {
            table.remove(&link.tag);
        }
    }

    /// Forgets the links whose text was deleted.
    pub fn forget_deleted(&self) {
        let buffer = self.view.buffer();
        let table = buffer.tag_table();
        self.links.borrow_mut().retain(|link| {
            let mut iter = buffer.start_iter();
            let present =
                iter.starts_tag(Some(&link.tag)) || iter.forward_to_tag_toggle(Some(&link.tag));
            if !present {
                table.remove(&link.tag);
            }
            present
        });
    }

    pub fn insert(
        &self,
        iter: &mut gtk::TextIter,
        label: &str,
        tags: &[&str],
        tooltip: &str,
        action: impl Fn() + 'static,
    ) {
        let buffer = self.view.buffer();
        let mut links = self.links.borrow_mut();
        // Numbered past any link already in the table, as links are forgotten
        // when their lines are redrawn
        let mut index = links.len();
        while buffer
            .tag_table()
            .lookup(&format!("link-{}", index))
            .is_some()
        {
            index += 1;
        }
        let tag = gtk::TextTag::new(Some(&format!("link-{}", index)));
        buffer.tag_table().add(&tag);

        let tag_name = tag.name().unwrap().to_string();
        let mut all_tags = tags.to_vec();
        all_tags.push(LINK);
        all_tags.push(&tag_name);
        insert(&buffer, iter, label, &all_tags);

        links.push(Link {
            tag,
            tooltip: tooltip.to_string(),
            action: Rc::new(action),
        });
    }

    fn find<T>(&self, x: f64, y: f64, get: impl Fn(&Link) -> T) -> Option<T> {
        let (bx, by) =
            self.view
                .window_to_buffer_coords(gtk::TextWindowType::Widget, x as i32, y as i32);
        let iter = self.view.iter_at_location(bx, by)?;
        self.links
            .borrow()
            .iter()
            .find(|l| iter.has_tag(&l.tag))
            .map(get)
    }
}
