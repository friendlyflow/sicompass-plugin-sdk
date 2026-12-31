use crate::dashboard::{
    DashboardFrame, DashboardKey, DashboardKind, DashboardMouse, DashboardPalette, DashboardRequest,
};
use crate::ffon::FfonElement;
use crate::timeline::TimelineEntry;
use std::path::Path;

// ---------------------------------------------------------------------------
// Supporting types
// ---------------------------------------------------------------------------

/// An item in a command's selection list (e.g. applications for "open with").
#[derive(Debug, Clone, PartialEq)]
pub struct ListItem {
    pub label: String,
    pub data: String,
}

/// What the user can pick from while writing a line in second command mode
/// (see [`crate::plugin_abi::COMPOSE_COMMAND`] and [`Provider::completions`]).
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Completions {
    /// Completed at the caret: Tab puts `data` and a space in place of the
    /// word the caret is in. Offered when it starts with that word.
    pub words: Vec<ListItem>,
    /// Whole lines: Tab puts `data` in place of everything written. Matched
    /// against the whole line.
    pub lines: Vec<ListItem>,
}

/// A cursor move a provider can ask the app to perform outside a keypress.
///
/// Returned by [`Provider::take_navigation_request`]. Used when background
/// work finishes and leaving the cursor where it was would strand the user on
/// a stale row — e.g. the web browser finishing a page load while the cursor
/// still sits on the URL bar.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NavigationRequest {
    /// Descend into the children of the element the cursor is on — the same
    /// move as pressing Right. Honoured only at the provider's own top level
    /// (the level its `fetch()` returns): deeper, the user is already inside
    /// the content the request is about. Ignored when the cursor is not inside
    /// the requesting provider, when it is on an element without a next layer,
    /// or while the user is in insert mode.
    EnterChildren,
    /// Put the cursor on a specific element, named by its index at each level
    /// **below the provider's own top level**: `[2, 5]` is the sixth child of the
    /// third row `fetch()` returned.
    ///
    /// `EnterChildren` cannot express this — it descends onto the *first* child,
    /// and there is no way to say which one. A provider with a second view of its
    /// own tree needs it: leaving that view should put the list cursor on the
    /// thing the user was just looking at, not near it.
    ///
    /// Indices are clamped to what each level actually holds, so a stale request
    /// lands somewhere real rather than nowhere. Same gates as `EnterChildren`:
    /// the active provider only, and never while the user is in insert mode.
    SelectPath(Vec<usize>),
}

/// What a provider's Ctrl+F walk found since it was last asked
/// ([`Provider::take_extended_search_items`]).
#[derive(Debug, Clone, PartialEq)]
pub struct ExtendedSearchProgress {
    pub items: Vec<SearchResultItem>,
    /// The walk has ended, and everything it found has been taken.
    pub done: bool,
    /// The walk ended before it had seen everything (its size or time budget),
    /// so the results are incomplete.
    pub cut_short: bool,
}

impl Default for ExtendedSearchProgress {
    /// Nothing more to come: what a provider without a walk answers.
    fn default() -> Self {
        ExtendedSearchProgress {
            items: Vec::new(),
            done: true,
            cut_short: false,
        }
    }
}

/// A result item from extended search (Ctrl+F).
#[derive(Debug, Clone, PartialEq)]
pub struct SearchResultItem {
    /// Display label with prefix, e.g. `"- report.pdf"`, `"+ docs"`
    pub label: String,
    /// Relative path context, e.g. `"docs > projects > "`
    pub breadcrumb: String,
    /// Absolute navigation path for teleport, e.g. `"/home/user/docs"`
    pub nav_path: String,
}

// ---------------------------------------------------------------------------
// Provider trait
// ---------------------------------------------------------------------------

/// What a setting's new value is handed to: its config key and the value.
pub type ApplyCallback = Box<dyn Fn(&str, &str) + Send + 'static>;

/// What fills a [`GenericProvider`], given its path.
type FetchFn = Box<dyn Fn(&str) -> Vec<FfonElement> + Send + 'static>;

