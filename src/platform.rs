use std::collections::HashSet;
use std::path::PathBuf;
use std::process::Command;

// ---------------------------------------------------------------------------
// Config / home / cache directories
// ---------------------------------------------------------------------------

/// Returns `$XDG_CONFIG_HOME` on Linux, `~/Library/Application Support` on macOS,
/// `%APPDATA%` on Windows. Equivalent to `platformGetConfigHome()`.
pub fn config_home() -> Option<PathBuf> {
    #[cfg(target_os = "linux")]
    {
        if let Ok(xdg) = std::env::var("XDG_CONFIG_HOME")
            && !xdg.is_empty()
        {
            return Some(PathBuf::from(xdg));
        }
        home_dir().map(|h| h.join(".config"))
    }
    #[cfg(target_os = "macos")]
    {
        home_dir().map(|h| h.join("Library").join("Application Support"))
    }
    #[cfg(target_os = "windows")]
    {
        std::env::var("APPDATA").ok().map(PathBuf::from)
    }
    #[cfg(not(any(target_os = "linux", target_os = "macos", target_os = "windows")))]
    {
        home_dir().map(|h| h.join(".config"))
    }
}

/// Returns the user's home directory.
pub fn home_dir() -> Option<PathBuf> {
    #[cfg(target_os = "windows")]
    {
        std::env::var("USERPROFILE").ok().map(PathBuf::from)
    }
    #[cfg(not(target_os = "windows"))]
    {
        std::env::var("HOME").ok().map(PathBuf::from)
    }
}

/// Returns the user's cache directory.
pub fn cache_home() -> Option<PathBuf> {
    #[cfg(target_os = "linux")]
    {
        if let Ok(xdg) = std::env::var("XDG_CACHE_HOME")
            && !xdg.is_empty()
        {
            return Some(PathBuf::from(xdg));
        }
        home_dir().map(|h| h.join(".cache"))
    }
    #[cfg(target_os = "macos")]
    {
        home_dir().map(|h| h.join("Library").join("Caches"))
    }
    #[cfg(target_os = "windows")]
    {
        std::env::var("LOCALAPPDATA").ok().map(PathBuf::from)
    }
    #[cfg(not(any(target_os = "linux", target_os = "macos", target_os = "windows")))]
    {
        home_dir().map(|h| h.join(".cache"))
    }
}

/// Returns the user's XDG state directory.
/// - Linux: `$XDG_STATE_HOME` or `~/.local/state`
/// - macOS: `~/Library/Logs`
/// - Windows: `%LOCALAPPDATA%`
pub fn state_home() -> Option<PathBuf> {
    #[cfg(target_os = "linux")]
    {
        if let Ok(xdg) = std::env::var("XDG_STATE_HOME")
            && !xdg.is_empty()
        {
            return Some(PathBuf::from(xdg));
        }
        home_dir().map(|h| h.join(".local").join("state"))
    }
    #[cfg(target_os = "macos")]
    {
        home_dir().map(|h| h.join("Library").join("Logs"))
    }
    #[cfg(target_os = "windows")]
    {
        std::env::var("LOCALAPPDATA").ok().map(PathBuf::from)
    }
    #[cfg(not(any(target_os = "linux", target_os = "macos", target_os = "windows")))]
    {
        home_dir().map(|h| h.join(".local").join("state"))
    }
}

/// Per-user **data** directory: where content the user created and owns lives.
///
/// Deliberately not [`state_home`]. On macOS that resolves to `~/Library/Logs`,
/// which is right for the recall histories it was written for and wrong for
/// documents: the OS and every cleanup tool treat a log directory as
/// disposable. Documents belong in Application Support.
///
/// - Linux: `$XDG_DATA_HOME`, else `~/.local/share`
/// - macOS: `~/Library/Application Support`
/// - Windows: `%APPDATA%`
///
/// `None` when there is no usable home directory. A caller must treat that as
/// "nowhere to save", never as "an empty store".
pub fn data_home() -> Option<PathBuf> {
    #[cfg(target_os = "linux")]
    {
        if let Ok(xdg) = std::env::var("XDG_DATA_HOME")
            && !xdg.is_empty()
        {
            return Some(PathBuf::from(xdg));
        }
        home_dir().map(|h| h.join(".local").join("share"))
    }
    #[cfg(target_os = "macos")]
    {
        home_dir().map(|h| h.join("Library").join("Application Support"))
    }
    #[cfg(target_os = "windows")]
    {
        std::env::var("APPDATA").ok().map(PathBuf::from)
    }
    #[cfg(not(any(target_os = "linux", target_os = "macos", target_os = "windows")))]
    {
        home_dir().map(|h| h.join(".local").join("share"))
    }
}

/// Returns `~/.local/state/sicompass/` (or platform equivalent) for log files.
pub fn log_dir() -> Option<PathBuf> {
    app_state_dir()
}

/// Returns the user's Downloads directory.
pub fn downloads_dir() -> Option<PathBuf> {
    home_dir().map(|h| h.join("Downloads"))
}

// ---------------------------------------------------------------------------
// Sicompass config paths
// ---------------------------------------------------------------------------

