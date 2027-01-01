//! Tag parsing for FFON element strings.
//!
//! Tags are HTML-like markers embedded in string content that control rendering
//! and interactivity. They support escaped angle brackets: `\<` → `<`.
//!
//! Example: `"Edit this: <input>hello</input>"` is an editable field.

// ---------------------------------------------------------------------------
// Internal helpers
// ---------------------------------------------------------------------------

/// Like `str::find` but skips matches where `<` is preceded by `\`.
///
/// For an opening tag only. [`escape`] writes both brackets, so a literal closing tag is
/// `\</input\>`, which a search for `</input>` never finds. `\</input>` is a value that
/// ends in a backslash, then its closing tag, so closing tags are searched for plainly,
/// as `extract_input` always did.
fn find_unescaped(haystack: &str, needle: &str) -> Option<usize> {
    let bytes = haystack.as_bytes();
    let needle_bytes = needle.as_bytes();
    if needle_bytes.is_empty() {
        return Some(0);
    }
    let mut start = 0;
    while start + needle_bytes.len() <= bytes.len() {
        if let Some(rel) = bytes[start..]
            .windows(needle_bytes.len())
            .position(|w| w == needle_bytes)
        {
            let abs = start + rel;
            if abs > 0 && bytes[abs - 1] == b'\\' {
                start = abs + 1;
                continue;
            }
            return Some(abs);
        } else {
            break;
        }
    }
    None
}

/// Undo [`escape`]: `\<` → `<` and `\>` → `>`. Safe on text that was never escaped.
pub fn unescape(s: &str) -> String {
    let mut result = String::with_capacity(s.len());
    let mut chars = s.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '\\' {
            match chars.peek() {
                Some('<') | Some('>') => {
                    result.push(chars.next().unwrap());
                }
                _ => result.push(c),
            }
        } else {
            result.push(c);
        }
    }
    result
}

/// Extract the slice between `open_tag` and `close_tag` within `text`, skipping escaped tags.
/// Returns `None` if either tag is missing.
fn extract_between<'a>(text: &'a str, open: &str, open_len: usize, close: &str) -> Option<&'a str> {
    let start_pos = find_unescaped(text, open)?;
    let content_start = start_pos + open_len;
    let close_pos = text[content_start..].find(close)?;
    Some(&text[content_start..content_start + close_pos])
}

/// Extract the slice after `open_tag` (no close tag required), skipping escaped tags.
fn extract_after<'a>(text: &'a str, open: &str, open_len: usize, close: &str) -> Option<&'a str> {
    let start_pos = find_unescaped(text, open)?;
    let content_start = start_pos + open_len;
    let end = text[content_start..]
        .find(close)
        .map(|p| content_start + p)
        .unwrap_or(text.len());
    Some(&text[content_start..end])
}

// ---------------------------------------------------------------------------
// Tag constants
// ---------------------------------------------------------------------------

// <src=N> — source-line annotation added by the editor parser to each FFON element.
//   Encodes the 0-based line index of the element in the original source file.
// <srcins=N> — editor-internal insert placeholder: "insert new line at position N".
// <dir> / <file> — editor directory-view markers distinguishing directory from file entries.
const SRC_PREFIX: &str = "<src=";
const SRCINS_PREFIX: &str = "<srcins=";
const TAG_CLOSE_CHAR: char = '>';
const DIR_TAG: &str = "<dir>";
const FILE_TAG: &str = "<file>";

const INPUT_OPEN: &str = "<input>";
const INPUT_CLOSE: &str = "</input>";
const PASSWORD_OPEN: &str = "<password>";
const PASSWORD_CLOSE: &str = "</password>";
const RADIO_OPEN: &str = "<radio>";
const RADIO_CLOSE: &str = "</radio>";
const CHECKED_OPEN: &str = "<checked>";
const CHECKED_CLOSE: &str = "</checked>";
const CHECKBOX_OPEN: &str = "<checkbox>";
const CHECKBOX_CHECKED_OPEN: &str = "<checkbox checked>";
const CHECKBOX_CLOSE: &str = "</checkbox>";
const LINK_OPEN: &str = "<link>";
const LINK_CLOSE: &str = "</link>";
const IMAGE_OPEN: &str = "<image>";
const IMAGE_CLOSE: &str = "</image>";
const ID_OPEN: &str = "<id>";
const ID_CLOSE: &str = "</id>";
const BUTTON_OPEN: &str = "<button>";
const BUTTON_CLOSE: &str = "</button>";
const MANY_OPT_TAG: &str = "<many-opt></many-opt>";
const ONE_OPT_TAG: &str = "<one-opt></one-opt>";
const META_TAG: &str = "<meta>";

// ---------------------------------------------------------------------------
// <input>...</input>
// ---------------------------------------------------------------------------

/// Returns true if `text` contains `<input>...</input>`.
pub fn has_input(text: &str) -> bool {
    find_unescaped(text, INPUT_OPEN).is_some() && text.contains(INPUT_CLOSE)
}

/// Extracts content between `<input>` and `</input>`.
pub fn extract_input(text: &str) -> Option<String> {
    extract_between(text, INPUT_OPEN, INPUT_OPEN.len(), INPUT_CLOSE).map(|s| s.to_owned())
}

/// Wraps `content` in `<input>...</input>`.
pub fn format_input(content: &str) -> String {
    format!("{INPUT_OPEN}{content}{INPUT_CLOSE}")
}

// ---------------------------------------------------------------------------
// <password>...</password>
// ---------------------------------------------------------------------------
//
// A `<password>` field behaves exactly like `<input>` (editable in place,
// value round-trips through `strip_display`), but consumers are expected to
// render its content masked. Use [`mask_password`] for the one-asterisk-per-
// character masking rule. Any provider opts in by emitting `<password>...`
// instead of `<input>...`.

/// Returns true if `text` contains `<password>...</password>`.
pub fn has_password(text: &str) -> bool {
    find_unescaped(text, PASSWORD_OPEN).is_some() && text.contains(PASSWORD_CLOSE)
}

/// Extracts content between `<password>` and `</password>`.
pub fn extract_password(text: &str) -> Option<String> {
    extract_between(text, PASSWORD_OPEN, PASSWORD_OPEN.len(), PASSWORD_CLOSE).map(|s| s.to_owned())
}

/// Wraps `content` in `<password>...</password>`.
pub fn format_password(content: &str) -> String {
    format!("{PASSWORD_OPEN}{content}{PASSWORD_CLOSE}")
}

/// Masks `content` as one `*` per character — the canonical rendering for a
/// `<password>` value. Length is intentionally preserved (not hidden).
pub fn mask_password(content: &str) -> String {
    "*".repeat(content.chars().count())
}

// ---------------------------------------------------------------------------
// <radio>...</radio>
// ---------------------------------------------------------------------------

pub fn has_radio(text: &str) -> bool {
    find_unescaped(text, RADIO_OPEN).is_some()
}

pub fn extract_radio(text: &str) -> Option<String> {
    extract_after(text, RADIO_OPEN, RADIO_OPEN.len(), RADIO_CLOSE).map(|s| s.to_owned())
}