/// The core provider interface — equivalent to the C `Provider` vtable.
///
/// Only `name()` and `fetch()` are required. All other methods have sensible
/// defaults that return false/empty/None.
///
/// Providers are `Send + 'static` so they can be boxed and moved across threads.
#[async_trait::async_trait]
pub trait Provider: Send + 'static {
    // ---- Identity ----------------------------------------------------------

    fn name(&self) -> &str;

    /// Display name shown in the UI. Defaults to `name()`. Returns owned
    /// `String` so impls can route through the localizer (`localize::t(...)`).
    fn display_name(&self) -> String {
        self.name().to_owned()
    }

    /// Optional version string for this provider, displayed in the settings
    /// tree under the provider's section. Built-ins typically return
    /// `Some(env!("CARGO_PKG_VERSION"))`; third-party plugins normally leave
    /// the default (their version is read from `plugin.json` instead).
    fn version(&self) -> Option<&str> {
        None
    }

    // ---- Required: data source ---------------------------------------------

    /// Fetch children at the current path.
    fn fetch(&mut self) -> Vec<FfonElement>;

    // ---- Optional: editing -------------------------------------------------

    /// Commit an inline edit. Returns `true` on success.
    fn commit_edit(&mut self, _old: &str, _new: &str) -> bool {
        false
    }

    // ---- Optional: lifecycle -----------------------------------------------

    fn init(&mut self) {}
    fn cleanup(&mut self) {}

    // ---- Optional: path navigation -----------------------------------------

    fn push_path(&mut self, _segment: &str) {}
    fn pop_path(&mut self) {}
    fn current_path(&self) -> &str {
        "/"
    }
    fn set_current_path(&mut self, _path: &str) {}

    /// OS process id of a backing child process (e.g. a terminal's shell), if
    /// any. Default: none. Used by the tab switcher to identify a tab by its
    /// shell PID.
    fn process_id(&self) -> Option<u32> {
        None
    }

    // ---- Optional: file operations -----------------------------------------

    fn create_directory(&mut self, _name: &str) -> bool {
        false
    }
    fn create_file(&mut self, _name: &str) -> bool {
        false
    }
    fn delete_item(&mut self, _name: &str) -> bool {
        false
    }
    /// Why the user cannot add a row at the current level, in their
    /// language, or `None` when they can. Asked before the app opens a row to
    /// type into (`i` on a placeholder, Ctrl+A, Ctrl+I), so a folder the user
    /// may not write to says so at once rather than after the name is typed.
    fn cannot_add_here(&mut self) -> Option<String> {
        None
    }
    /// Whether scroll mode (`S`) may fetch the levels below the current list
    /// that the user has not opened, so it can show them flattened. The app
    /// then calls `push_path`, `fetch` and `pop_path` for those paths as if
    /// the user had stepped in and out, within a depth, size and time budget.
    /// Answer `false` when a fetch does more than read (an email server marks
    /// a fetched message read) or may be slow (each level is a network round
    /// trip): scroll mode then shows only what the user has opened.
    fn allows_scroll_prefetch(&self) -> bool {
        true
    }
    fn copy_item(
        &mut self,
        _src_dir: &str,
        _src_name: &str,
        _dest_dir: &str,
        _dest_name: &str,
    ) -> bool {
        false
    }

    // ---- Optional: commands ------------------------------------------------

    fn commands(&self) -> Vec<String> {
        vec![]
    }

    /// Handle a command — optionally return a UI element for gathering input.
    fn handle_command(
        &mut self,
        _cmd: &str,
        _elem_key: &str,
        _elem_type: i32,
        _error: &mut String,
    ) -> Option<FfonElement> {
        None
    }

    fn command_list_items(&self, _cmd: &str) -> Vec<ListItem> {
        vec![]
    }
    fn execute_command(&mut self, _cmd: &str, _selection: &str) -> bool {
        false
    }

    /// What the user can pick from while writing a line: for this provider's
    /// prompt (second command mode, asked once as it opens, while `commands()`
    /// lists [`crate::plugin_abi::COMPOSE_COMMAND`]), and for any field being
    /// edited (the list Ctrl+: opens in Insert, asked each time it opens).
    fn completions(&mut self) -> Completions {
        Completions::default()
    }

    /// What can be done with the field being edited, asked each time Ctrl+:
    /// opens its list in Insert mode: making the highlighted text bold, putting
    /// in a picture at the caret. Listed first. Picking one calls
    /// [`Provider::apply_field_action`] with its `data`.
    fn field_actions(&mut self, _field: &crate::input::FieldContext) -> Vec<ListItem> {
        Vec::new()
    }

    /// Do the field action `data` (from [`Provider::field_actions`]) to the
    /// field: the new text, caret and selection, which stay in Insert mode,
    /// unsaved. `None` leaves the field as it was.
    fn apply_field_action(
        &mut self,
        _data: &str,
        _field: &crate::input::FieldContext,
    ) -> Option<crate::input::Edited> {
        None
    }

    /// Display label for a command ID. The strings returned by `commands()`
    /// are stable identifiers (matched on in `handle_command` /
    /// `execute_command`); this method returns the localized text shown to
    /// the user. Defaults to the command ID itself.
    fn command_label(&self, cmd: &str) -> String {
        cmd.to_owned()
    }

    // ---- Optional: unified timeline undo/redo ------------------------------

    /// Drain timeline entries emitted since the last poll. A single command
    /// may emit zero, one, or several entries. The app dispatcher calls this
    /// after every `handle_command` / `execute_command` / `commit_edit` and
    /// pushes the entries onto the active tab's timeline in order.
    fn take_timeline_entries(&mut self) -> Vec<TimelineEntry> {
        Vec::new()
    }

    /// Reverse a previously emitted timeline entry. Providers match on the
    /// variants they emit; others can leave this as a no-op. Sets `error` on
    /// failure.
    /// Async so a provider can await real I/O instead of blocking the render
    /// thread. `undo` and `redo` are not part of `ProviderOpsC`, so this costs
    /// no C ABI change and no plugin breakage.
    async fn undo(&mut self, _entry: &TimelineEntry, _error: &mut String) {}

    /// Re-apply a previously emitted timeline entry. Same shape as `undo`.
    async fn redo(&mut self, _entry: &TimelineEntry, _error: &mut String) {}

    // ---- Optional: interactive element callbacks ---------------------------

    fn on_radio_change(&mut self, _group: &str, _value: &str) {}
    fn on_button_press(&mut self, _function_name: &str) {}
    fn on_checkbox_change(&mut self, _label: &str, _checked: bool) {}

    /// Set the value the provider renders inside its live `<input>` slot on the
    /// next `fetch()`: the line written in second command mode, or a cancelled
    /// edit's text put back. It comes as the row holds it (escaped where the
    /// rows are markup).
    fn set_input_value(&mut self, _value: &str) {}

    /// Called once per frame from the main loop. Providers use this to drive
    /// background state (e.g. polling async I/O). Return `true` if the view
    /// needs a redraw as a result.
    fn tick(&mut self) -> bool {
        false
    }

    /// Whether the provider currently has work in flight that the user would
    /// not want to lose by closing the tab — e.g. a terminal running a
    /// foreground command or a full-screen interactive program. The app
    /// queries this on Ctrl+W and asks the user to confirm before tearing the
    /// provider (and its child process) down. Default: never busy.
    fn is_busy(&self) -> bool {
        false
    }

    // ---- Optional: settings section management -----------------------------

    /// Register a named section in this provider. Used by programs to give
    /// themselves a section in the settings provider (mirrors C's `settingsAddSection`).
    fn add_settings_section(&mut self, _name: &str) {}

    /// Register a priority section (rendered first in the settings list).
    /// The app no longer uses one (it was the "Available programs:" section).
    /// Default: no-op.
    fn add_priority_section(&mut self, _name: &str) {}

    /// Set the apply callback — called whenever a setting changes.
    /// Replaces the constructor-time closure so `SettingsProvider` can be
    /// created through the factory registry and configured afterwards.
    /// Default: no-op.
    fn set_apply_callback(&mut self, _cb: ApplyCallback) {}

    /// Override the config file path (primarily for tests).
    /// Default: no-op.
    fn set_config_path(&mut self, _path: std::path::PathBuf) {}

    /// Remove a named section from this provider.
    fn remove_settings_section(&mut self, _name: &str) {}

    /// Remove one checkbox entry, e.g. an uninstalled program's line in
    /// "Available programs:" in older apps. Default: no-op.
    fn remove_checkbox_setting(&mut self, _section: &str, _config_key: &str) {}

    /// Attach a version string to a named section. The settings provider
    /// stores this and renders it as a passive child line under the section.
    /// Default: no-op.
    fn set_section_version(&mut self, _section: &str, _version: &str) {}

    /// Register a text entry in a settings section.
    /// Mirrors `settingsAddSectionText` in C. Default: no-op.
    fn add_text_setting(
        &mut self,
        _section: &str,
        _label: &str,
        _config_key: &str,
        _default: &str,
    ) {
    }

    /// Register a password text entry in a settings section. Behaves like
    /// [`Provider::add_text_setting`] but the value is rendered masked (one
    /// asterisk per character) in the settings panel and while being edited.
    /// Default: delegate to `add_text_setting` (unmasked) so providers that
    /// don't distinguish still get a working field.
    fn add_password_setting(
        &mut self,
        section: &str,
        label: &str,
        config_key: &str,
        default: &str,
    ) {
        self.add_text_setting(section, label, config_key, default);
    }

    /// Register a checkbox entry in a settings section.
    /// Mirrors `settingsAddSectionCheckbox` in C. Default: no-op.
    fn add_checkbox_setting(
        &mut self,
        _section: &str,
        _label: &str,
        _config_key: &str,
        _default_checked: bool,
    ) {
    }

    /// Register a radio group in a settings section.
    /// Mirrors `settingsAddSectionRadio` in C. Default: no-op.
    fn add_radio_setting(
        &mut self,
        _section: &str,
        _label: &str,
        _config_key: &str,
        _options: &[&str],
        _default: &str,
    ) {
    }

    /// Write a string setting under `section` / `key`, persisting to disk.
    /// Used by the app to persist runtime state (e.g. tab layout). Default: no-op.
    /// Implemented by `SettingsProvider`.
    fn write_text_setting(&mut self, _section: &str, _key: &str, _value: &str) {}

    /// Called when any setting changes (key/value pair from the settings apply callback).
    ///
    /// Providers implement this to react to settings that affect them
    /// (e.g. `chatHomeserver`, `sortOrder`, `colorScheme`). Default: no-op.
    fn on_setting_change(&mut self, _key: &str, _value: &str) {}

    /// Name settings someone else owns: the settings provider shows no row
    /// for them and replays none of them at startup. Their values reach the
    /// app another way.
    ///
    /// Used by sicompass in a desicompass session, where the accessibility
    /// settings are one object the login screen and desicompass-superkey
    /// change, not rows on sicompass's own settings page. Only the settings
    /// provider implements it. Default: no-op.
    fn set_external_setting_keys(&mut self, _keys: &[&str]) {}

    /// Name settings whose rows are not shown for now. Unlike external
    /// settings they are still the settings provider's: they keep their value
    /// and are replayed at startup. Each call replaces the previous set.
    ///
    /// Used by sicompass for a plugin's service switch (`service.switch` in
    /// `plugin.json`) while the user does not hold the service's tier. Only the
    /// settings provider implements it. Default: no-op.
    fn set_hidden_setting_keys(&mut self, _keys: &[&str]) {}

    /// Create a new FFON element for an "Add element:" section.
    fn create_element(&mut self, _key: &str) -> Option<FfonElement> {
        None
    }

    // ---- Optional: extended search -----------------------------------------

    /// Collect all searchable items for Ctrl+F extended search.
    /// Returns `None` to fall back to FFON-tree traversal.
    fn collect_extended_search_items(&self) -> Option<Vec<SearchResultItem>> {
        None
    }

    /// Ctrl+F: start walking everything below the current path, on a thread
    /// of the provider's own, so the app can show what is deeper than what the
    /// user has opened without waiting for it. Stops a walk still running.
    ///
    /// `false` (the default) when the provider has no such walk: the app then
    /// searches the levels it has loaded, after loading a few more the way
    /// scroll mode does (see [`Provider::allows_scroll_prefetch`]).
    ///
    /// A walk reads names only, never what a file holds, and writes nothing.
    /// It ends on its own within a size and time budget.
    fn start_extended_search(&mut self) -> bool {
        false
    }

    /// What the walk found since the last call, and whether it is over.
    /// Called every frame or so while the search is open.
    fn take_extended_search_items(&mut self) -> ExtendedSearchProgress {
        ExtendedSearchProgress::default()
    }

    /// The user left the search: stop the walk.
    fn stop_extended_search(&mut self) {}

    // ---- Optional: many rows at once ---------------------------------------

    /// Whether visual mode (`v`) is offered at the current path: the user checks
    /// rows and does one thing to all of them. Say yes where the rows can be
    /// edited, deleted, cut, copied and pasted.
    fn visual_here(&self) -> bool {
        false
    }

    /// The calls until [`Provider::visual_end`] are one action on many rows
    /// (`commit_edit`, `delete_item`, `paste_rows`, `undo`, `redo`), so a provider
    /// that writes a whole file for each can write once at the end.
    fn visual_begin(&mut self) -> Result<(), String> {
        Ok(())
    }

    /// The last call of the action was made. An error means none of it was
    /// written, and the provider is back to what is there.
    fn visual_end(&mut self) -> Result<(), String> {
        Ok(())
    }

    /// Insert whole rows, with what is under them, after the row `after` (as
    /// `fetch` gave it, empty in an empty list). `rows` may come from another
    /// program. The provider records the undo.
    fn paste_rows(&mut self, _after: &str, _rows: &[FfonElement]) -> Result<(), String> {
        Err(String::new())
    }

    /// Start copying, moving and deleting files on a thread of the provider's own
    /// ([`crate::file_job::FileJobRun`]). `false` (the default) when it has no
    /// file jobs. The app starts one only when the one before is over.
    fn start_file_job(&mut self, _job: crate::file_job::FileJob) -> bool {
        false
    }

    /// How far the job is and what it did since the last call. Called every frame
    /// or so until it says `ended`.
    fn take_file_job(&mut self) -> crate::file_job::FileJobProgress {
        crate::file_job::FileJobProgress::default()
    }

    /// Stop the job at the next chance. [`Provider::take_file_job`] still says
    /// what it did.
    fn stop_file_job(&mut self) {}

    /// Whether the rows at the current path are what is in the system trash (trash
    /// mode). The app then calls itself so, asks before it calls `delete_item`, which
    /// is for good there, offers `r` for the command [`crate::plugin_abi::REVERT_COMMAND`],
    /// and never takes a row for a file of the folder `current_path` names.
    fn trash_here(&self) -> bool {
        false
    }

    /// Where the file is that a row of the trash stands for, so it can be copied out.
    /// `row` is the whole row, as `fetch` gave it.
    fn file_of(&self, _row: &str) -> Option<String> {
        None
    }

    // ---- Optional: meta/help -----------------------------------------------

    /// True for providers that behave like a text editor: exiting Insert
    /// commits the buffer to the underlying store via `commit_edit`,
    /// structural list edits target the in-memory document rather than
    /// running through a generic placeholder flow. Default `false`; the
    /// editor provider overrides.
    fn has_editor_semantics(&self) -> bool {
        false
    }

    /// Opt in to the generic structural-edit keymap: Ctrl+I / Ctrl+A insert a
    /// row, Ctrl+D / Delete remove one, and Ctrl+X / Ctrl+C / Ctrl+V cut, copy
    /// and paste one.
    ///
    /// The app owns the mutation. It edits its own FFON tree, records a
    /// [`TimelineEntry::Structural`] so ctrl-Z reverses it, and then hands the
    /// resulting children back through
    /// [`Provider::sync_ffon_body_children`] — which is where a provider that
    /// persists anything does its writing. The path the children belong to is
    /// the provider's own `current_path()`, which the app sets before every
    /// such call, including during undo and redo.
    ///
    /// Two provider methods keep their veto: [`Provider::delete_item`] is asked
    /// before a row is removed and returning `false` cancels it, and
    /// [`Provider::commit_edit`] is asked before typed text is accepted.
    ///
    /// Distinct from [`Provider::has_editor_semantics`], which is a stronger
    /// claim: an editor also maps Enter to Append. A tree provider wants Enter
    /// to open a row instead.
    ///
    /// **The answer may depend on where the cursor is.** It is asked of `&self`
    /// and the provider knows its own `current_path()`, so a provider whose
    /// tree is editable in one place and fixed in another — a mail client where
    /// only the compose body takes rows, a form where only one section grows —
    /// answers per level rather than once for the whole provider. That is what
    /// lets a single flag replace the shape and path checks the app used to
    /// hard-code.
    ///
    /// Default `false`.
    fn supports_structural_edit(&self) -> bool {
        false
    }

    // ---- Optional: persistent config ---------------------------------------

    fn load_config(&mut self, _path: &Path) -> bool {
        false
    }
    fn save_config(&self, _path: &Path) -> bool {
        false
    }

    // ---- Optional: markup --------------------------------------------------

    /// Whether this provider's rows hold HTML-named tags and `<style>` rows (see
    /// [`crate::markup`]). Off by default, because most rows show text nobody wrote as
    /// markup. Saying yes makes it this provider's job to [`crate::tags::escape`]
    /// anything it did not write itself.
    fn markup(&self) -> bool {
        false
    }

    // ---- Optional: metadata ------------------------------------------------

    /// Path to a dashboard image shown fullscreen via `d` key. Used when
    /// [`Provider::dashboard_kind`] returns [`DashboardKind::Image`] (or, for
    /// backwards compatibility, when `dashboard_kind` is left at its default
    /// `None` and a non-empty path is returned here).
    fn dashboard_image_path(&self) -> Option<&str> {
        None
    }

    // ---- Optional: interactive dashboard -----------------------------------

    /// What kind of fullscreen view this provider supports when the user
    /// presses `d`. Default `None`: pressing `d` is a no-op for this provider.
    ///
    /// Returning [`DashboardKind::Image`] is equivalent to the legacy
    /// `dashboard_image_path()` opt-in. Returning [`DashboardKind::Interactive`]
    /// switches the app into a cell-grid mode where keystrokes, text input,
    /// and resize events are forwarded to this provider every frame.
    fn dashboard_kind(&self) -> DashboardKind {
        DashboardKind::None
    }

    /// A canvas in place of the cell grid, for a provider whose
    /// [`Provider::dashboard_kind`] is [`DashboardKind::Interactive`]: asked once as
    /// the dashboard opens. `None`, the default, keeps the grid. See
    /// [`crate::canvas`].
    fn canvas_spec(&mut self) -> Option<crate::canvas::CanvasSpec> {
        None
    }

    /// One frame of the canvas [`Provider::canvas_spec`] described. Called every
    /// frame while it shows, unless the frame before said `idle` and nothing
    /// happened since.
    ///
    /// `None` is "no new frame yet": the app keeps drawing the last one and asks
    /// again on its next frame, with the time and the events since. A provider that
    /// draws in another process answers so while that process is still working on
    /// the frame before, so a slow game never holds up the window. One that draws
    /// in-process returns `Some` every time.
    fn canvas_frame(
        &mut self,
        _input: crate::canvas::CanvasInput,
    ) -> Option<crate::canvas::CanvasFrame> {
        Some(crate::canvas::CanvasFrame::default())
    }

    /// Render one frame of the interactive dashboard.
    ///
    /// Called every frame by the app while this provider is active in
    /// [`DashboardKind::Interactive`] mode. The returned [`DashboardFrame`]
    /// must have `cells.len() == cols * rows`. Default: a blank frame.
    fn dashboard_render(&mut self, cols: u16, rows: u16) -> DashboardFrame {
        DashboardFrame::empty(cols, rows)
    }

    /// The lines to draw along the cell edges of the frame
    /// [`Provider::dashboard_render`] just returned. Asked right after it, every
    /// frame. Default: none. See [`crate::DashboardRule`].
    fn dashboard_rules(&mut self) -> Vec<crate::DashboardRule> {
        Vec::new()
    }

    /// Forward a non-printable / modified key event to the provider while
    /// it owns the interactive dashboard. Return `true` if the event was
    /// consumed and the app should request a redraw.
    fn dashboard_key(&mut self, _key: DashboardKey) -> bool {
        false
    }

    /// Forward an SDL `TextInput` event to the provider while it owns the
    /// interactive dashboard. `text` is what the OS produced (handles dead
    /// keys / IME). The app skips this call while modifier keys would
    /// suppress text input on the host platform.
    fn dashboard_text(&mut self, _text: &str) {}

    /// Forward a clipboard paste to the provider while it owns the interactive
    /// dashboard. Distinct from `dashboard_text` so a terminal provider can
    /// wrap the text in bracketed-paste markers when the child program has
    /// enabled `?2004`. The default forwards verbatim to `dashboard_text`.
    fn dashboard_paste(&mut self, text: &str) {
        self.dashboard_text(text);
    }

    /// Forward a mouse event (a click, a drag, a wheel notch) to the provider
    /// while it owns the interactive dashboard. Return `true` if it was used and
    /// the app should redraw. Default: ignored, so a provider that wants no mouse
    /// does nothing.
    fn dashboard_mouse(&mut self, _event: DashboardMouse) -> bool {
        false
    }

    /// Notify the provider that the cell-grid viewport has a new size.
    /// Called once on entry and again whenever the size changes (window
    /// resize, font scale change). Providers should propagate to any
    /// upstream PTY here (`ioctl(TIOCSWINSZ)` via `portable-pty::resize`).
    fn dashboard_resize(&mut self, _rows: u16, _cols: u16) {}

    /// Called once, immediately before the app switches into the interactive
    /// dashboard for this provider.
    fn enter_dashboard(&mut self) {}

    /// Where the list cursor was when the dashboard was entered, as indices at
    /// each level **below the provider's own top level** — the same shape
    /// [`NavigationRequest::SelectPath`] uses, and its inbound counterpart.
    ///
    /// Called immediately before [`Provider::enter_dashboard`]. A provider that
    /// shows a second view of its own tree needs it to open on what the user was
    /// looking at: `current_path()` names the level they had descended into, but
    /// nothing tells the provider *which row of it* the cursor is on, because
    /// moving within a level never calls `push_path`.
    ///
    /// Host-side only, and absent from the WIT: it is a convenience for a
    /// provider that keeps two views of one tree, not a capability.
    fn set_dashboard_entry(&mut self, _path: &[usize]) {}

    /// Called once, immediately after the app exits the interactive
    /// dashboard for this provider (typically via Escape).
    fn leave_dashboard(&mut self) {}

    /// If `false`, the user pressing `d` while this provider is active is a
    /// no-op. The provider can still be auto-entered into its dashboard via
    /// [`Provider::take_dashboard_request`]. Default `true`.
    ///
    /// Used by providers (e.g. terminal) where the dashboard is only useful
    /// while a TUI is running, and a "stuck in a bare-shell dashboard" state
    /// would have no clean manual exit path.
    fn manual_dashboard_entry_allowed(&self) -> bool {
        true
    }

    /// Hand the provider the app's active colour palette.
    ///
    /// Called before each `dashboard_render`, so a theme switch reaches the
    /// dashboard on the next frame without the provider having to watch for one.
    /// A provider that draws its own colours — a terminal emulator rendering SGR
    /// attributes — ignores this; one drawing app-shaped furniture uses it so the
    /// dashboard matches the list the user came from, in either theme.
    ///
    /// Host-side only, and absent from the WIT descriptor: it is a convenience,
    /// not a capability, and the guest bridge has no reason to carry it.
    fn set_dashboard_palette(&mut self, _palette: DashboardPalette) {}

    /// Route Ctrl+Z / Ctrl+Y in this provider's interactive dashboard to the
    /// app's timeline instead of forwarding them as keystrokes. Default `false`.
    ///
    /// Off by default because the terminal needs Ctrl+Z to reach the running
    /// program as SIGTSTP, and a dashboard forwards every key verbatim.
    ///
    /// A provider that turns this on owns the other half of the contract: its
    /// dashboard edits must be emitted as [`TimelineEntry`]s through
    /// [`Provider::take_timeline_entries`], and it must implement
    /// [`Provider::undo`] / [`Provider::redo`] for them. The app's own
    /// `Structural` undo works by mutating the FFON tree, which a dashboard
    /// edit never touches, so it cannot reverse one.
    ///
    /// Host-side only, and deliberately absent from the plugin wire
    /// (`plugin_ipc`): it changes which keys a provider can intercept, and a
    /// plugin does not get to make that choice.
    fn dashboard_uses_app_undo(&self) -> bool {
        false
    }

    /// Take any pending dashboard mode-switch request this provider has
    /// accumulated since the last poll.
    ///
    /// The app calls this every frame after `tick()` for every provider.
    /// Two-call semantics: a second call without an intervening request
    /// must return `None`. Default: no request.
    ///
    /// Used by providers that need to switch modes outside a user keypress
    /// — e.g. the terminal provider noticing a child program just emitted
    /// `ESC[?1049h` (vim, less, htop, …) and wanting to surface as the
    /// interactive dashboard automatically.
    fn take_dashboard_request(&mut self) -> Option<DashboardRequest> {
        None
    }

    /// Take any pending cursor move this provider has accumulated since the
    /// last poll.
    ///
    /// The app calls this every frame after `tick()` for every provider, with
    /// the same two-call semantics as `take_dashboard_request`: a second call
    /// without an intervening request must return `None`. Only the *active*
    /// provider's request is honoured, so a background provider can never yank
    /// the cursor out of the view the user is reading. Default: no request.
    fn take_navigation_request(&mut self) -> Option<NavigationRequest> {
        None
    }

    /// Enable Ctrl+S/O save/load for this provider.
    fn supports_config_files(&self) -> bool {
        false
    }

    /// If true, always re-fetch on navigation (no caching).
    fn no_cache(&self) -> bool {
        false
    }

    /// Returns `true` when `current_path()` is a real filesystem path
    /// (slash-separated directory segments). Drives how the timeline view
    /// renders navigation entries: filesystem paths are shown verbatim
    /// (`/home/nico/foo`), other providers' paths are split on `/` and
    /// rendered as a breadcrumb so the user doesn't see synthetic slashes
    /// in front of section names. Defaults to `false`.
    fn path_is_filesystem(&self) -> bool {
        false
    }

    /// If `true`, `refresh_current_directory` always uses `display_name()` as
    /// the provider root Obj's key, regardless of the current path depth.
    /// Default `false` preserves the existing path-segment breadcrumb label
    /// (filebrowser shows the current directory name). Chat-style providers
    /// override this to keep a stable identity label ("chat client").
    fn stable_root_key(&self) -> bool {
        false
    }

    /// True when the user has not navigated past the provider's logical root.
    ///
    /// The depth-2 parent label uses this to show the provider's `display_name()`
    /// when at the root and the current path basename only after the user moves
    /// deeper. Default treats `"/"` and empty as root, which suits providers
    /// whose `current_path()` is rooted at `"/"`. Providers with a configurable
    /// or non-`"/"` root (e.g. editor) should override this.
    fn at_root(&self) -> bool {
        let p = self.current_path();
        p.is_empty() || p == "/"
    }

    // ---- Optional: cross-thread refresh signal -----------------------------

    fn needs_refresh(&self) -> bool {
        false
    }
    fn clear_needs_refresh(&mut self) {}

    // ---- Optional: error reporting -----------------------------------------

    /// Take (consume) any pending error message.
    fn take_error(&mut self) -> Option<String> {
        None
    }

    /// Take (consume) a line for the screen reader.
    ///
    /// Unlike [`Provider::take_error`] this is not a failure: it does not
    /// colour the status line and it is not held across frames. Same two-call
    /// semantics as the other `take_*` polls, and the app speaks only the
    /// **active** provider's line, so a background provider cannot talk over
    /// the view the user is reading.
    ///
    /// It exists for the interactive dashboard. There the provider owns its own
    /// cursor and the app forwards every keystroke without interpreting it, so
    /// this is the only way the app can learn that the focus moved and that
    /// something needs saying.
    fn take_announcement(&mut self) -> Option<String> {
        None
    }

    // ---- Optional: sub-tree refresh ----------------------------------------

    /// Return the children for the **current sub-path** so a caller can refresh
    /// just the parent Obj's children without rebuilding the entire provider root.
    ///
    /// Used by the `*` placeholder commit path when we are inside a nested Obj
    /// (e.g. email compose Body:). `refresh_current_directory` calls `fetch()`
    /// at the provider's current deep path, which may be misrouted; this method
    /// returns the correct child list directly.
    ///
    /// Returns `None` (default) to signal "fall back to `refresh_current_directory`".
    fn fetch_subtree_children(&mut self) -> Option<Vec<FfonElement>> {
        None
    }

    /// Return the current display key for the parent Obj when inside a subtree,
    /// so `refresh_subtree_parent` can update both the children and the parent key
    /// in one pass.  Called immediately after `fetch_subtree_children` returns `Some`.
    ///
    /// Returns `None` (default) to leave the parent key unchanged.
    fn fetch_subtree_parent_key(&mut self) -> Option<String> {
        None
    }

    /// Sync the provider's internal compose-body state from the current FFON body children.
    ///
    /// Called after any app-level FFON mutation (Task::Delete undo/redo) that modifies the
    /// body subtree so that `compose.draft.body` stays consistent with the FFON tree and
    /// subsequent `commit_edit` / `fetch_subtree_children` calls read the correct state.
    /// Default no-op — only the email provider overrides this.
    fn sync_ffon_body_children(&mut self, _children: &[FfonElement]) {}
}