/// The one directory segment every sicompass-owned path is namespaced under.
///
/// Follows the build profile, the same way the Start Menu registration and the
/// Vulkan validation layers already do: a release build is an installed app and
/// owns `sicompass`, a debug build is somebody's working copy and owns
/// `sicompass-dev`. So a build run out of `target/` gets a completely separate
/// config, state, data and cache tree, and can run beside an installed copy
/// without the two overwriting each other's `settings.json`, rolling log,
/// Chrome user-data-dir or plugin update staging directory.
///
/// To drive a build against production data, build it in release.
///
/// Plugins never see this. They reach the host's paths through [`plugins_dir`]
/// and [`main_config_path`], so they follow it automatically, and no WIT or ABI
/// change is involved.
pub const fn app_dir_name() -> &'static str {
    if cfg!(debug_assertions) {
        "sicompass-dev"
    } else {
        "sicompass"
    }
}

/// `<config_home>/<app_dir_name()>` — the root of everything the app owns.
///
/// Prefer this and its siblings over joining `"sicompass"` by hand, so a caller
/// cannot accidentally opt out of the dev/production split.
pub fn app_config_dir() -> Option<PathBuf> {
    config_home().map(|c| c.join(app_dir_name()))
}

/// `<data_home>/<app_dir_name()>` — documents the user created and owns.
pub fn app_data_dir() -> Option<PathBuf> {
    data_home().map(|d| d.join(app_dir_name()))
}

/// `<state_home>/<app_dir_name()>` — logs and recall histories.
pub fn app_state_dir() -> Option<PathBuf> {
    state_home().map(|s| s.join(app_dir_name()))
}

/// `<cache_home>/<app_dir_name()>` — regenerable caches.
pub fn app_cache_dir() -> Option<PathBuf> {
    cache_home().map(|c| c.join(app_dir_name()))
}

/// Returns `~/.config/sicompass/providers/` (or platform equivalent).
pub fn provider_config_dir() -> Option<PathBuf> {
    app_config_dir().map(|c| c.join("providers"))
}

/// Returns `~/.config/sicompass/providers/<name>.json`.
pub fn provider_config_path(name: &str) -> Option<PathBuf> {
    provider_config_dir().map(|d| d.join(format!("{name}.json")))
}

/// Returns `~/.config/sicompass/settings.json`.
pub fn main_config_path() -> Option<PathBuf> {
    app_config_dir().map(|c| c.join("settings.json"))
}

/// Returns `~/.config/sicompass/plugins/`.
pub fn plugins_dir() -> Option<PathBuf> {
    app_config_dir().map(|c| c.join("plugins"))
}

/// The environment variable listing plugin folders that this computer's
/// configuration provides, separated like `PATH`. See [`system_plugin_dirs`].
pub const PLUGIN_PATH_VAR: &str = "SICOMPASS_PLUGIN_PATH";

/// The plugin folders this computer's configuration provides, from
/// [`PLUGIN_PATH_VAR`], in order. Empty when it is unset.
///
/// The desicompass NixOS module sets it for its dev session, pointing at
/// plugins built from local checkouts. Each folder is laid out like
/// [`plugins_dir`]: one subfolder per plugin.
///
/// A plugin found here takes precedence over the user's copy of the same name,
/// is never changed by the Store, and runs without asking for approval:
/// whoever sets the session's environment can already replace sicompass
/// itself. It is no more confined than any other plugin.
pub fn system_plugin_dirs() -> Vec<PathBuf> {
    std::env::var_os(PLUGIN_PATH_VAR)
        .map(|v| split_plugin_path(&v))
        .unwrap_or_default()
}

/// The folders in one [`PLUGIN_PATH_VAR`] value, skipping empty entries (a
/// stray separator), which would otherwise mean the current directory.
fn split_plugin_path(value: &std::ffi::OsStr) -> Vec<PathBuf> {
    std::env::split_paths(value)
        .filter(|p| !p.as_os_str().is_empty())
        .collect()
}

// ---------------------------------------------------------------------------
// Filesystem helpers
// ---------------------------------------------------------------------------

/// Create all components of path (`mkdir -p`). Silently ignores existing dirs.
pub fn make_dirs(path: &std::path::Path) {
    let _ = std::fs::create_dir_all(path);
}

/// Atomically write `contents` to `path`: write a sibling temp file, then
/// `rename` it onto `path`. `rename` is atomic and replaces the destination on
/// both Unix and Windows, so a concurrent reader observes either the old file
/// or the new one in full — never a truncated or half-written file. This is
/// what `std::fs::write` cannot guarantee: it truncates the target first, so a
/// reader (or a second process doing a read-modify-write) can catch it empty.
///
/// The temp file lives in the target's own directory so the rename stays on
/// one filesystem, and its name embeds the process id so two processes writing
/// the same target do not collide on the scratch file. Returns `false`,
/// leaving any existing file untouched, if the path lacks a parent/filename or
/// any step fails.
pub fn atomic_write(path: &std::path::Path, contents: &str) -> bool {
    let (Some(dir), Some(name)) = (path.parent(), path.file_name()) else {
        return false;
    };
    let tmp = dir.join(format!(
        ".{}.tmp.{}",
        name.to_string_lossy(),
        std::process::id()
    ));
    if std::fs::write(&tmp, contents).is_err() {
        let _ = std::fs::remove_file(&tmp);
        return false;
    }
    if std::fs::rename(&tmp, path).is_err() {
        let _ = std::fs::remove_file(&tmp);
        return false;
    }
    true
}