// ---------------------------------------------------------------------------
// <checked>...</checked>
// ---------------------------------------------------------------------------

pub fn has_checked(text: &str) -> bool {
    find_unescaped(text, CHECKED_OPEN).is_some()
}

pub fn extract_checked(text: &str) -> Option<String> {
    extract_after(text, CHECKED_OPEN, CHECKED_OPEN.len(), CHECKED_CLOSE).map(|s| s.to_owned())
}

pub fn format_checked(content: &str) -> String {
    format!("{CHECKED_OPEN}{content}")
}

// ---------------------------------------------------------------------------
// <checkbox>...</checkbox> / <checkbox checked>...</checkbox>
// ---------------------------------------------------------------------------

/// Returns true if `text` has `<checkbox>` but NOT `<checkbox checked>`.
pub fn has_checkbox(text: &str) -> bool {
    find_unescaped(text, CHECKBOX_OPEN).is_some()
        && find_unescaped(text, CHECKBOX_CHECKED_OPEN).is_none()
}

pub fn has_checkbox_checked(text: &str) -> bool {
    find_unescaped(text, CHECKBOX_CHECKED_OPEN).is_some()
}

pub fn extract_checkbox(text: &str) -> Option<String> {
    extract_after(text, CHECKBOX_OPEN, CHECKBOX_OPEN.len(), CHECKBOX_CLOSE).map(|s| s.to_owned())
}

pub fn extract_checkbox_checked(text: &str) -> Option<String> {
    extract_after(
        text,
        CHECKBOX_CHECKED_OPEN,
        CHECKBOX_CHECKED_OPEN.len(),
        CHECKBOX_CLOSE,
    )
    .map(|s| s.to_owned())
}

pub fn format_checkbox(content: &str) -> String {
    format!("{CHECKBOX_OPEN}{content}")
}

pub fn format_checkbox_checked(content: &str) -> String {
    format!("{CHECKBOX_CHECKED_OPEN}{content}")
}

// ---------------------------------------------------------------------------
// <link>...</link>
// ---------------------------------------------------------------------------

pub fn has_link(text: &str) -> bool {
    find_unescaped(text, LINK_OPEN).is_some() && text.contains(LINK_CLOSE)
}

pub fn extract_link(text: &str) -> Option<String> {
    extract_between(text, LINK_OPEN, LINK_OPEN.len(), LINK_CLOSE).map(|s| s.to_owned())
}

// ---------------------------------------------------------------------------
// <image>...</image>
// ---------------------------------------------------------------------------

pub fn has_image(text: &str) -> bool {
    find_unescaped(text, IMAGE_OPEN).is_some() && text.contains(IMAGE_CLOSE)
}

pub fn extract_image(text: &str) -> Option<String> {
    extract_between(text, IMAGE_OPEN, IMAGE_OPEN.len(), IMAGE_CLOSE).map(|s| s.to_owned())
}

// ---------------------------------------------------------------------------
// <id>...</id>
// ---------------------------------------------------------------------------

/// Returns true if `text` contains `<id>...</id>` (HTML element id metadata).
pub fn has_id(text: &str) -> bool {
    find_unescaped(text, ID_OPEN).is_some() && text.contains(ID_CLOSE)
}

/// Extracts the id value between `<id>` and `</id>`.
pub fn extract_id(text: &str) -> Option<String> {
    extract_between(text, ID_OPEN, ID_OPEN.len(), ID_CLOSE).map(|s| s.to_owned())
}

/// Wraps `id` in `<id>...</id>`.
pub fn format_id(id: &str) -> String {
    format!("{ID_OPEN}{id}{ID_CLOSE}")
}

// ---------------------------------------------------------------------------
// <meta> — the row of a list that is about the list itself
// ---------------------------------------------------------------------------

/// Whether a row is the meta of its list: what holds the list's hash, its sync state or
/// its settings. The app hides it until the user asks for it with `m`.
///
/// Only at the very start of a row, which is where [`format_meta`] puts it, so that no
/// text inside a field is ever taken for one.
pub fn has_meta(text: &str) -> bool {
    text.starts_with(META_TAG)
}

/// The row that is the meta of its list, called `label`. [`strip_display`] gives `label`
/// back.
pub fn format_meta(label: &str) -> String {
    format!("{META_TAG}{label}")
}

// ---------------------------------------------------------------------------
// <src=N> / <srcins=N> — editor source-line annotations (internal to editor provider)
// ---------------------------------------------------------------------------

/// Encode source line index as a `<src=N>` tag prefix.
pub fn format_src(n: usize) -> String {
    format!("{SRC_PREFIX}{n}>")
}

/// Encode a line-insert position as a `<srcins=N>` tag prefix.
pub fn format_src_insert(n: usize) -> String {
    format!("{SRCINS_PREFIX}{n}>")
}

/// If `text` starts with `<src=N>`, return `(N, &text_after_tag)`.
pub fn extract_src(text: &str) -> Option<(usize, &str)> {
    let rest = text.strip_prefix(SRC_PREFIX)?;
    let close = rest.find(TAG_CLOSE_CHAR)?;
    let n: usize = rest[..close].parse().ok()?;
    Some((n, &rest[close + 1..]))
}

/// If `text` contains `<srcins=N>` anywhere, return `N`.
pub fn extract_src_insert(text: &str) -> Option<usize> {
    let pos = text.find(SRCINS_PREFIX)?;
    let rest = &text[pos + SRCINS_PREFIX.len()..];
    let close = rest.find(TAG_CLOSE_CHAR)?;
    rest[..close].parse().ok()
}

/// True if `text` contains a `<src=N>` or `<srcins=N>` tag.
pub fn has_src(text: &str) -> bool {
    text.contains(SRC_PREFIX) || text.contains(SRCINS_PREFIX)
}

// ---------------------------------------------------------------------------
// <dir> / <file> — editor directory-view entry markers
// ---------------------------------------------------------------------------

/// True if `text` contains a `<dir>` marker (editor-emitted directory entry).
pub fn has_dir(text: &str) -> bool {
    text.contains(DIR_TAG)
}

/// True if `text` contains a `<file>` marker (editor-emitted file entry).
pub fn has_file(text: &str) -> bool {
    text.contains(FILE_TAG)
}

// ---------------------------------------------------------------------------
// <many-opt></many-opt> / <one-opt></one-opt> prefixes
// ---------------------------------------------------------------------------

pub fn has_many_opt(text: &str) -> bool {
    text.starts_with(MANY_OPT_TAG)
}

pub fn has_one_opt(text: &str) -> bool {
    text.starts_with(ONE_OPT_TAG)
}

pub fn strip_many_opt(text: &str) -> &str {
    text.strip_prefix(MANY_OPT_TAG).unwrap_or(text)
}

pub fn strip_one_opt(text: &str) -> &str {
    text.strip_prefix(ONE_OPT_TAG).unwrap_or(text)
}

pub fn format_many_opt(key: &str) -> String {
    format!("{MANY_OPT_TAG}{key}")
}

pub fn format_one_opt(key: &str) -> String {
    format!("{ONE_OPT_TAG}{key}")
}

// ---------------------------------------------------------------------------
// <button>function_name</button>Display Text
// ---------------------------------------------------------------------------