// ---------------------------------------------------------------------------
// GenericProvider — wraps a fetch closure, handles path management
// ---------------------------------------------------------------------------

/// A convenient concrete `Provider` implementation for simple providers
/// that only need to implement `fetch` as a function of the current path.
///
/// Equivalent to `providerCreate(ops)` in the C code.
pub struct GenericProvider {
    name: String,
    display_name: String,
    current_path: String,
    fetch_fn: FetchFn,
    error: Option<String>,
}

impl GenericProvider {
    pub fn new(
        name: impl Into<String>,
        display_name: impl Into<String>,
        fetch_fn: impl Fn(&str) -> Vec<FfonElement> + Send + 'static,
    ) -> Self {
        GenericProvider {
            name: name.into(),
            display_name: display_name.into(),
            current_path: "/".to_owned(),
            fetch_fn: Box::new(fetch_fn),
            error: None,
        }
    }
}

impl Provider for GenericProvider {
    fn name(&self) -> &str {
        &self.name
    }
    fn display_name(&self) -> String {
        self.display_name.clone()
    }

    fn fetch(&mut self) -> Vec<FfonElement> {
        (self.fetch_fn)(&self.current_path)
    }

    fn push_path(&mut self, segment: &str) {
        if self.current_path == "/" {
            self.current_path = format!("/{segment}");
        } else {
            self.current_path.push('/');
            self.current_path.push_str(segment);
        }
    }