/// Returns `"/"` on Unix, `"\\"` on Windows.
pub fn path_separator() -> &'static str {
    #[cfg(target_os = "windows")]
    {
        "\\"
    }
    #[cfg(not(target_os = "windows"))]
    {
        "/"
    }
}

pub fn is_windows() -> bool {
    cfg!(target_os = "windows")
}

// ---------------------------------------------------------------------------
// Open with default application
// ---------------------------------------------------------------------------

/// Open a file or URL with the system default application.
pub fn open_with_default(path: &str) -> bool {
    #[cfg(target_os = "linux")]
    {
        Command::new("xdg-open").arg(path).spawn().is_ok()
    }
    #[cfg(target_os = "macos")]
    {
        Command::new("open").arg(path).spawn().is_ok()
    }
    #[cfg(target_os = "windows")]
    {
        // `cmd /c start` interprets `&` in URLs as a command separator.
        // `rundll32 url.dll,FileProtocolHandler` passes the argument as a
        // single string to the shell's URL handler, preserving `&` intact.
        Command::new("rundll32")
            .args(["url.dll,FileProtocolHandler", path])
            .spawn()
            .is_ok()
    }
    #[cfg(not(any(target_os = "linux", target_os = "macos", target_os = "windows")))]
    {
        false
    }
}

/// Open a file with a specific application.
pub fn open_with(program: &str, file_path: &str) -> bool {
    #[cfg(target_os = "linux")]
    {
        Command::new(program).arg(file_path).spawn().is_ok()
    }
    #[cfg(target_os = "macos")]
    {
        // `open` hands the file to Launch Services and exits at once, so its
        // status says whether the application could be opened at all.
        Command::new("open")
            .args(["-a", program, file_path])
            .status()
            .is_ok_and(|s| s.success())
    }
    #[cfg(target_os = "windows")]
    {
        // `program` is the full path `get_applications` read from App Paths:
        // `CreateProcess` searches only PATH, never App Paths.
        Command::new(program).arg(file_path).spawn().is_ok()
    }
    #[cfg(not(any(target_os = "linux", target_os = "macos", target_os = "windows")))]
    {
        false
    }
}

// ---------------------------------------------------------------------------
// Installed applications
// ---------------------------------------------------------------------------

#[derive(Debug, Clone)]
pub struct Application {
    pub name: String,
    pub exec: String,
}

/// List installed applications. `exec` is what [`open_with`] takes.
/// - Linux: parses `.desktop` files from XDG application directories.
/// - macOS: scans `/Applications`, `~/Applications` and `/System/Applications`
///   (and one level of folders in each) for `.app` bundles. `exec` is the
///   bundle's path.
/// - Windows: enumerates `App Paths` under `HKLM` and `HKCU`. `exec` is the
///   program's full path, read from the key's default value.
pub fn get_applications() -> Vec<Application> {
    #[cfg(target_os = "linux")]
    {
        get_applications_linux()
    }
    #[cfg(target_os = "macos")]
    {
        get_applications_macos()
    }
    #[cfg(target_os = "windows")]
    {
        get_applications_windows()
    }
    #[cfg(not(any(target_os = "linux", target_os = "macos", target_os = "windows")))]
    {
        Vec::new()
    }
}

#[cfg(target_os = "linux")]
fn get_applications_linux() -> Vec<Application> {
    let dirs = application_dirs(
        std::env::var("XDG_DATA_HOME").ok().as_deref(),
        std::env::var("XDG_DATA_DIRS").ok().as_deref(),
        home_dir().as_deref(),
    );
    get_applications_from_dirs(&dirs)
}

/// XDG application directories in lookup order: `$XDG_DATA_HOME/applications`
/// first (a user entry overrides a system one), then `$XDG_DATA_DIRS`. Both fall
/// back to the defaults the basedir spec mandates when unset or empty.
///
/// Honouring `XDG_DATA_DIRS` is what makes this work on distributions that
/// install nothing under `/usr/share` (NixOS, Guix), where desktop entries are
/// reachable only through that variable. The historical hardcoded paths are
/// appended last so setups that never export the variables keep working.
///
/// Env values are passed in rather than read here so the ordering is testable
/// without mutating process environment.
#[cfg(target_os = "linux")]
fn application_dirs(
    data_home: Option<&str>,
    data_dirs: Option<&str>,
    home: Option<&std::path::Path>,
) -> Vec<PathBuf> {
    fn push(dirs: &mut Vec<PathBuf>, base: &str) {
        // The spec says relative entries are invalid and must be ignored.
        if base.is_empty() || !base.starts_with('/') {
            return;
        }
        let dir = PathBuf::from(base).join("applications");
        if !dirs.contains(&dir) {
            dirs.push(dir);
        }
    }

    let mut dirs: Vec<PathBuf> = Vec::new();

    match data_home.filter(|s| !s.is_empty()) {
        Some(xdg) => push(&mut dirs, xdg),
        None => {
            if let Some(h) = home {
                push(&mut dirs, &h.join(".local/share").to_string_lossy());
            }
        }
    }

    let dirs_var = data_dirs.filter(|s| !s.is_empty());
    for base in dirs_var.unwrap_or("/usr/local/share:/usr/share").split(':') {
        push(&mut dirs, base);
    }

    // Legacy fallbacks: harmless when already listed, and they keep a machine
    // with an unusual XDG_DATA_DIRS from losing its system-wide entries.
    push(&mut dirs, "/usr/local/share");
    push(&mut dirs, "/usr/share");
    if let Some(h) = home {
        push(&mut dirs, &h.join(".local/share").to_string_lossy());
    }

    dirs
}