pub fn has_button(text: &str) -> bool {
    find_unescaped(text, BUTTON_OPEN).is_some() && text.contains(BUTTON_CLOSE)
}

pub fn extract_button_function_name(text: &str) -> Option<String> {
    extract_between(text, BUTTON_OPEN, BUTTON_OPEN.len(), BUTTON_CLOSE).map(|s| s.to_owned())
}

pub fn extract_button_display_text(text: &str) -> Option<String> {
    let close_pos = text.find(BUTTON_CLOSE)?;
    Some(text[close_pos + BUTTON_CLOSE.len()..].to_owned())
}

// ---------------------------------------------------------------------------
// strip_display — remove all tags for plain text rendering, unescape \< \>
// ---------------------------------------------------------------------------

/// Strip all recognized tags from `text` and unescape `\<`/`\>`.
///
/// Mirrors `providerTagStripDisplay` in `tags.c`.
pub fn strip_display(text: &str) -> String {
    // Here and not below, which reads what is left of a row again after each tag: a
    // field holding the word `<meta>` is not a meta row.
    let text = text.strip_prefix(META_TAG).unwrap_or(text);
    unescape(&strip_keeping_escapes(text))
}

/// The tags gone, the escapes kept. Unescaping only once, at the very end, is what stops
/// text that merely looks like a tag being read as one on the next pass.
fn strip_keeping_escapes(text: &str) -> String {
    // 1. Strip opt-tag prefixes recursively
    if has_one_opt(text) {
        return strip_keeping_escapes(strip_one_opt(text));
    }
    if has_many_opt(text) {
        return strip_keeping_escapes(strip_many_opt(text));
    }

    // 2. Button: keep text before <button> + display text after </button>,
    //    then recurse to strip any remaining tags (e.g. <input>) in the display text.
    if let Some(btn_open) = find_unescaped(text, BUTTON_OPEN) {
        let before = &text[..btn_open];
        if let Some(btn_close) = text[btn_open..].find(BUTTON_CLOSE) {
            let display_start = btn_open + btn_close + BUTTON_CLOSE.len();
            let result = format!("{}{}", before, &text[display_start..]);
            return strip_keeping_escapes(&result);
        }
        // Fallback: extract display text
        return extract_button_display_text(text)
            .map(|s| strip_keeping_escapes(&s))
            .unwrap_or_else(|| text.to_owned());
    }

    // 3. <src=N> / <srcins=N>: editor internal tags — strip the tag and recurse.
    for prefix in &[SRC_PREFIX, SRCINS_PREFIX] {
        if let Some(pos) = text.find(prefix)
            && let Some(close) = text[pos + prefix.len()..].find(TAG_CLOSE_CHAR)
        {
            let num_part = &text[pos + prefix.len()..pos + prefix.len() + close];
            if num_part.chars().all(|c| c.is_ascii_digit()) {
                let before = &text[..pos];
                let after = &text[pos + prefix.len() + close + 1..];
                let result = format!("{before}{after}");
                return strip_keeping_escapes(&result);
            }
        }
    }

    // 3b. <dir> / <file>: editor directory-view markers — strip and recurse.
    for marker in &[DIR_TAG, FILE_TAG] {
        if let Some(pos) = text.find(marker) {
            let before = &text[..pos];
            let after = &text[pos + marker.len()..];
            let result = format!("{before}{after}");
            return strip_keeping_escapes(&result);
        }
    }

    // 4. <id>...</id>: metadata tag — strip the tag AND its content (id is not display text)
    if let Some(open_pos) = find_unescaped(text, ID_OPEN) {
        let before = &text[..open_pos];
        let after_open = &text[open_pos + ID_OPEN.len()..];
        let after = after_open
            .find(ID_CLOSE)
            .map(|p| &after_open[p + ID_CLOSE.len()..])
            .unwrap_or("");
        let result = format!("{before}{after}");
        return strip_keeping_escapes(&result);
    }

    // 5. Find the first recognized tag pair and strip it
    let candidates: &[(&str, usize, &str)] = &[
        (INPUT_OPEN, INPUT_OPEN.len(), INPUT_CLOSE),
        (PASSWORD_OPEN, PASSWORD_OPEN.len(), PASSWORD_CLOSE),
        (RADIO_OPEN, RADIO_OPEN.len(), RADIO_CLOSE),
        (CHECKED_OPEN, CHECKED_OPEN.len(), CHECKED_CLOSE),
        (
            CHECKBOX_CHECKED_OPEN,
            CHECKBOX_CHECKED_OPEN.len(),
            CHECKBOX_CLOSE,
        ),
        (CHECKBOX_OPEN, CHECKBOX_OPEN.len(), CHECKBOX_CLOSE),
        (LINK_OPEN, LINK_OPEN.len(), LINK_CLOSE),
        (IMAGE_OPEN, IMAGE_OPEN.len(), IMAGE_CLOSE),
    ];

    for &(open, open_len, close) in candidates {
        if let Some(open_pos) = find_unescaped(text, open) {
            let content_start = open_pos + open_len;
            let before = &text[..open_pos];
            let after_tags_content = &text[content_start..];
            let (content, after) = if let Some(close_pos) = after_tags_content.find(close) {
                (
                    &after_tags_content[..close_pos],
                    &after_tags_content[close_pos + close.len()..],
                )
            } else {
                (after_tags_content, "")
            };
            let result = format!("{before}{content}{after}");
            // Recurse so nested / sibling tag pairs are all stripped — e.g. a
            // `+iR` key `<radio>prompt<input>v</input></radio>` needs both the
            // <radio> and <input> pairs removed, not just the first found.
            return strip_keeping_escapes(&result);
        }
    }

    text.to_owned()
}

/// Remove every `<...>` tag token from `text`, leaving plain display text.
///
/// Unlike [`strip_display`], this also drops *unmatched* tokens — a lone
/// `</radio>` or `<radio>` with no partner — which makes it suitable for
/// rendering a prefix/suffix slice that was split out of the middle of a
/// tagged key (e.g. the `+iR` input slot, whose prefix carries a dangling
/// `<radio>` and whose suffix carries a dangling `</radio>`). It does NOT
/// interpret `<button>`/`<id>` semantics, so only use it on markup-only
/// slices, never on a full element key.
pub fn strip_tags(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(lt) = rest.find('<') {
        out.push_str(&rest[..lt]);
        match rest[lt..].find('>') {
            Some(gt) => rest = &rest[lt + gt + 1..],
            None => {
                rest = &rest[lt..];
                break;
            }
        }
    }
    out.push_str(rest);
    out
}

// ---------------------------------------------------------------------------
// Tests — port of tests/lib_provider/test_provider_tags.c (93 tests)
// ---------------------------------------------------------------------------

// ---------------------------------------------------------------------------
// Targets: the images, links and buttons in one row
// ---------------------------------------------------------------------------

/// What kind of thing a [`Target`] is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum TargetKind {
    Link,
    Image,
    Button,
    /// `<video>`, which only exists in markup: see [`crate::markup::targets`].
    Video,
}