    fn pop_path(&mut self) {
        if let Some(slash) = self.current_path.rfind('/') {
            if slash == 0 {
                self.current_path = "/".to_owned();
            } else {
                self.current_path.truncate(slash);
            }
        }
    }

    fn current_path(&self) -> &str {
        &self.current_path
    }

    fn set_current_path(&mut self, path: &str) {
        self.current_path = path.to_owned();
    }

    fn take_error(&mut self) -> Option<String> {
        self.error.take()
    }
}

// ---------------------------------------------------------------------------
// Provider factory registry (host-only)
// ---------------------------------------------------------------------------
//
// A process-global list of boxed closures, populated at link time by
// `sicompass_builtins::register_all()`. Neither half of that works in a plugin:
// it is another process, so there is no shared registry to register into, and it
// serves one provider rather than a set of factories. The host starts a plugin
// from its `plugin.json` instead.

/// A factory function that creates a `Provider` by name.
#[cfg(feature = "host")]
pub type ProviderFactory = Box<dyn Fn() -> Box<dyn Provider> + Send + Sync>;

/// Global provider factory registry.
///
/// Call `register_provider_factory` at startup to make a provider
/// instantiable by name. Use `create_provider` to instantiate one.
#[cfg(feature = "host")]
static REGISTRY: std::sync::OnceLock<std::sync::Mutex<Vec<(String, ProviderFactory)>>> =
    std::sync::OnceLock::new();