/// Parse a single `.desktop` file's text content.
/// Returns `Some((name, exec))` if the entry is a valid, visible application,
/// or `None` if it should be excluded.
#[cfg(target_os = "linux")]
fn parse_desktop_file(content: &str) -> Option<(String, String)> {
    let mut name = String::new();
    let mut exec_raw = String::new();
    let mut no_display = false;
    let mut hidden = false;
    let mut type_app = false;
    let mut in_desktop_entry = false;

    for line in content.lines() {
        // Section headers
        if line.starts_with('[') {
            in_desktop_entry = line == "[Desktop Entry]";
            continue;
        }
        if !in_desktop_entry {
            continue;
        }

        if line.starts_with("Name=") && name.is_empty() {
            name = line[5..].to_owned();
        } else if line.starts_with("Exec=") && exec_raw.is_empty() {
            exec_raw = line[5..].to_owned();
        } else if line.starts_with("NoDisplay=") {
            no_display = &line[10..] == "true";
        } else if line.starts_with("Hidden=") {
            hidden = &line[7..] == "true";
        } else if line.starts_with("Type=") {
            type_app = &line[5..] == "Application";
        }
    }

    if !type_app || no_display || hidden || name.is_empty() || exec_raw.is_empty() {
        return None;
    }

    // Strip field codes character-by-character, matching the C version.
    // Codes: %f %F %u %U %d %D %n %N %i %c %k %v %m — skip the code + optional trailing space.
    let bytes = exec_raw.as_bytes();
    let mut clean: Vec<u8> = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 1 < bytes.len() {
            let code = bytes[i + 1];
            if matches!(
                code,
                b'f' | b'F'
                    | b'u'
                    | b'U'
                    | b'd'
                    | b'D'
                    | b'n'
                    | b'N'
                    | b'i'
                    | b'c'
                    | b'k'
                    | b'v'
                    | b'm'
            ) {
                i += 2;
                if i < bytes.len() && bytes[i] == b' ' {
                    i += 1;
                }
                continue;
            }
        }
        clean.push(bytes[i]);
        i += 1;
    }

    let exec = String::from_utf8_lossy(&clean).trim_end().to_string();
    if exec.is_empty() {
        return None;
    }

    Some((name, exec))
}

#[cfg(target_os = "linux")]
fn get_applications_from_dirs(dirs: &[PathBuf]) -> Vec<Application> {
    let mut apps = Vec::new();
    let mut seen_execs: HashSet<String> = HashSet::new();
    for dir in dirs {
        let Ok(entries) = std::fs::read_dir(dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if path.extension().and_then(|e| e.to_str()) != Some("desktop") {
                continue;
            }
            let Ok(content) = std::fs::read_to_string(&path) else {
                continue;
            };
            if let Some((name, exec)) = parse_desktop_file(&content) {
                if seen_execs.contains(&exec) {
                    continue;
                }
                seen_execs.insert(exec.clone());
                apps.push(Application { name, exec });
            }
        }
    }
    apps
}

// ---------------------------------------------------------------------------
// macOS: scan .app bundles
// ---------------------------------------------------------------------------

#[cfg(target_os = "macos")]
fn get_applications_macos() -> Vec<Application> {
    let mut apps = Vec::new();
    let mut seen_names: HashSet<String> = HashSet::new();

    // The system's own (TextEdit, Preview, and Utilities below it) live in
    // `/System/Applications` since macOS 10.15.
    let dirs: Vec<PathBuf> = {
        let mut v = vec![PathBuf::from("/Applications")];
        if let Some(h) = home_dir() {
            v.push(h.join("Applications"));
        }
        v.push(PathBuf::from("/System/Applications"));
        v
    };

    for dir in &dirs {
        let Ok(entries) = std::fs::read_dir(dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let name = entry.file_name();
            let name_str = name.to_string_lossy();
            if name_str.starts_with('.') {
                continue;
            }
            if name_str.ends_with(".app") {
                let display = name_str[..name_str.len() - 4].to_string();
                if seen_names.insert(display.clone()) {
                    apps.push(Application {
                        name: display,
                        exec: entry.path().to_string_lossy().into_owned(),
                    });
                }
            } else {
                // One level deep into subdirectories (e.g. /Applications/Utilities/)
                let sub_path = entry.path();
                if !sub_path.is_dir() {
                    continue;
                }
                let Ok(sub_entries) = std::fs::read_dir(&sub_path) else {
                    continue;
                };
                for sub_entry in sub_entries.flatten() {
                    let sub_name = sub_entry.file_name();
                    let sub_str = sub_name.to_string_lossy();
                    if sub_str.starts_with('.') || !sub_str.ends_with(".app") {
                        continue;
                    }
                    let display = sub_str[..sub_str.len() - 4].to_string();
                    if seen_names.insert(display.clone()) {
                        apps.push(Application {
                            name: display,
                            exec: sub_entry.path().to_string_lossy().into_owned(),
                        });
                    }
                }
            }
        }
    }
    apps
}