/// One image, link or button in a row, which in element mode can stop on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Target {
    pub kind: TargetKind,
    /// The URL, the image's or video's path, or the button's function name.
    pub value: String,
    /// What to call it aloud: a link's or image's text before it, a button's own.
    pub name: String,
    /// Where it is in `strip_display(text)`, in characters.
    pub display_span: std::ops::Range<usize>,
}

/// How many of each kind of [`Target`] a row holds.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct TargetCounts {
    pub links: usize,
    pub images: usize,
    pub buttons: usize,
    pub videos: usize,
}

impl TargetCounts {
    pub fn total(&self) -> usize {
        self.links + self.images + self.buttons + self.videos
    }
}

/// The next target's opening tag in `text`, as (byte offset, kind).
fn next_target_tag(text: &str) -> Option<(usize, TargetKind)> {
    [
        (LINK_OPEN, TargetKind::Link),
        (IMAGE_OPEN, TargetKind::Image),
        (BUTTON_OPEN, TargetKind::Button),
    ]
    .into_iter()
    .filter_map(|(open, kind)| find_unescaped(text, open).map(|at| (at, kind)))
    .min_by_key(|&(at, _)| at)
}

fn target_tags(kind: TargetKind) -> (&'static str, &'static str) {
    match kind {
        TargetKind::Link => (LINK_OPEN, LINK_CLOSE),
        TargetKind::Image => (IMAGE_OPEN, IMAGE_CLOSE),
        TargetKind::Button => (BUTTON_OPEN, BUTTON_CLOSE),
        TargetKind::Video => unreachable!("next_target_tag never finds a video"),
    }
}

/// What one stretch of a row, cut between two targets, shows. A wrapping tag can
/// open in one stretch and close in another, and on its own that closing tag would
/// read as text, because [`strip_display`] only removes tags it finds both ends of.
fn stretch_display(stretch: &str) -> String {
    let mut text = stretch.to_owned();
    for (opens, close) in [
        (&[CHECKBOX_OPEN, CHECKBOX_CHECKED_OPEN][..], CHECKBOX_CLOSE),
        (&[RADIO_OPEN][..], RADIO_CLOSE),
        (&[CHECKED_OPEN][..], CHECKED_CLOSE),
        (&[INPUT_OPEN][..], INPUT_CLOSE),
        (&[PASSWORD_OPEN][..], PASSWORD_CLOSE),
    ] {
        let opened = opens
            .iter()
            .any(|open| find_unescaped(&text, open).is_some());
        if !opened {
            while let Some(at) = find_unescaped(&text, close) {
                text.replace_range(at..at + close.len(), "");
            }
        }
    }
    strip_display(&text)
}

/// Count a row's targets without working out where they are. Cheap enough to ask
/// about the focused row every frame, however long the row is.
pub fn target_counts(text: &str) -> TargetCounts {
    let mut counts = TargetCounts::default();
    let mut rest = text;
    while let Some((at, kind)) = next_target_tag(rest) {
        let (open, close) = target_tags(kind);
        let after_open = &rest[at + open.len()..];
        let Some(end) = after_open.find(close) else {
            break;
        };
        match kind {
            TargetKind::Link => counts.links += 1,
            TargetKind::Image => counts.images += 1,
            TargetKind::Button => counts.buttons += 1,
            TargetKind::Video => counts.videos += 1,
        }
        rest = &after_open[end + close.len()..];
    }
    counts
}

/// Every image, link and button in a row, in reading order. A tag with no closing
/// tag ends the list.
///
/// The extractors above (`extract_link` and friends) read only the first of a kind.
/// Each stretch is measured with [`strip_display`], so the spans agree with what the
/// row shows, and only one stretch at a time, so a row of a thousand photos stays
/// linear.
pub fn targets(text: &str) -> Vec<Target> {
    let mut out = Vec::new();
    let mut rest = text;
    // Characters of the display text before `rest`.
    let mut shown = 0;
    while let Some((at, kind)) = next_target_tag(rest) {
        let (open, close) = target_tags(kind);
        let content_start = at + open.len();
        let Some(content_len) = rest[content_start..].find(close) else {
            break;
        };
        let value = &rest[content_start..content_start + content_len];
        let after_tag = content_start + content_len + close.len();

        let before = stretch_display(&rest[..at]);
        let leading = before.chars().take_while(|c| c.is_whitespace()).count();
        let text_before = before.trim();
        let text_start = shown + leading;
        shown += before.chars().count();

        match kind {
            TargetKind::Button => {
                // A button's label is the text after it, up to the next target.
                let tail = &rest[after_tag..];
                let label_end = next_target_tag(tail).map_or(tail.len(), |(next, _)| next);
                let label = stretch_display(&tail[..label_end]);
                let label_leading = label.chars().take_while(|c| c.is_whitespace()).count();
                let name = label.trim();
                let start = shown + label_leading;
                out.push(Target {
                    kind,
                    value: value.to_owned(),
                    name: if name.is_empty() { value } else { name }.to_owned(),
                    display_span: start..start + name.chars().count(),
                });
                shown += label.chars().count();
                rest = &tail[label_end..];
            }
            TargetKind::Video => unreachable!("next_target_tag never finds a video"),
            TargetKind::Link | TargetKind::Image => {
                let len = strip_display(&rest[at..after_tag]).chars().count();
                let (name, start) = match (kind, text_before.is_empty()) {
                    (TargetKind::Link, false) => (text_before.to_owned(), text_start),
                    (TargetKind::Link, true) => (value.to_owned(), shown),
                    (_, false) => (text_before.to_owned(), shown),
                    (_, true) => (
                        std::path::Path::new(value)
                            .file_name()
                            .map_or(value.into(), |n| n.to_string_lossy())
                            .into_owned(),
                        shown,
                    ),
                };
                out.push(Target {
                    kind,
                    value: value.to_owned(),
                    name,
                    display_span: start..shown + len,
                });
                shown += len;
                rest = &rest[after_tag..];
            }
        }
    }
    out
}