#[cfg(feature = "host")]
fn registry() -> &'static std::sync::Mutex<Vec<(String, ProviderFactory)>> {
    REGISTRY.get_or_init(|| std::sync::Mutex::new(Vec::new()))
}

#[cfg(feature = "host")]
pub fn register_provider_factory(
    name: &str,
    factory: impl Fn() -> Box<dyn Provider> + Send + Sync + 'static,
) {
    registry()
        .lock()
        .unwrap()
        .push((name.to_owned(), Box::new(factory)));
}

#[cfg(feature = "host")]
pub fn create_provider_by_name(name: &str) -> Option<Box<dyn Provider>> {
    let guard = registry().lock().unwrap();
    guard.iter().find(|(n, _)| n == name).map(|(_, f)| f())
}

// ---------------------------------------------------------------------------
// Tests — port of tests/lib_provider/test_provider_interface.c (30 tests)
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;

    struct SimpleProvider {
        name: String,
        path: String,
        error: Option<String>,
    }

    impl SimpleProvider {
        fn new(name: &str) -> Self {
            SimpleProvider {
                name: name.to_owned(),
                path: "/".to_owned(),
                error: None,
            }
        }
    }

    impl Provider for SimpleProvider {
        fn name(&self) -> &str {
            &self.name
        }
        fn fetch(&mut self) -> Vec<FfonElement> {
            vec![FfonElement::new_str("item")]
        }
        fn push_path(&mut self, seg: &str) {
            if self.path == "/" {
                self.path = format!("/{seg}");
            } else {
                self.path.push('/');
                self.path.push_str(seg);
            }
        }
        fn pop_path(&mut self) {
            if let Some(slash) = self.path.rfind('/') {
                if slash == 0 {
                    self.path = "/".to_owned();
                } else {
                    self.path.truncate(slash);
                }
            }
        }
        fn current_path(&self) -> &str {
            &self.path
        }
        fn set_current_path(&mut self, p: &str) {
            self.path = p.to_owned();
        }
        fn take_error(&mut self) -> Option<String> {
            self.error.take()
        }
    }

    #[test]
    fn test_provider_name() {
        let p = SimpleProvider::new("test");
        assert_eq!(p.name(), "test");
    }

    #[test]
    fn test_provider_fetch_returns_elements() {
        let mut p = SimpleProvider::new("test");
        let elems = p.fetch();
        assert!(!elems.is_empty());
    }

    #[test]
    fn test_provider_push_path_from_root() {
        let mut p = SimpleProvider::new("t");
        p.push_path("dir");
        assert_eq!(p.current_path(), "/dir");
    }

    #[test]
    fn test_provider_push_path_nested() {
        let mut p = SimpleProvider::new("t");
        p.push_path("a");
        p.push_path("b");
        assert_eq!(p.current_path(), "/a/b");
    }

    #[test]
    fn test_provider_pop_path() {
        let mut p = SimpleProvider::new("t");
        p.push_path("a");
        p.push_path("b");
        p.pop_path();
        assert_eq!(p.current_path(), "/a");
    }

    #[test]
    fn test_provider_pop_path_to_root() {
        let mut p = SimpleProvider::new("t");
        p.push_path("a");
        p.pop_path();
        assert_eq!(p.current_path(), "/");
    }

    #[test]
    fn test_provider_pop_path_at_root_stays_root() {
        let mut p = SimpleProvider::new("t");
        p.pop_path();
        assert_eq!(p.current_path(), "/");
    }

    #[test]
    fn test_provider_set_current_path() {
        let mut p = SimpleProvider::new("t");
        p.set_current_path("/some/path");
        assert_eq!(p.current_path(), "/some/path");
    }

    #[test]
    fn test_provider_commit_edit_default_false() {
        let mut p = SimpleProvider::new("t");
        assert!(!p.commit_edit("old", "new"));
    }

    #[test]
    fn test_provider_commands_default_empty() {
        let p = SimpleProvider::new("t");
        assert!(p.commands().is_empty());
    }

    #[test]
    fn test_provider_create_directory_default_false() {
        let mut p = SimpleProvider::new("t");
        assert!(!p.create_directory("dir"));
    }

    #[test]
    fn test_provider_create_file_default_false() {
        let mut p = SimpleProvider::new("t");
        assert!(!p.create_file("file.txt"));
    }

    #[test]
    fn test_provider_delete_item_default_false() {
        let mut p = SimpleProvider::new("t");
        assert!(!p.delete_item("file.txt"));
    }

    #[test]
    fn test_provider_copy_item_default_false() {
        let mut p = SimpleProvider::new("t");
        assert!(!p.copy_item("/src", "file.txt", "/dst", "file.txt"));
    }

    #[test]
    fn test_provider_execute_command_default_false() {
        let mut p = SimpleProvider::new("t");
        assert!(!p.execute_command("create file", "notes.txt"));
    }

    #[test]
    fn test_provider_dashboard_image_path_default_none() {
        let p = SimpleProvider::new("t");
        assert!(p.dashboard_image_path().is_none());
    }

    #[test]
    fn test_provider_supports_config_files_default_false() {
        let p = SimpleProvider::new("t");
        assert!(!p.supports_config_files());
    }

    #[test]
    fn test_provider_no_cache_default_false() {
        let p = SimpleProvider::new("t");
        assert!(!p.no_cache());
    }

    #[test]
    fn test_provider_needs_refresh_default_false() {
        let p = SimpleProvider::new("t");
        assert!(!p.needs_refresh());
    }

    #[test]
    fn test_provider_take_navigation_request_default_none() {
        let mut p = SimpleProvider::new("t");
        assert!(p.take_navigation_request().is_none());
    }

    #[test]
    fn test_provider_take_error_default_none() {
        let mut p = SimpleProvider::new("t");
        assert!(p.take_error().is_none());
    }

    #[test]
    fn test_provider_collect_extended_search_default_none() {
        let p = SimpleProvider::new("t");
        assert!(p.collect_extended_search_items().is_none());
    }

    /// A provider without a walk says so, and has nothing to hand over.
    #[test]
    fn test_provider_live_extended_search_default_off() {
        let mut p = SimpleProvider::new("t");
        assert!(!p.start_extended_search());
        let progress = p.take_extended_search_items();
        assert!(progress.items.is_empty() && progress.done && !progress.cut_short);
        p.stop_extended_search();
    }

    #[test]
    fn test_provider_init_and_cleanup_no_panic() {
        let mut p = SimpleProvider::new("t");
        p.init();
        p.cleanup();
    }

    // --- GenericProvider ---

    #[test]
    fn test_generic_provider_fetch() {
        let mut p =
            GenericProvider::new("test", "Test", |_path| vec![FfonElement::new_str("hello")]);
        let elems = p.fetch();
        assert_eq!(elems.len(), 1);
    }

    #[test]
    fn test_generic_provider_path_management() {
        let mut p = GenericProvider::new("test", "Test", |path| vec![FfonElement::new_str(path)]);
        p.push_path("dir");
        assert_eq!(p.current_path(), "/dir");
        let elems = p.fetch();
        assert_eq!(elems[0].as_str(), Some("/dir"));
        p.pop_path();
        assert_eq!(p.current_path(), "/");
    }

    #[test]
    fn test_generic_provider_set_path() {
        let mut p = GenericProvider::new("t", "T", |_| vec![]);
        p.set_current_path("/a/b/c");
        assert_eq!(p.current_path(), "/a/b/c");
    }

    // --- Factory registry (host-only) ---

    #[cfg(feature = "host")]
    #[test]
    fn test_factory_register_and_create() {
        register_provider_factory("test_factory_provider", || {
            Box::new(GenericProvider::new("test_factory_provider", "T", |_| {
                vec![FfonElement::new_str("from factory")]
            }))
        });
        let mut p = create_provider_by_name("test_factory_provider").unwrap();
        let elems = p.fetch();
        assert_eq!(elems[0].as_str(), Some("from factory"));
    }

    #[cfg(feature = "host")]
    #[test]
    fn test_factory_create_unknown_returns_none() {
        assert!(create_provider_by_name("__nonexistent__").is_none());
    }

    #[test]
    fn test_provider_init_path_is_root() {
        let p = GenericProvider::new("p", "P", |_| vec![]);
        assert_eq!(p.current_path(), "/");
    }

    #[test]
    fn test_provider_display_name_defaults_to_name() {
        let p = GenericProvider::new("myname", "My Name", |_| vec![]);
        assert_eq!(p.display_name(), "My Name");
        assert_eq!(p.name(), "myname");
    }

    #[test]
    fn default_has_editor_semantics_is_false() {
        let p = GenericProvider::new("p", "P", |_| vec![]);
        assert!(!p.has_editor_semantics());
    }

    /// Opting in has to be deliberate: the flag hands the host permission to
    /// mutate a provider's tree from a keypress, so a provider that says
    /// nothing must not get it.
    #[test]
    fn default_supports_structural_edit_is_false() {
        let p = GenericProvider::new("p", "P", |_| vec![]);
        assert!(!p.supports_structural_edit());
    }
}