// ---------------------------------------------------------------------------
// Windows: enumerate App Paths registry key
// ---------------------------------------------------------------------------

#[cfg(target_os = "windows")]
fn get_applications_windows() -> Vec<Application> {
    use winreg::RegKey;
    use winreg::enums::*;

    const APP_PATHS: &str = "SOFTWARE\\Microsoft\\Windows\\CurrentVersion\\App Paths";

    let mut apps = Vec::new();
    let mut seen_names: HashSet<String> = HashSet::new();

    // The user's own installs first, then the machine's.
    for root in [HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE] {
        let Ok(key) = RegKey::predef(root).open_subkey(APP_PATHS) else {
            continue;
        };
        for sub_key_name in key.enum_keys().flatten() {
            // The default value is the program's full path. Only the shell
            // looks programs up in App Paths, `CreateProcess` does not, so an
            // entry without one could be listed but never started.
            let Some(exec) = key
                .open_subkey(&sub_key_name)
                .and_then(|k| k.get_value::<String, _>(""))
                .ok()
                .and_then(|v| app_path_program(&v))
            else {
                continue;
            };
            // Display name: strip .exe extension (case-insensitive)
            let display = if sub_key_name.to_ascii_lowercase().ends_with(".exe") {
                sub_key_name[..sub_key_name.len() - 4].to_string()
            } else {
                sub_key_name.clone()
            };
            if seen_names.insert(display.to_ascii_lowercase()) {
                apps.push(Application {
                    name: display,
                    exec,
                });
            }
        }
    }
    apps
}

/// The program an App Paths default value names, when it is there: the value
/// may be quoted and may hold `%VARIABLES%` (a `REG_EXPAND_SZ`).
#[cfg(any(target_os = "windows", test))]
fn app_path_program(value: &str) -> Option<String> {
    let path = expand_env_vars(value.trim().trim_matches('"'), |name| {
        std::env::var(name).ok()
    });
    (!path.is_empty() && std::path::Path::new(&path).is_file()).then_some(path)
}

/// `%NAME%` replaced by `lookup(NAME)`. A name with no value, and a `%` with
/// no partner, are kept as written, as Windows itself does.
#[cfg(any(target_os = "windows", test))]
fn expand_env_vars(s: &str, lookup: impl Fn(&str) -> Option<String>) -> String {
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(start) = rest.find('%') {
        out.push_str(&rest[..start]);
        let after = &rest[start + 1..];
        match after.find('%') {
            Some(end) => {
                let name = &after[..end];
                match (!name.is_empty()).then(|| lookup(name)).flatten() {
                    Some(value) => {
                        out.push_str(&value);
                        rest = &after[end + 1..];
                    }
                    None => {
                        // Keep the first `%`, and look again from the second:
                        // it may open a real variable.
                        out.push('%');
                        out.push_str(name);
                        rest = &after[end..];
                    }
                }
            }
            None => {
                out.push_str(&rest[start..]);
                rest = "";
            }
        }
    }
    out.push_str(rest);
    out
}

// ---------------------------------------------------------------------------
// bun executable discovery (Windows PATH injection)
// ---------------------------------------------------------------------------

/// On Windows, `bun` is installed to `%USERPROFILE%\.bun\bin\bun.exe`, but a
/// process started before that install (or from a shell whose PATH was cached)
/// won't see it. This prepends the bun bin directory to the current process'
/// PATH so `Command::new("bun")` works in child processes.
///
/// Idempotent (runs once per process). No-op on non-Windows.
/// Mirrors `getBunExecutable` in lib/lib_provider/src/provider.c:303-333.
pub fn ensure_bun_on_path() {
    #[cfg(target_os = "windows")]
    {
        use std::sync::OnceLock;
        static DONE: OnceLock<()> = OnceLock::new();
        DONE.get_or_init(|| {
            let Some(home) = home_dir() else {
                return;
            };
            let bun_dir = home.join(".bun").join("bin");
            if !bun_dir.join("bun.exe").exists() {
                return;
            }
            let existing = std::env::var_os("PATH").unwrap_or_default();
            let mut parts: Vec<std::ffi::OsString> = vec![bun_dir.into_os_string()];
            if !existing.is_empty() {
                parts.push(existing);
            }
            if let Ok(joined) = std::env::join_paths(parts) {
                // SAFETY: runs exactly once per process (guarded by `DONE`),
                // during early startup before any worker threads that might
                // concurrently read the environment are spawned.
                unsafe {
                    std::env::set_var("PATH", joined);
                }
            }
        });
    }
}

// ---------------------------------------------------------------------------
// Repository-relative asset resolution (superseded by `crate::assets`)
// ---------------------------------------------------------------------------