/// Escape `<` and `>` so the tag parser cannot see a tag in `text`. For anything a
/// user or the outside world wrote: a file name, a web page's text. It still reads
/// as what they wrote, because [`strip_display`] undoes this for display.
pub fn escape(text: &str) -> String {
    if !text.contains(['<', '>']) {
        return text.to_owned();
    }
    let mut out = String::with_capacity(text.len() + 8);
    for c in text.chars() {
        if matches!(c, '<' | '>') {
            out.push('\\');
        }
        out.push(c);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_meta_row_is_marked_at_its_start_and_reads_as_its_label() {
        let row = format_meta("meta");
        assert!(has_meta(&row));
        assert_eq!(strip_display(&row), "meta");
        assert_eq!(strip_display(&crate::markup::plain(&row)), "meta");
        assert!(has_meta(&crate::markup::plain(&row)));
    }

    #[test]
    fn what_a_user_wrote_is_never_a_meta_row() {
        for row in [
            "meta".to_owned(),
            format_input("<meta>x"),
            format!("{}<meta>x", format_src(3)),
            escape("<meta>x"),
        ] {
            assert!(!has_meta(&row), "{row}");
        }
        assert_eq!(strip_display(&format_input("<meta>x")), "<meta>x");
        assert_eq!(strip_display(&escape("<meta>x")), "<meta>x");
    }

    fn spans(text: &str) -> Vec<String> {
        let shown: Vec<char> = strip_display(text).chars().collect();
        targets(text)
            .iter()
            .map(|t| shown[t.display_span.clone()].iter().collect())
            .collect()
    }

    #[test]
    fn a_row_with_no_targets_has_none() {
        assert!(targets("plain <input>x</input>").is_empty());
        assert_eq!(target_counts("plain <input>x</input>").total(), 0);
    }

    #[test]
    fn every_link_in_a_row_is_found_in_order() {
        let text =
            "See Home <link>https://x.org/home</link> and About <link>https://x.org/about</link>";
        let found = targets(text);
        assert_eq!(found.len(), 2);
        assert_eq!(found[0].kind, TargetKind::Link);
        assert_eq!(found[0].value, "https://x.org/home");
        assert_eq!(found[0].name, "See Home");
        assert_eq!(found[1].value, "https://x.org/about");
        assert_eq!(found[1].name, "and About");
    }

    /// The highlight covers a link's text and its address, which is what shows.
    #[test]
    fn a_links_span_covers_its_text_and_address() {
        let text = "See Home <link>u1</link> and About <link>u2</link>";
        assert_eq!(strip_display(text), "See Home u1 and About u2");
        assert_eq!(spans(text), ["See Home u1", "and About u2"]);
    }

    #[test]
    fn a_link_with_no_text_is_called_by_its_address() {
        let found = targets("<link>https://x.org</link>");
        assert_eq!(found[0].name, "https://x.org");
        assert_eq!(spans("<link>https://x.org</link>"), ["https://x.org"]);
    }

    #[test]
    fn every_button_keeps_its_own_label() {
        let text = "<button>yes</button>Yes please <button>no</button>No thanks";
        let found = targets(text);
        assert_eq!(found.len(), 2);
        assert_eq!(
            (found[0].value.as_str(), found[0].name.as_str()),
            ("yes", "Yes please")
        );
        assert_eq!(
            (found[1].value.as_str(), found[1].name.as_str()),
            ("no", "No thanks")
        );
        assert_eq!(strip_display(text), "Yes please No thanks");
        assert_eq!(spans(text), ["Yes please", "No thanks"]);
    }

    /// A value that ends in a backslash is still that field. Every text line that ends
    /// in one, and the Windows drive row `C:\`, used to stop being editable.
    #[test]
    fn a_value_ending_in_a_backslash_is_still_its_tag() {
        let value = escape(r"C:\");
        let row = format_input(&value);
        assert!(has_input(&row));
        assert_eq!(strip_display(&row), r"C:\");
        assert_eq!(extract_input(&row).as_deref(), Some(r"C:\"));
        assert!(has_link(r"<link>u\</link>"));
        assert!(has_image(r"<image>u\</image>"));
        assert!(has_id(r"<id>u\</id>"));
        assert!(has_password(r"<password>u\</password>"));
        let button = r"<button>run\</button>label";
        assert!(has_button(button));
        assert_eq!(strip_display(button), "label");
    }

    /// Text that looks like a tag stays text. It used to be read on the second pass, on
    /// any row with a button or an id.
    #[test]
    fn escaped_text_is_never_read_as_a_tag_later() {
        for nasty in [
            "<input>y</input>",
            "<button>go</button>",
            "<id>x</id>",
            r"a\<b",
        ] {
            let text = escape(nasty);
            assert_eq!(strip_display(&format!("<button>f</button>{text}")), nasty);
            assert_eq!(strip_display(&format!("<id>x</id>{text}")), nasty);
            assert_eq!(strip_display(&format!("<input>{text}</input>")), nasty);
        }
    }

    #[test]
    fn unescape_undoes_escape() {
        for text in ["<b>x</b>", r"a\<b", r"C:\", "plain", r"\\"] {
            assert_eq!(unescape(&escape(text)), text);
        }
    }

    #[test]
    fn a_button_with_no_label_is_called_by_its_function() {
        assert_eq!(targets("<button>save</button>")[0].name, "save");
    }

    #[test]
    fn an_image_is_called_by_its_caption_or_its_file_name() {
        let found = targets("A cat <image>/p/cat.jpg</image><image>/p/dog.jpg</image>");
        assert_eq!(found[0].name, "A cat");
        assert_eq!(found[1].name, "dog.jpg");
        assert_eq!(found[1].value, "/p/dog.jpg");
    }

    /// The span of an image is its path alone, not the caption before it.
    #[test]
    fn an_images_span_is_its_path() {
        assert_eq!(spans("A cat <image>c.jpg</image>"), ["c.jpg"]);
    }

    #[test]
    fn different_kinds_come_in_reading_order() {
        let text = "<button>b</button>Go <image>a.jpg</image> x <link>u</link>";
        let kinds: Vec<TargetKind> = targets(text).iter().map(|t| t.kind).collect();
        assert_eq!(
            kinds,
            [TargetKind::Button, TargetKind::Image, TargetKind::Link]
        );
        assert_eq!(
            target_counts(text),
            TargetCounts {
                links: 1,
                images: 1,
                buttons: 1,
                videos: 0
            }
        );
    }

    /// Other tags in the row take up no room in what is shown, so spans must skip them.
    #[test]
    fn spans_agree_with_the_display_around_other_tags() {
        let text = "<checkbox>Pick <link>u1</link></checkbox> then <link>u2</link>";
        assert_eq!(strip_display(text), "Pick u1 then u2");
        assert_eq!(spans(text), ["Pick u1", "then u2"]);
    }

    /// Characters, not bytes.
    #[test]
    fn spans_count_characters() {
        assert_eq!(
            spans("café <link>u1</link> thé <link>u2</link>"),
            ["café u1", "thé u2"]
        );
    }

    #[test]
    fn an_escaped_tag_is_not_a_target() {
        let text = r"\<link\>u\</link\> and <link>real</link>";
        let found = targets(text);
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].value, "real");
        assert_eq!(target_counts(text).links, 1);
    }

    #[test]
    fn an_unclosed_tag_ends_the_list() {
        let text = "<link>a</link> <link>never closed";
        assert_eq!(targets(text).len(), 1);
        assert_eq!(target_counts(text).links, 1);
    }

    #[test]
    fn counting_agrees_with_listing() {
        for text in [
            "",
            "<image>a</image><image>b</image><image>c</image>",
            "<button>a</button>A<link>b</link>",
            "x <link>a</link> y <link>b</link> z",
        ] {
            let found = targets(text);
            let by = |k| found.iter().filter(|t| t.kind == k).count();
            assert_eq!(
                target_counts(text),
                TargetCounts {
                    links: by(TargetKind::Link),
                    images: by(TargetKind::Image),
                    buttons: by(TargetKind::Button),
                    videos: 0,
                },
                "{text}"
            );
        }
    }

    #[test]
    fn escape_makes_tags_inert_and_still_reads_the_same() {
        let raw = "<b>x</b> <button>go</button>Now <link>u</link>";
        let escaped = escape(raw);
        assert!(targets(&escaped).is_empty());
        assert!(!has_button(&escaped));
        assert_eq!(strip_display(&escaped), raw);
    }

    #[test]
    fn escape_leaves_plain_text_alone() {
        assert_eq!(escape("plain text"), "plain text");
    }

    // --- has_input ---

    #[test]
    fn test_has_input_true() {
        assert!(has_input("<input>hello</input>"));
    }

    #[test]
    fn test_has_input_false_no_tag() {
        assert!(!has_input("plain text"));
    }

    #[test]
    fn test_has_input_missing_close() {
        assert!(!has_input("<input>hello"));
    }

    #[test]
    fn test_has_input_escaped() {
        assert!(!has_input("\\<input>hello\\</input>"));
    }

    #[test]
    fn test_has_input_with_prefix_suffix() {
        assert!(has_input("prefix <input>val</input> suffix"));
    }

    // --- extract_input ---

    #[test]
    fn test_extract_input_basic() {
        assert_eq!(
            extract_input("<input>hello</input>"),
            Some("hello".to_owned())
        );
    }

    #[test]
    fn test_extract_input_empty() {
        assert_eq!(extract_input("<input></input>"), Some("".to_owned()));
    }

    #[test]
    fn test_extract_input_with_prefix_suffix() {
        assert_eq!(
            extract_input("Label: <input>value</input> (hint)"),
            Some("value".to_owned())
        );
    }

    #[test]
    fn test_extract_input_none_no_tag() {
        assert_eq!(extract_input("no tag"), None);
    }

    // --- format_input ---

    #[test]
    fn test_format_input() {
        assert_eq!(format_input("hello"), "<input>hello</input>");
    }

    #[test]
    fn test_format_input_empty() {
        assert_eq!(format_input(""), "<input></input>");
    }

    // --- password ---

    #[test]
    fn test_has_password_true() {
        assert!(has_password("<password>secret</password>"));
    }

    #[test]
    fn test_has_password_false_no_tag() {
        assert!(!has_password("plain"));
        assert!(!has_password("<input>secret</input>"));
    }

    #[test]
    fn test_extract_password_basic() {
        assert_eq!(
            extract_password("<password>secret</password>").as_deref(),
            Some("secret")
        );
    }

    #[test]
    fn test_extract_password_with_prefix_suffix() {
        assert_eq!(
            extract_password("API key: <password>abc123</password> (hint)").as_deref(),
            Some("abc123")
        );
    }

    #[test]
    fn test_format_password() {
        assert_eq!(format_password("secret"), "<password>secret</password>");
    }

    #[test]
    fn test_strip_display_password_returns_value() {
        // strip_display is NOT where masking happens — it returns the real value
        // so the editable buffer round-trips.
        assert_eq!(strip_display("<password>secret</password>"), "secret");
        assert_eq!(
            strip_display("API key: <password>abc</password>"),
            "API key: abc"
        );
    }

    #[test]
    fn test_mask_password_length() {
        assert_eq!(mask_password("secret"), "******");
        assert_eq!(mask_password(""), "");
        // one asterisk per character, counting Unicode scalar values
        assert_eq!(mask_password("café"), "****");
    }

    // --- radio ---

    #[test]
    fn test_has_radio_true() {
        assert!(has_radio("<radio>pick a color"));
    }

    #[test]
    fn test_has_radio_false() {
        assert!(!has_radio("plain"));
    }

    #[test]
    fn test_extract_radio_with_close() {
        assert_eq!(
            extract_radio("<radio>color</radio>"),
            Some("color".to_owned())
        );
    }

    #[test]
    fn test_extract_radio_no_close() {
        assert_eq!(extract_radio("<radio>color"), Some("color".to_owned()));
    }

    // --- checked ---

    #[test]
    fn test_has_checked_true() {
        assert!(has_checked("<checked>blue"));
    }

    #[test]
    fn test_has_checked_false() {
        assert!(!has_checked("blue"));
    }

    #[test]
    fn test_extract_checked() {
        assert_eq!(extract_checked("<checked>blue"), Some("blue".to_owned()));
    }

    #[test]
    fn test_format_checked() {
        assert_eq!(format_checked("blue"), "<checked>blue");
    }

    // --- checkbox ---

    #[test]
    fn test_has_checkbox_true() {
        assert!(has_checkbox("<checkbox>label"));
    }

    #[test]
    fn test_has_checkbox_false_for_checked() {
        assert!(!has_checkbox("<checkbox checked>label"));
    }

    #[test]
    fn test_has_checkbox_checked_true() {
        assert!(has_checkbox_checked("<checkbox checked>label"));
    }

    #[test]
    fn test_has_checkbox_checked_false() {
        assert!(!has_checkbox_checked("<checkbox>label"));
    }

    #[test]
    fn test_extract_checkbox_with_close() {
        assert_eq!(
            extract_checkbox("<checkbox>my label</checkbox>"),
            Some("my label".to_owned())
        );
    }

    #[test]
    fn test_extract_checkbox_no_close() {
        assert_eq!(
            extract_checkbox("<checkbox>my label"),
            Some("my label".to_owned())
        );
    }

    #[test]
    fn test_extract_checkbox_checked() {
        assert_eq!(
            extract_checkbox_checked("<checkbox checked>my label"),
            Some("my label".to_owned())
        );
    }

    #[test]
    fn test_format_checkbox() {
        assert_eq!(format_checkbox("label"), "<checkbox>label");
    }

    #[test]
    fn test_format_checkbox_checked() {
        assert_eq!(format_checkbox_checked("label"), "<checkbox checked>label");
    }

    // --- link ---

    #[test]
    fn test_has_link_true() {
        assert!(has_link("<link>/path/to/file.json</link>"));
    }

    #[test]
    fn test_has_link_false() {
        assert!(!has_link("no link"));
    }

    #[test]
    fn test_extract_link() {
        assert_eq!(
            extract_link("<link>/path/to/file.json</link>"),
            Some("/path/to/file.json".to_owned())
        );
    }

    #[test]
    fn test_extract_link_with_prefix() {
        assert_eq!(
            extract_link("See: <link>https://example.com</link>"),
            Some("https://example.com".to_owned())
        );
    }

    // --- image ---

    #[test]
    fn test_has_image_true() {
        assert!(has_image("<image>/path/to/img.jpg</image>"));
    }

    #[test]
    fn test_has_image_false() {
        assert!(!has_image("no image"));
    }

    #[test]
    fn test_extract_image() {
        assert_eq!(
            extract_image("<image>/img.png</image>"),
            Some("/img.png".to_owned())
        );
    }

    // --- many-opt / one-opt ---

    #[test]
    fn test_has_many_opt_true() {
        assert!(has_many_opt("<many-opt></many-opt>key"));
    }

    #[test]
    fn test_has_many_opt_false() {
        assert!(!has_many_opt("key"));
    }

    #[test]
    fn test_has_one_opt_true() {
        assert!(has_one_opt("<one-opt></one-opt>key"));
    }

    #[test]
    fn test_strip_many_opt() {
        assert_eq!(strip_many_opt("<many-opt></many-opt>rest"), "rest");
    }

    #[test]
    fn test_strip_one_opt() {
        assert_eq!(strip_one_opt("<one-opt></one-opt>rest"), "rest");
    }

    #[test]
    fn test_strip_opt_no_tag() {
        assert_eq!(strip_one_opt("no tag"), "no tag");
    }

    #[test]
    fn test_format_many_opt() {
        assert_eq!(format_many_opt("key"), "<many-opt></many-opt>key");
    }

    #[test]
    fn test_format_one_opt() {
        assert_eq!(format_one_opt("key"), "<one-opt></one-opt>key");
    }

    // --- button ---

    #[test]
    fn test_has_button_true() {
        assert!(has_button("<button>fn_name</button>Display"));
    }

    #[test]
    fn test_has_button_false() {
        assert!(!has_button("no button"));
    }

    #[test]
    fn test_extract_button_function_name() {
        assert_eq!(
            extract_button_function_name("<button>myFunction</button>Click me"),
            Some("myFunction".to_owned())
        );
    }

    #[test]
    fn test_extract_button_display_text() {
        assert_eq!(
            extract_button_display_text("<button>fn</button>Click me"),
            Some("Click me".to_owned())
        );
    }

    #[test]
    fn test_extract_button_display_empty() {
        assert_eq!(
            extract_button_display_text("<button>fn</button>"),
            Some("".to_owned())
        );
    }

    // --- strip_display ---

    #[test]
    fn test_strip_display_plain() {
        assert_eq!(strip_display("plain text"), "plain text");
    }

    #[test]
    fn test_strip_display_input() {
        assert_eq!(strip_display("<input>hello</input>"), "hello");
    }

    #[test]
    fn test_strip_display_input_with_prefix_suffix() {
        assert_eq!(
            strip_display("Label: <input>val</input> (hint)"),
            "Label: val (hint)"
        );
    }

    #[test]
    fn test_strip_display_radio() {
        assert_eq!(strip_display("<radio>pick a color</radio>"), "pick a color");
    }

    #[test]
    fn test_strip_display_checked() {
        assert_eq!(strip_display("<checked>blue</checked>"), "blue");
    }

    #[test]
    fn test_strip_display_checkbox() {
        assert_eq!(strip_display("<checkbox>label</checkbox>"), "label");
    }

    #[test]
    fn test_strip_display_checkbox_checked() {
        assert_eq!(strip_display("<checkbox checked>label</checkbox>"), "label");
    }

    #[test]
    fn test_strip_display_link() {
        assert_eq!(
            strip_display("<link>https://example.com</link>"),
            "https://example.com"
        );
    }

    #[test]
    fn test_strip_display_image() {
        assert_eq!(strip_display("<image>/img.jpg</image>"), "/img.jpg");
    }

    #[test]
    fn test_strip_display_button() {
        assert_eq!(strip_display("<button>fn</button>Click me"), "Click me");
    }

    #[test]
    fn test_strip_display_button_with_prefix() {
        assert_eq!(
            strip_display("Add: <button>fn</button>Click me"),
            "Add: Click me"
        );
    }

    #[test]
    fn test_strip_display_button_with_input_in_display() {
        // Button display text itself contains <input> tags — should be stripped recursively.
        // Mirrors the sales demo case: one-opt key like "max pressure: <input>100</input> Pa"
        assert_eq!(
            strip_display(
                "<button>one-opt:max pressure: <input>100</input> Pa</button>max pressure: <input>100</input> Pa"
            ),
            "max pressure: 100 Pa"
        );
    }

    #[test]
    fn test_strip_display_button_with_radio_in_display() {
        // Button display text contains <radio> tag — should be stripped recursively.
        assert_eq!(
            strip_display("<button>one-opt:<radio>paint</button><radio>paint"),
            "paint"
        );
    }

    #[test]
    fn test_strip_display_one_opt() {
        assert_eq!(strip_display("<one-opt></one-opt>value"), "value");
    }

    #[test]
    fn test_strip_display_many_opt() {
        assert_eq!(strip_display("<many-opt></many-opt>value"), "value");
    }

    #[test]
    fn test_strip_display_unescape() {
        assert_eq!(
            strip_display("text with \\<brackets\\>"),
            "text with <brackets>"
        );
    }

    #[test]
    fn test_strip_display_escaped_tag_not_stripped() {
        // \<input> is escaped — should not be treated as a tag
        let result = strip_display("\\<input>text\\</input>");
        assert_eq!(result, "<input>text</input>");
    }

    // --- escape handling in has_* ---

    #[test]
    fn test_escaped_input_not_recognized() {
        assert!(!has_input("\\<input>hello\\</input>"));
    }

    #[test]
    fn test_escaped_link_not_recognized() {
        assert!(!has_link("\\<link>url\\</link>"));
    }

    // --- empty / null-equivalent edge cases ---

    #[test]
    fn test_has_input_empty() {
        assert!(!has_input(""));
    }

    #[test]
    fn test_strip_display_empty() {
        assert_eq!(strip_display(""), "");
    }

    #[test]
    fn test_has_radio_empty() {
        assert!(!has_radio(""));
    }

    #[test]
    fn test_extract_radio_empty() {
        assert_eq!(extract_radio(""), None);
    }

    #[test]
    fn test_has_checked_empty() {
        assert!(!has_checked(""));
    }

    #[test]
    fn test_extract_checked_with_close() {
        assert_eq!(
            extract_checked("<checked>dark</checked>"),
            Some("dark".to_owned())
        );
    }

    #[test]
    fn test_extract_checked_empty() {
        assert_eq!(extract_checked(""), None);
    }

    #[test]
    fn test_has_checkbox_empty() {
        assert!(!has_checkbox(""));
    }

    #[test]
    fn test_has_checkbox_checked_empty() {
        assert!(!has_checkbox_checked(""));
    }

    #[test]
    fn test_has_link_empty() {
        assert!(!has_link(""));
    }

    #[test]
    fn test_extract_link_no_tags() {
        assert_eq!(extract_link("no tags"), None);
    }

    #[test]
    fn test_has_image_empty() {
        assert!(!has_image(""));
    }

    #[test]
    fn test_extract_image_no_tags() {
        assert_eq!(extract_image("no image tags"), None);
    }

    #[test]
    fn test_has_many_opt_empty() {
        assert!(!has_many_opt(""));
    }

    #[test]
    fn test_has_one_opt_false() {
        assert!(!has_one_opt("no tag"));
    }

    #[test]
    fn test_has_one_opt_empty() {
        assert!(!has_one_opt(""));
    }

    #[test]
    fn test_strip_one_opt_empty() {
        assert_eq!(strip_one_opt(""), "");
    }

    #[test]
    fn test_strip_many_opt_no_tag() {
        assert_eq!(strip_many_opt("no tag"), "no tag");
    }

    #[test]
    fn test_strip_many_opt_empty() {
        assert_eq!(strip_many_opt(""), "");
    }

    #[test]
    fn test_extract_button_function_name_no_tag() {
        assert_eq!(extract_button_function_name("no button"), None);
    }

    #[test]
    fn test_extract_button_display_text_no_tag() {
        assert_eq!(extract_button_display_text("no button"), None);
    }

    // --- opt + nested tag combinations ---

    #[test]
    fn test_strip_display_one_opt_and_input() {
        assert_eq!(
            strip_display("<one-opt></one-opt><input>value</input>"),
            "value"
        );
    }

    #[test]
    fn test_strip_display_many_opt_and_checkbox() {
        assert_eq!(
            strip_display("<many-opt></many-opt><checkbox>task</checkbox>"),
            "task"
        );
    }

    // --- escape handling for remaining tag types ---

    #[test]
    fn test_escaped_radio_not_recognized() {
        assert!(!has_radio("\\<radio>group"));
    }

    #[test]
    fn test_escaped_checked_not_recognized() {
        assert!(!has_checked("\\<checked>option"));
    }

    #[test]
    fn test_escaped_checkbox_not_recognized() {
        assert!(!has_checkbox("\\<checkbox>label"));
    }

    #[test]
    fn test_escaped_checkbox_checked_not_recognized() {
        assert!(!has_checkbox_checked("\\<checkbox checked>label"));
    }

    #[test]
    fn test_escaped_image_not_recognized() {
        assert!(!has_image("\\<image>pic.jpg\\</image>"));
    }

    #[test]
    fn test_escaped_button_not_recognized() {
        assert!(!has_button("\\<button>fn\\</button>text"));
    }

    // --- <src=N> / <srcins=N> ---

    #[test]
    fn test_format_src() {
        assert_eq!(format_src(42), "<src=42>");
        assert_eq!(format_src(0), "<src=0>");
    }

    #[test]
    fn test_format_src_insert() {
        assert_eq!(format_src_insert(7), "<srcins=7>");
    }

    #[test]
    fn test_extract_src_basic() {
        assert_eq!(extract_src("<src=42>content"), Some((42, "content")));
    }

    #[test]
    fn test_extract_src_zero() {
        assert_eq!(extract_src("<src=0>hello"), Some((0, "hello")));
    }

    #[test]
    fn test_extract_src_empty_rest() {
        assert_eq!(extract_src("<src=5>"), Some((5, "")));
    }

    #[test]
    fn test_extract_src_no_tag() {
        assert_eq!(extract_src("plain text"), None);
    }

    #[test]
    fn test_extract_src_wrong_prefix() {
        assert_eq!(extract_src("<srcins=3>"), None);
    }

    #[test]
    fn test_extract_src_insert_basic() {
        assert_eq!(extract_src_insert("<srcins=42>"), Some(42));
    }

    #[test]
    fn test_extract_src_insert_inside_input() {
        assert_eq!(extract_src_insert("<srcins=7>"), Some(7));
    }

    #[test]
    fn test_extract_src_insert_no_tag() {
        assert_eq!(extract_src_insert("<src=3>content"), None);
    }

    #[test]
    fn test_has_src_with_src_tag() {
        assert!(has_src("<src=42>content"));
    }

    #[test]
    fn test_has_src_with_srcins_tag() {
        assert!(has_src("<srcins=0>"));
    }

    #[test]
    fn test_has_src_plain() {
        assert!(!has_src("plain text"));
    }

    #[test]
    fn test_strip_display_src_tag() {
        assert_eq!(strip_display("<src=42>line text"), "line text");
    }

    #[test]
    fn test_strip_display_srcins_tag() {
        assert_eq!(strip_display("<srcins=5>"), "");
    }

    #[test]
    fn test_strip_display_input_with_src_inside() {
        assert_eq!(
            strip_display("<input><src=42>line text</input>"),
            "line text"
        );
    }

    #[test]
    fn test_strip_display_input_with_srcins_inside() {
        assert_eq!(strip_display("<input><srcins=42></input>"), "");
    }

    // --- <dir> / <file> tags ---

    #[test]
    fn test_has_dir_true() {
        assert!(has_dir("<dir><input>folder</input>"));
    }

    #[test]
    fn test_has_dir_false() {
        assert!(!has_dir("<file><input>thing</input>"));
    }

    #[test]
    fn test_has_file_true() {
        assert!(has_file("<file><input>thing</input>"));
    }

    #[test]
    fn test_has_file_false() {
        assert!(!has_file("<dir><input>folder</input>"));
    }

    #[test]
    fn test_strip_display_strips_dir_tag() {
        assert_eq!(strip_display("<dir><input>folder</input>"), "folder");
    }

    #[test]
    fn test_strip_display_strips_file_tag() {
        assert_eq!(strip_display("<file><input>thing</input>"), "thing");
    }

    #[test]
    fn test_strip_display_unescapes_checkbox() {
        assert_eq!(strip_display("\\<checkbox>label"), "<checkbox>label");
    }

    #[test]
    fn test_strip_display_unescapes_mixed() {
        // Real input tag + escaped angle brackets in surrounding text
        assert_eq!(
            strip_display("prefix \\<b\\> <input>editable</input> suffix"),
            "prefix <b> editable suffix"
        );
    }

    // --- <id> tag ---

    #[test]
    fn test_has_id_true() {
        assert!(has_id("<id>section-1</id>Heading"));
    }

    #[test]
    fn test_has_id_false_no_tag() {
        assert!(!has_id("plain text"));
    }

    #[test]
    fn test_has_id_false_missing_close() {
        assert!(!has_id("<id>unclosed"));
    }

    #[test]
    fn test_extract_id() {
        assert_eq!(
            extract_id("<id>page-main-content</id>Main"),
            Some("page-main-content".to_owned())
        );
    }

    #[test]
    fn test_extract_id_no_tags() {
        assert_eq!(extract_id("no id here"), None);
    }

    #[test]
    fn test_format_id() {
        assert_eq!(format_id("section"), "<id>section</id>");
    }

    #[test]
    fn test_strip_display_id_strips_tag_and_content() {
        // <id> content is metadata, not display text — must be stripped entirely
        assert_eq!(
            strip_display("<id>page-main-content</id>Main heading"),
            "Main heading"
        );
    }

    #[test]
    fn test_strip_display_id_with_link() {
        // id tag stripped, then link tag processed normally
        assert_eq!(
            strip_display("<id>foo</id>text <link>#foo</link>"),
            "text #foo"
        );
    }

    #[test]
    fn test_strip_display_id_empty_content() {
        assert_eq!(strip_display("<id></id>visible"), "visible");
    }

    #[test]
    fn test_escaped_id_not_recognized() {
        assert!(!has_id("\\<id>section\\</id>"));
    }

    #[test]
    fn test_strip_display_strips_nested_radio_and_input() {
        // `+iR` key: <radio> wrapping an <input>. Both pairs must be removed.
        assert_eq!(
            strip_display("<radio>nico@host:~$ <input></input></radio>"),
            "nico@host:~$ ",
        );
        assert_eq!(
            strip_display("<radio>p <input>ls -la</input></radio>"),
            "p ls -la",
        );
    }

    #[test]
    fn test_strip_tags_removes_all_tokens_including_unmatched() {
        assert_eq!(strip_tags("<radio>nico@host:~$ "), "nico@host:~$ ");
        assert_eq!(strip_tags("</radio>"), "");
        assert_eq!(strip_tags("a<input>b</input>c"), "abc");
        assert_eq!(strip_tags("plain text"), "plain text");
    }
}