/// Resolve a repo-relative asset path to an absolute one.
///
/// Tries candidates in order:
///   1. `<CARGO_MANIFEST_DIR>/../../<rel>` — dev build
///   2. `<exe_dir>/<rel>`                  — release: resources alongside the exe
///   3. `<exe_dir>/../<rel>`               — release: resources one level up
///   4. `<cwd>/<rel>`                      — running from the repo root
///
/// Returns the first existing candidate, or the manifest-anchored path as a
/// last resort so that error messages point somewhere meaningful.
///
/// Candidate 1 is anchored on *this crate's* `CARGO_MANIFEST_DIR`, which on an
/// end-user machine points into `~/.cargo/registry` — the flaw that made the
/// whole approach need a `set_current_dir` in the app to make candidate 4 land.
#[deprecated(
    since = "0.4.0",
    note = "assets belong to the crate that owns them: `include_bytes!` them out of \
            your own `assets/` directory, publish them with `assets::register_bytes`, \
            and name them with an `asset:` URI. There is no runtime asset tree to \
            resolve against any more."
)]
pub fn resolve_repo_asset(rel: &str) -> std::path::PathBuf {
    let from_manifest = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .join(rel);
    if from_manifest.exists() {
        return from_manifest;
    }
    if let Ok(exe) = std::env::current_exe()
        && let Some(dir) = exe.parent()
    {
        let a = dir.join(rel);
        if a.exists() {
            return a;
        }
        let b = dir.join("..").join(rel);
        if b.exists() {
            return b;
        }
    }
    let cwd = std::path::PathBuf::from(rel);
    if cwd.exists() {
        return cwd;
    }
    from_manifest
}

// ---------------------------------------------------------------------------
// Tests — port of tests/lib_provider/test_provider_platform.c (10 tests)
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn expand_env_vars_replaces_known_names_and_keeps_the_rest() {
        let lookup = |name: &str| match name {
            "ProgramFiles" => Some("C:\\Program Files".to_owned()),
            "X" => Some("x".to_owned()),
            _ => None,
        };
        assert_eq!(
            expand_env_vars("%ProgramFiles%\\App\\app.exe", lookup),
            "C:\\Program Files\\App\\app.exe"
        );
        assert_eq!(expand_env_vars("no vars", lookup), "no vars");
        assert_eq!(expand_env_vars("a%unknown%b", lookup), "a%unknown%b");
        assert_eq!(expand_env_vars("50%%X%", lookup), "50%x");
        assert_eq!(expand_env_vars("100%", lookup), "100%");
        assert_eq!(expand_env_vars("%nope%X%", lookup), "%nopex");
    }

    /// Only a program that is there is listed: App Paths entries whose file is
    /// gone could be shown but never started.
    #[test]
    fn app_path_program_takes_a_quoted_path_that_exists() {
        let dir = tempfile::tempdir().unwrap();
        let exe = dir.path().join("app.exe");
        std::fs::write(&exe, "").unwrap();
        let exe = exe.to_string_lossy().into_owned();
        assert_eq!(app_path_program(&format!("\"{exe}\"")), Some(exe.clone()));
        assert_eq!(app_path_program(&exe), Some(exe));
        let gone = dir.path().join("gone.exe");
        assert_eq!(app_path_program(&gone.to_string_lossy()), None);
        assert_eq!(app_path_program(""), None);
        assert_eq!(
            app_path_program(&dir.path().to_string_lossy()),
            None,
            "a folder is not a program"
        );
    }

    /// The system's own applications (TextEdit, Preview) are offered, and each
    /// is opened by its bundle's path.
    #[cfg(target_os = "macos")]
    #[test]
    fn mac_applications_include_the_systems_own() {
        if !std::path::Path::new("/System/Applications/TextEdit.app").exists() {
            return;
        }
        let apps = get_applications();
        let textedit = apps
            .iter()
            .find(|a| a.name == "TextEdit")
            .expect("TextEdit listed");
        assert!(textedit.exec.ends_with("TextEdit.app"), "{}", textedit.exec);
        assert!(std::path::Path::new(&textedit.exec).is_dir());
    }

    #[test]
    fn test_home_dir_exists() {
        let h = home_dir();
        assert!(h.is_some(), "home_dir should return Some");
    }

    #[test]
    fn test_config_home_exists() {
        let c = config_home();
        assert!(c.is_some(), "config_home should return Some");
    }

    #[test]
    fn test_main_config_path_ends_with_settings_json() {
        let p = main_config_path().unwrap();
        assert!(p.to_string_lossy().ends_with("settings.json"));
    }

    #[test]
    fn test_main_config_path_contains_sicompass() {
        let p = main_config_path().unwrap();
        assert!(p.to_string_lossy().contains("sicompass"));
    }

    #[test]
    fn test_provider_config_dir_contains_providers() {
        let p = provider_config_dir().unwrap();
        assert!(p.to_string_lossy().contains("providers"));
    }

    #[test]
    fn test_provider_config_path() {
        let p = provider_config_path("filebrowser").unwrap();
        assert!(p.to_string_lossy().ends_with("filebrowser.json"));
    }

    #[test]
    fn plugin_path_splits_like_path_and_skips_empty_entries() {
        let sep = if cfg!(windows) { ";" } else { ":" };
        let value = format!("{sep}/a/plugins{sep}{sep}/b/plugins{sep}");
        assert_eq!(
            split_plugin_path(std::ffi::OsStr::new(&value)),
            [PathBuf::from("/a/plugins"), PathBuf::from("/b/plugins")]
        );
        assert!(split_plugin_path(std::ffi::OsStr::new("")).is_empty());
    }

    #[test]
    fn test_plugins_dir_contains_plugins() {
        let p = plugins_dir().unwrap();
        assert!(p.to_string_lossy().contains("plugins"));
    }

    /// These tests are themselves a debug build, so this is the half of the
    /// mapping that can actually be checked here; the release half is checked
    /// by the app's own release smoke test.
    #[test]
    fn app_dir_name_is_the_dev_name_under_a_debug_build() {
        const {
            assert!(
                cfg!(debug_assertions),
                "tests are built with debug assertions"
            )
        };
        assert_eq!(app_dir_name(), "sicompass-dev");
    }

    /// Every sicompass-owned path hangs off `app_dir_name()`, so nothing can be
    /// left behind in the production tree when a debug build runs.
    #[test]
    fn every_app_path_is_namespaced_by_app_dir_name() {
        let name = app_dir_name();
        for (label, dir) in [
            ("config", app_config_dir()),
            ("data", app_data_dir()),
            ("state", app_state_dir()),
            ("cache", app_cache_dir()),
        ] {
            let dir = dir.unwrap();
            assert_eq!(
                dir.file_name().unwrap().to_string_lossy(),
                name,
                "app_{label}_dir must end with app_dir_name()"
            );
        }
        // And the derived paths inherit it rather than re-joining by hand.
        for derived in [
            main_config_path().unwrap(),
            provider_config_dir().unwrap(),
            plugins_dir().unwrap(),
            log_dir().unwrap(),
        ] {
            assert!(
                derived.components().any(|c| c.as_os_str() == name),
                "{} is not under {name}",
                derived.display()
            );
        }
    }

    #[test]
    fn test_downloads_dir_ends_with_downloads() {
        let p = downloads_dir().unwrap();
        assert!(
            p.to_string_lossy().contains("Downloads") || p.to_string_lossy().contains("downloads")
        );
    }

    #[test]
    fn test_path_separator_not_empty() {
        assert!(!path_separator().is_empty());
    }

    #[test]
    fn test_make_dirs_creates_dir() {
        let tmp = tempfile::tempdir().unwrap();
        let nested = tmp.path().join("a").join("b").join("c");
        make_dirs(&nested);
        assert!(nested.exists());
    }

    #[test]
    fn test_atomic_write_creates_file() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("settings.json");
        assert!(atomic_write(&path, "{\"a\":1}"));
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "{\"a\":1}");
    }

    #[test]
    fn test_atomic_write_replaces_existing_and_leaves_no_temp() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("settings.json");
        std::fs::write(&path, "old contents").unwrap();
        assert!(atomic_write(&path, "new contents"));
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "new contents");
        // The scratch file must not survive a successful write.
        let leftover: Vec<_> = std::fs::read_dir(tmp.path())
            .unwrap()
            .filter_map(|e| e.ok())
            .filter(|e| e.file_name().to_string_lossy().contains(".tmp."))
            .collect();
        assert!(leftover.is_empty(), "temp file left behind: {leftover:?}");
    }
}

#[cfg(test)]
#[cfg(target_os = "linux")]
mod linux_tests {
    use super::*;
    use std::fs;

    fn desktop(body: &str) -> String {
        format!("[Desktop Entry]\n{}", body)
    }

    #[test]
    fn test_basic_valid_entry() {
        let content = desktop("Type=Application\nName=Foo\nExec=foo\n");
        let result = parse_desktop_file(&content);
        assert_eq!(result, Some(("Foo".into(), "foo".into())));
    }

    #[test]
    fn test_missing_type_filtered() {
        let content = desktop("Name=Foo\nExec=foo\n");
        assert_eq!(parse_desktop_file(&content), None);
    }

    #[test]
    fn test_wrong_type_filtered() {
        let content = desktop("Type=Link\nName=Foo\nExec=foo\n");
        assert_eq!(parse_desktop_file(&content), None);
    }

    #[test]
    fn test_hidden_true_filtered() {
        let content = desktop("Type=Application\nName=Foo\nExec=foo\nHidden=true\n");
        assert_eq!(parse_desktop_file(&content), None);
    }

    #[test]
    fn test_no_display_true_filtered() {
        let content = desktop("Type=Application\nName=Foo\nExec=foo\nNoDisplay=true\n");
        assert_eq!(parse_desktop_file(&content), None);
    }

    #[test]
    fn test_no_display_does_not_prevent_type_check() {
        // NoDisplay appears before Type — must still read all fields (no early break)
        let content = desktop("NoDisplay=true\nType=Application\nName=Foo\nExec=foo\n");
        assert_eq!(parse_desktop_file(&content), None);
    }

    #[test]
    fn test_action_section_ignored() {
        let content = "[Desktop Entry]\nType=Application\nName=Real\nExec=real\n\
                       [Desktop Action NewWindow]\nName=Shadow\nExec=shadow\n";
        let result = parse_desktop_file(content);
        assert_eq!(result, Some(("Real".into(), "real".into())));
    }

    #[test]
    fn test_fields_before_desktop_entry_ignored() {
        // Fields appearing before any section header are outside [Desktop Entry]
        let content =
            "Name=Ghost\nExec=ghost\n[Desktop Entry]\nType=Application\nName=Real\nExec=real\n";
        let result = parse_desktop_file(content);
        assert_eq!(result, Some(("Real".into(), "real".into())));
    }

    #[test]
    fn test_field_codes_stripped() {
        let content = desktop("Type=Application\nName=Foo\nExec=foo %f bar %U\n");
        let result = parse_desktop_file(&content);
        assert_eq!(result, Some(("Foo".into(), "foo bar".into())));
    }

    #[test]
    fn test_field_code_at_end_of_exec() {
        let content = desktop("Type=Application\nName=Foo\nExec=foo %f\n");
        let result = parse_desktop_file(&content);
        assert_eq!(result, Some(("Foo".into(), "foo".into())));
    }

    #[test]
    fn test_trailing_whitespace_trimmed() {
        let content = desktop("Type=Application\nName=Foo\nExec=foo   \n");
        let result = parse_desktop_file(&content);
        assert_eq!(result, Some(("Foo".into(), "foo".into())));
    }

    #[test]
    fn test_percent_percent_preserved() {
        // %% is not a known field code — should be kept as-is
        let content = desktop("Type=Application\nName=Foo\nExec=foo %%bar\n");
        let result = parse_desktop_file(&content);
        assert_eq!(result, Some(("Foo".into(), "foo %%bar".into())));
    }

    #[test]
    fn test_dedup_same_exec() {
        let tmp = tempfile::tempdir().unwrap();
        let a = tmp.path().join("a.desktop");
        let b = tmp.path().join("b.desktop");
        fs::write(
            &a,
            "[Desktop Entry]\nType=Application\nName=AppA\nExec=myapp\n",
        )
        .unwrap();
        fs::write(
            &b,
            "[Desktop Entry]\nType=Application\nName=AppB\nExec=myapp\n",
        )
        .unwrap();
        let apps = get_applications_from_dirs(&[tmp.path().to_path_buf()]);
        assert_eq!(apps.len(), 1, "duplicate exec should be deduplicated");
    }

    #[test]
    fn test_different_execs_both_included() {
        let tmp = tempfile::tempdir().unwrap();
        let a = tmp.path().join("a.desktop");
        let b = tmp.path().join("b.desktop");
        fs::write(
            &a,
            "[Desktop Entry]\nType=Application\nName=AppA\nExec=app-a\n",
        )
        .unwrap();
        fs::write(
            &b,
            "[Desktop Entry]\nType=Application\nName=AppB\nExec=app-b\n",
        )
        .unwrap();
        let apps = get_applications_from_dirs(&[tmp.path().to_path_buf()]);
        assert_eq!(apps.len(), 2);
    }

    // ---- application_dirs (XDG lookup order) -------------------------------

    fn dirs(data_home: Option<&str>, data_dirs: Option<&str>) -> Vec<String> {
        application_dirs(data_home, data_dirs, Some(std::path::Path::new("/home/u")))
            .iter()
            .map(|p| p.to_string_lossy().into_owned())
            .collect()
    }

    #[test]
    fn test_application_dirs_defaults_when_env_unset() {
        assert_eq!(
            dirs(None, None),
            [
                "/home/u/.local/share/applications",
                "/usr/local/share/applications",
                "/usr/share/applications",
            ]
        );
    }

    #[test]
    fn test_application_dirs_honours_xdg_data_dirs() {
        // NixOS-shaped: nothing under /usr, entries reachable only via the var.
        let got = dirs(
            None,
            Some("/run/current-system/sw/share:/nix/profile/share"),
        );
        assert_eq!(got[0], "/home/u/.local/share/applications");
        assert_eq!(got[1], "/run/current-system/sw/share/applications");
        assert_eq!(got[2], "/nix/profile/share/applications");
    }

    #[test]
    fn test_application_dirs_honours_xdg_data_home() {
        let got = dirs(Some("/custom/data"), None);
        // XDG_DATA_HOME wins the lookup order. ~/.local/share still appears as a
        // legacy fallback (the pre-XDG code always scanned it), just later.
        assert_eq!(got[0], "/custom/data/applications");
        let home_pos = got
            .iter()
            .position(|d| d == "/home/u/.local/share/applications");
        assert!(
            home_pos.is_some_and(|i| i > 0),
            "home dir should follow XDG_DATA_HOME: {got:?}"
        );
    }

    #[test]
    fn test_application_dirs_empty_vars_fall_back_to_defaults() {
        assert_eq!(dirs(Some(""), Some("")), dirs(None, None));
    }

    #[test]
    fn test_application_dirs_skips_relative_and_empty_entries() {
        let got = dirs(None, Some("/opt/share::relative/share:/usr/share"));
        assert!(got.contains(&"/opt/share/applications".to_string()));
        assert!(!got.iter().any(|d| d.contains("relative")));
    }

    #[test]
    fn test_application_dirs_deduplicates() {
        let got = dirs(None, Some("/usr/share:/usr/share:/usr/local/share"));
        let uniq: HashSet<&String> = got.iter().collect();
        assert_eq!(uniq.len(), got.len(), "duplicate dirs in {got:?}");
    }

    #[test]
    fn test_application_dirs_keeps_legacy_paths_as_fallback() {
        // An XDG_DATA_DIRS that omits /usr/share must not lose system entries.
        let got = dirs(None, Some("/run/current-system/sw/share"));
        assert!(got.contains(&"/usr/share/applications".to_string()));
        assert!(got.contains(&"/usr/local/share/applications".to_string()));
    }
}
