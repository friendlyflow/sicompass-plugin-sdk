//! Moving, copying and deleting files in the background.
//!
//! The app hands a provider a [`FileJob`]: a list of [`FileStep`]s, each naming
//! its files by their absolute path, so the job does not depend on where the
//! user is by the time it runs. A [`FileJobRun`] does the steps on a thread of
//! its own, and the app asks every frame how far it is
//! ([`crate::Provider::take_file_job`]).
//!
//! - A step that fails is reported and the next one runs.
//! - A copy is made under a temporary name beside its place and renamed when it
//!   is complete, so a stopped copy never leaves half a file that looks whole.
//! - Nothing is written over: a copy or a restore onto a name that is taken
//!   fails, and a move gets another name.
//! - Only a [`FileStep::Purge`] deletes for good, and only what the trash lists.
//! - [`FileJobRun::stop`] ends it at the next step, or halfway through a copy,
//!   which is then taken away. What was finished stays: undoing that is a job of
//!   its own, made from what [`FileJobProgress::done`] says.

use crate::fs_snapshot;
use crate::timeline::FsSideEffect;
use serde::{Deserialize, Serialize};
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

/// How much of the deleted files one job keeps in memory for its undo, all
/// steps together. Past it an undo restores from the system trash, as it does
/// for one item over [`fs_snapshot::TRASH_SNAPSHOT_LIMIT_BYTES`].
pub const JOB_SNAPSHOT_BYTES: u64 = 64 * 1024 * 1024;

/// About how much one message of a job carries, so it stays well below what
/// the channel accepts. One step's snapshot is never split.
pub const JOB_MESSAGE_BYTES: usize = 16 * 1024 * 1024;

/// How long the sizes of what is to be copied may be added up before the copy
/// starts without a percentage.
const SIZING_BUDGET: Duration = Duration::from_secs(2);

/// How long a job that is let go is waited for, to take its temporary file away.
const STOP_GRACE: Duration = Duration::from_millis(1500);

/// A copied piece, between two looks at whether to stop.
#[cfg(any(target_os = "linux", target_os = "android"))]
const COPY_CHUNK: u64 = 8 * 1024 * 1024;

// ---------------------------------------------------------------------------
// The job and its progress
// ---------------------------------------------------------------------------

/// One thing a [`FileJob`] does. Every path is absolute.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum FileStep {
    /// Move `path` to the system trash, keeping a snapshot for the undo.
    Trash { path: String },
    /// Copy `from`, a folder with everything in it, to `to`.
    Copy { from: String, to: String },
    /// Copy `from` to `to`, then move `from` to the trash. `from` stays when the
    /// copy fails, and the copy goes when `from` cannot be moved.
    Cut { from: String, to: String },
    /// Put a deleted item back: a snapshot from [`FileDone::side_effect`].
    Restore { side_effect: Vec<u8> },
    /// Move `from` to `to`, to another disk too. The folders on the way to `to` are
    /// made, and when the name is taken it becomes `name (copy 1)`:
    /// [`FileDone::moved_to`] says where it is. `from` can be an item of the trash,
    /// with `trashed` its [`TrashItem::id`], or something inside one, without.
    Move {
        from: String,
        to: String,
        trashed: Option<String>,
    },
    /// Delete an item of the trash ([`TrashItem::id`] and [`TrashItem::file`]) for
    /// good. There is no undo. Refused for a file the trash does not list.
    Purge { id: String, file: String },
}

impl FileStep {
    /// The file the step is about, for a message.
    pub fn path(&self) -> String {
        match self {
            FileStep::Trash { path } => path.clone(),
            FileStep::Copy { from, .. }
            | FileStep::Cut { from, .. }
            | FileStep::Move { from, .. } => from.clone(),
            FileStep::Purge { file, .. } => file.clone(),
            FileStep::Restore { side_effect } => fs_snapshot::decode(side_effect)
                .as_ref()
                .and_then(original_path)
                .map(|p| p.to_string_lossy().into_owned())
                .unwrap_or_default(),
        }
    }

    /// About how many bytes it takes in a message.
    fn weight(&self) -> usize {
        match self {
            FileStep::Trash { path } => path.len(),
            FileStep::Copy { from, to } | FileStep::Cut { from, to } => from.len() + to.len(),
            FileStep::Restore { side_effect } => side_effect.len(),
            FileStep::Move { from, to, trashed } => {
                from.len() + to.len() + trashed.as_ref().map_or(0, String::len)
            }
            FileStep::Purge { id, file } => id.len() + file.len(),
        }
    }
}

/// Steps to do one after another, away from the app's own thread.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct FileJob {
    pub steps: Vec<FileStep>,
}

impl FileJob {
    /// The steps in pieces of about [`JOB_MESSAGE_BYTES`], for the channel.
    /// Always at least one, which is empty for a job without steps.
    pub fn split(self) -> Vec<FileJob> {
        let mut out = vec![FileJob::default()];
        let mut weight = 0;
        for step in self.steps {
            let w = step.weight();
            if weight > 0 && weight + w > JOB_MESSAGE_BYTES {
                out.push(FileJob::default());
                weight = 0;
            }
            weight += w;
            if let Some(last) = out.last_mut() {
                last.steps.push(step);
            }
        }
        out
    }
}

/// A step that was done.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileDone {
    /// Which step, by its place in the job.
    pub step: u32,
    /// What an undo needs, as [`fs_snapshot::encode`] writes it: the deleted
    /// item for a trash or a cut, empty for a copy, a restore or a purge. For a
    /// move it is the path the file got, see [`FileDone::moved_to`].
    pub side_effect: Vec<u8>,
}

impl FileDone {
    /// Where a [`FileStep::Move`] put the file.
    pub fn moved_to(&self) -> Option<&str> {
        std::str::from_utf8(&self.side_effect)
            .ok()
            .filter(|path| !path.is_empty())
    }
}

/// A step that was not done, and why.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileFailed {
    pub step: u32,
    pub reason: FileRefusal,
}

/// Why a step was not done. The app says it in the user's language.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum FileRefusal {
    PermissionDenied,
    /// There is nothing at that path.
    Missing,
    /// The name is taken, and nothing is written over.
    Exists,
    /// A folder cannot be copied into itself.
    IntoItself,
    NoSpace,
    /// The system's own words.
    Other(String),
}

impl FileRefusal {
    pub fn from_io(e: &std::io::Error) -> Self {
        match e.kind() {
            ErrorKind::PermissionDenied => FileRefusal::PermissionDenied,
            ErrorKind::NotFound => FileRefusal::Missing,
            ErrorKind::AlreadyExists => FileRefusal::Exists,
            ErrorKind::StorageFull => FileRefusal::NoSpace,
            _ => FileRefusal::Other(without_os_code(&e.to_string())),
        }
    }

    /// An error that crossed the app as text (the trash): its `(os error N)`,
    /// when it has one, says which error it was.
    pub fn from_text(text: &str) -> Self {
        let code = text
            .strip_suffix(')')
            .and_then(|t| t.rsplit_once("(os error "))
            .and_then(|(_, n)| n.parse::<i32>().ok());
        match code {
            Some(n) => Self::from_io(&std::io::Error::from_raw_os_error(n)),
            None => FileRefusal::Other(text.to_owned()),
        }
    }
}

fn without_os_code(text: &str) -> String {
    match text.rfind(" (os error ") {
        Some(at) => text[..at].to_owned(),
        None => text.to_owned(),
    }
}

/// How far a job is, and what it did since the last time it was asked.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileJobProgress {
    /// Steps behind it, the failed ones among them.
    pub finished: u32,
    /// How much of the copying is done, once its size is known.
    pub percent: Option<u8>,
    pub done: Vec<FileDone>,
    pub failed: Vec<FileFailed>,
    /// The job is over and everything it did has been taken. A step in neither
    /// list, ever, was not done because the job was stopped.
    pub ended: bool,
}

impl Default for FileJobProgress {
    /// Nothing more to come: what a provider without a job answers.
    fn default() -> Self {
        FileJobProgress {
            finished: 0,
            percent: None,
            done: Vec::new(),
            failed: Vec::new(),
            ended: true,
        }
    }
}

/// The system trash, which only the app reaches.
pub trait FileDesk: Send {
    /// Move `path` to the trash, so the user can get it back.
    fn trash(&self, path: &Path) -> Result<(), String>;
    /// Restore the most recently trashed item that was at `path`.
    fn restore(&self, path: &Path) -> Result<(), String>;
    /// What is in the trash, of every disk.
    fn trashed(&self) -> Result<Vec<TrashItem>, String> {
        Err("the trash cannot be listed here".to_owned())
    }
    /// The file of item `id` has left the trash: take away what the system noted
    /// about it.
    fn forget(&self, _id: &str) -> Result<(), String> {
        Ok(())
    }
}

/// One file or folder in the system trash.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct TrashItem {
    /// The system's own name for it, which stays the same while it is there.
    pub id: String,
    /// The name it had.
    pub name: String,
    /// The path it had, when that is known.
    pub original: Option<String>,
    /// When it was deleted, in seconds since 1970, when that is known.
    pub deleted: Option<i64>,
    /// Where it is now. The name in there can differ from [`TrashItem::name`].
    pub file: String,
    /// A folder. A link to one is not: what it points to is not in the trash.
    pub is_dir: bool,
    /// The bytes of a file. A folder's are not added up.
    pub size: Option<u64>,
}

// ---------------------------------------------------------------------------
// Running
// ---------------------------------------------------------------------------

#[derive(Default)]
struct State {
    finished: u32,
    done: Vec<FileDone>,
    failed: Vec<FileFailed>,
    ended: bool,
}

#[derive(Default)]
struct Shared {
    state: Mutex<State>,
    over: Condvar,
    stop: AtomicBool,
    copied: AtomicU64,
    /// Everything there is to copy. 0 while it is not known.
    to_copy: AtomicU64,
}

impl Shared {
    fn state(&self) -> std::sync::MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|p| p.into_inner())
    }

    fn stopped(&self) -> bool {
        self.stop.load(Ordering::Relaxed)
    }
}

/// A job running on its own thread. Dropping it stops it, and waits a moment
/// for it to clean up.
pub struct FileJobRun {
    shared: Arc<Shared>,
}

impl FileJobRun {
    pub fn start(job: FileJob, desk: Box<dyn FileDesk>) -> FileJobRun {
        let shared = Arc::new(Shared::default());
        let on_thread = shared.clone();
        let steps = job.steps.len();
        let spawned = std::thread::Builder::new()
            .name("file-job".into())
            .spawn(move || {
                // However the thread ends, the app must hear that it did.
                let _over = Over(on_thread.clone());
                run(&job, &*desk, &on_thread);
            });
        if let Err(e) = spawned {
            let mut state = shared.state();
            state.failed = (0..steps)
                .map(|step| FileFailed {
                    step: step as u32,
                    reason: FileRefusal::from_io(&e),
                })
                .collect();
            state.finished = steps as u32;
            state.ended = true;
        }
        FileJobRun { shared }
    }

    /// End it at the next chance. [`FileJobRun::take`] says when it has.
    pub fn stop(&self) {
        self.shared.stop.store(true, Ordering::Relaxed);
    }

    /// What happened since the last take, at most about
    /// [`JOB_MESSAGE_BYTES`] of it.
    pub fn take(&self) -> FileJobProgress {
        let total = self.shared.to_copy.load(Ordering::Relaxed);
        let copied = self.shared.copied.load(Ordering::Relaxed);
        let mut state = self.shared.state();
        let mut weight = 0;
        let mut n = 0;
        for d in &state.done {
            weight += d.side_effect.len();
            if n > 0 && weight > JOB_MESSAGE_BYTES {
                break;
            }
            n += 1;
        }
        let done: Vec<FileDone> = state.done.drain(..n).collect();
        FileJobProgress {
            finished: state.finished,
            percent: (total > 0).then(|| (copied.min(total) * 100 / total) as u8),
            done,
            failed: std::mem::take(&mut state.failed),
            ended: state.ended && state.done.is_empty(),
        }
    }

    /// Wait until it is over, or `limit` has passed. Whether it is over.
    pub fn wait(&self, limit: Duration) -> bool {
        let until = Instant::now() + limit;
        let mut state = self.shared.state();
        while !state.ended {
            let left = until.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return false;
            }
            state = self
                .shared
                .over
                .wait_timeout(state, left)
                .unwrap_or_else(|p| p.into_inner())
                .0;
        }
        true
    }
}

impl Drop for FileJobRun {
    fn drop(&mut self) {
        self.stop();
        self.wait(STOP_GRACE);
    }
}

struct Over(Arc<Shared>);

impl Drop for Over {
    fn drop(&mut self) {
        self.0.state().ended = true;
        self.0.over.notify_all();
    }
}

/// Why a step ended without being done.
enum Halt {
    Stopped,
    Failed(FileRefusal),
}

impl From<std::io::Error> for Halt {
    fn from(e: std::io::Error) -> Self {
        Halt::Failed(FileRefusal::from_io(&e))
    }
}

fn run(job: &FileJob, desk: &dyn FileDesk, shared: &Shared) {
    if let Some(bytes) = size_to_copy(job, shared) {
        shared.to_copy.store(bytes, Ordering::Relaxed);
    }
    let mut budget = JOB_SNAPSHOT_BYTES;
    let mut listed = Listed::default();
    for (i, step) in job.steps.iter().enumerate() {
        if shared.stopped() {
            return;
        }
        let outcome = do_step(step, i, desk, shared, &mut budget, &mut listed);
        let mut state = shared.state();
        match outcome {
            Ok(side_effect) => state.done.push(FileDone {
                step: i as u32,
                side_effect,
            }),
            Err(Halt::Stopped) => return,
            Err(Halt::Failed(reason)) => state.failed.push(FileFailed {
                step: i as u32,
                reason,
            }),
        }
        state.finished += 1;
    }
}

fn do_step(
    step: &FileStep,
    index: usize,
    desk: &dyn FileDesk,
    shared: &Shared,
    budget: &mut u64,
    listed: &mut Listed,
) -> Result<Vec<u8>, Halt> {
    match step {
        FileStep::Trash { path } => trash(&entry(path), desk, budget),
        FileStep::Copy { from, to } => {
            copy(&entry(from), &entry(to), index, shared)?;
            Ok(Vec::new())
        }
        FileStep::Cut { from, to } => {
            let (from, to) = (entry(from), entry(to));
            copy(&from, &to, index, shared)?;
            trash(&from, desk, budget).inspect_err(|_| remove(&to))
        }
        FileStep::Restore { side_effect } => {
            let Some(effect) = fs_snapshot::decode(side_effect) else {
                return Err(Halt::Failed(FileRefusal::Other("damaged snapshot".into())));
            };
            let Some(path) = original_path(&effect) else {
                return Err(Halt::Failed(FileRefusal::Missing));
            };
            if taken(path) {
                return Err(Halt::Failed(FileRefusal::Exists));
            }
            if let Some(item) = listed.same_as(&effect, desk)
                && rename_new(Path::new(&item.file), path).is_ok()
            {
                let _ = desk.forget(&item.id);
                return Ok(Vec::new());
            }
            fs_snapshot::restore(&effect, |p| desk.restore(p))
                .map_err(|e| Halt::Failed(FileRefusal::from_text(&e)))?;
            Ok(Vec::new())
        }
        FileStep::Move { from, to, trashed } => {
            let from = entry(from);
            let to = move_to(&from, Path::new(to), index, shared)?;
            // Across disks some of it can be left behind. Then it stays listed.
            if let Some(id) = trashed.as_ref().filter(|_| !taken(&from)) {
                let _ = desk.forget(id);
            }
            Ok(to.to_string_lossy().into_owned().into_bytes())
        }
        FileStep::Purge { id, file } => {
            if !listed.has(id, file, desk)? {
                return Err(Halt::Failed(FileRefusal::Missing));
            }
            purge(Path::new(file), shared)?;
            let _ = desk.forget(id);
            Ok(Vec::new())
        }
    }
}

/// What the trash holds, asked once for a job, at the first step that needs it.
#[derive(Default)]
struct Listed(Option<Result<Vec<TrashItem>, String>>);

impl Listed {
    fn items(&mut self, desk: &dyn FileDesk) -> &mut Result<Vec<TrashItem>, String> {
        self.0.get_or_insert_with(|| desk.trashed())
    }

    /// Whether the trash holds `file` as item `id`.
    fn has(&mut self, id: &str, file: &str, desk: &dyn FileDesk) -> Result<bool, Halt> {
        match self.items(desk) {
            Ok(items) => Ok(items.iter().any(|i| i.id == id && i.file == file)),
            Err(why) => Err(Halt::Failed(FileRefusal::from_text(why))),
        }
    }

    /// The newest item that was where the deleted one was, if it holds the same: the
    /// deleted one itself, which an undo takes out of the trash again.
    fn same_as(&mut self, effect: &FsSideEffect, desk: &dyn FileDesk) -> Option<TrashItem> {
        let path = original_path(effect)?.to_str()?;
        let items = self.items(desk).as_mut().ok()?;
        let at = (0..items.len())
            .filter(|&i| items[i].original.as_deref() == Some(path))
            .max_by_key(|&i| items[i].deleted)?;
        fs_snapshot::holds_same(effect, Path::new(&items[at].file)).then(|| items.remove(at))
    }
}

/// Move `from` to `wanted`, or to a name beside it that is free. Where it is now.
fn move_to(from: &Path, wanted: &Path, index: usize, shared: &Shared) -> Result<PathBuf, Halt> {
    std::fs::symlink_metadata(from)?;
    let Some(dir) = wanted.parent() else {
        return Err(Halt::Failed(FileRefusal::Missing));
    };
    std::fs::create_dir_all(dir)?;
    let to = free_name(wanted);
    match rename_new(from, &to) {
        Ok(()) => {}
        Err(e) if e.kind() == ErrorKind::CrossesDevices => {
            copy(from, &to, index, shared)?;
            // The copy is whole. What cannot be taken away stays there too.
            remove(from);
        }
        Err(e) => return Err(e.into()),
    }
    Ok(to)
}

/// `wanted` when nothing has that name, else the name with ` (copy N)` behind it.
fn free_name(wanted: &Path) -> PathBuf {
    let name = wanted.file_name().unwrap_or_default().to_string_lossy();
    let mut free = wanted.to_path_buf();
    let mut n = 0u32;
    while taken(&free) {
        n += 1;
        free = wanted.with_file_name(format!("{name} (copy {n})"));
    }
    free
}

/// Delete `path` for good, and never what a link in it points to.
fn purge(path: &Path, shared: &Shared) -> Result<(), Halt> {
    if shared.stopped() {
        return Err(Halt::Stopped);
    }
    let meta = match std::fs::symlink_metadata(path) {
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(()),
        other => other?,
    };
    if meta.is_dir() {
        may_empty(path, &meta);
        for child in std::fs::read_dir(path)? {
            purge(&child?.path(), shared)?;
        }
        Ok(std::fs::remove_dir(path)?)
    } else {
        may_remove(path, &meta);
        // On Windows a link to a folder goes as a folder does.
        std::fs::remove_file(path).or_else(|e| std::fs::remove_dir(path).map_err(|_| e))?;
        Ok(())
    }
}

/// A folder that is read-only, as some tools leave them, cannot be emptied.
#[cfg(unix)]
fn may_empty(path: &Path, meta: &std::fs::Metadata) {
    use std::os::unix::fs::PermissionsExt;
    let mode = meta.permissions().mode();
    if mode & 0o700 != 0o700 {
        let _ = std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode | 0o700));
    }
}

#[cfg(not(unix))]
fn may_empty(_path: &Path, _meta: &std::fs::Metadata) {}

/// Windows refuses to delete a read-only file.
#[cfg(windows)]
fn may_remove(path: &Path, meta: &std::fs::Metadata) {
    let mut rights = meta.permissions();
    if rights.readonly() && !meta.is_symlink() {
        #[allow(clippy::permissions_set_readonly_false)]
        rights.set_readonly(false);
        let _ = std::fs::set_permissions(path, rights);
    }
}

#[cfg(not(windows))]
fn may_remove(_path: &Path, _meta: &std::fs::Metadata) {}

fn trash(path: &Path, desk: &dyn FileDesk, budget: &mut u64) -> Result<Vec<u8>, Halt> {
    std::fs::symlink_metadata(path)?;
    let effect = fs_snapshot::snapshot_within(path, budget);
    desk.trash(path)
        .map_err(|e| Halt::Failed(FileRefusal::from_text(&e)))?;
    Ok(fs_snapshot::encode(&effect))
}

/// Where a snapshot's item was.
pub fn original_path(effect: &FsSideEffect) -> Option<&Path> {
    match effect {
        FsSideEffect::TrashedFile { original_path, .. }
        | FsSideEffect::TrashedDir { original_path, .. } => Some(original_path),
        FsSideEffect::RenameOnly { from, .. } => Some(from),
        FsSideEffect::None => None,
    }
}

/// `path` with the links on the way to it followed, and itself as it is:
/// deleting a link deletes the link.
fn entry(path: &str) -> PathBuf {
    let path = Path::new(path);
    match (path.parent(), path.file_name()) {
        (Some(dir), Some(name)) => {
            crate::fs_links::resolve_with(dir, |p| std::fs::read_link(p).ok()).join(name)
        }
        _ => path.to_path_buf(),
    }
}

/// Whether there is anything at `path`, a link to nowhere included.
fn taken(path: &Path) -> bool {
    std::fs::symlink_metadata(path).is_ok()
}

fn remove(path: &Path) {
    let _ = match std::fs::symlink_metadata(path) {
        Ok(m) if m.is_dir() => std::fs::remove_dir_all(path),
        Ok(_) => std::fs::remove_file(path),
        Err(_) => Ok(()),
    };
}

// ---------------------------------------------------------------------------
// Copying
// ---------------------------------------------------------------------------

fn copy(from: &Path, to: &Path, index: usize, shared: &Shared) -> Result<(), Halt> {
    let meta = std::fs::symlink_metadata(from)?;
    if taken(to) {
        return Err(Halt::Failed(FileRefusal::Exists));
    }
    let Some(dir) = to.parent() else {
        return Err(Halt::Failed(FileRefusal::Missing));
    };
    if meta.is_dir() && real(dir).starts_with(real(from)) {
        return Err(Halt::Failed(FileRefusal::IntoItself));
    }
    let part = dir.join(format!(".sicompass-{}-{index}.part", std::process::id()));
    remove(&part);
    let made = copy_tree(from, &part, shared).and_then(|()| {
        // Someone may have made it while this ran.
        if taken(to) {
            return Err(Halt::Failed(FileRefusal::Exists));
        }
        std::fs::rename(&part, to).map_err(Halt::from)
    });
    if made.is_err() {
        remove(&part);
    }
    made
}

fn real(path: &Path) -> PathBuf {
    std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf())
}

fn copy_tree(from: &Path, to: &Path, shared: &Shared) -> Result<(), Halt> {
    if shared.stopped() {
        return Err(Halt::Stopped);
    }
    let kind = std::fs::symlink_metadata(from)?.file_type();
    if kind.is_dir() {
        std::fs::create_dir(to)?;
        for child in std::fs::read_dir(from)? {
            let child = child?;
            copy_tree(&child.path(), &to.join(child.file_name()), shared)?;
        }
        keep_dir_mode(from, to);
        Ok(())
    } else if kind.is_symlink() {
        copy_link(from, to)
    } else if kind.is_file() {
        copy_file(from, to, shared)
    } else {
        // A pipe or a socket: reading one could wait forever.
        Err(Halt::Failed(FileRefusal::Other(
            "not a regular file".into(),
        )))
    }
}

/// A folder only its owner may open stays one. The owner keeps every right, so
/// the copy can be filled and taken away again.
#[cfg(unix)]
fn keep_dir_mode(from: &Path, to: &Path) {
    use std::os::unix::fs::PermissionsExt;
    if let Ok(meta) = std::fs::metadata(from) {
        let mode = (meta.permissions().mode() & 0o777) | 0o700;
        let _ = std::fs::set_permissions(to, std::fs::Permissions::from_mode(mode));
    }
}

#[cfg(not(unix))]
fn keep_dir_mode(_from: &Path, _to: &Path) {}

/// A link stays a link, so a folder that links to its own parent can be copied.
#[cfg(unix)]
fn copy_link(from: &Path, to: &Path) -> Result<(), Halt> {
    let target = std::fs::read_link(from)?;
    Ok(std::os::unix::fs::symlink(target, to)?)
}

/// Making a link on Windows needs a right most users do not have, so a link to
/// a file becomes the file.
#[cfg(not(unix))]
fn copy_link(from: &Path, to: &Path) -> Result<(), Halt> {
    if std::fs::metadata(from)?.is_dir() {
        return Err(Halt::Failed(FileRefusal::Other(
            "a link to a folder cannot be copied".into(),
        )));
    }
    std::fs::copy(from, to)?;
    Ok(())
}

/// In pieces, so a large file can be stopped. `io::copy` has the kernel do each
/// piece, which on btrfs and the like shares the data instead of writing it.
#[cfg(any(target_os = "linux", target_os = "android"))]
fn copy_file(from: &Path, to: &Path, shared: &Shared) -> Result<(), Halt> {
    use std::io::Read;
    let mut source = std::fs::File::open(from)?;
    let mut copy = std::fs::File::create_new(to)?;
    loop {
        if shared.stopped() {
            return Err(Halt::Stopped);
        }
        let n = std::io::copy(&mut (&mut source).take(COPY_CHUNK), &mut copy)?;
        if n == 0 {
            break;
        }
        shared.copied.fetch_add(n, Ordering::Relaxed);
    }
    copy.set_permissions(source.metadata()?.permissions())?;
    Ok(())
}

/// The system copies what `std` cannot (extended attributes, streams), so a
/// file goes in one piece and a stop waits for it.
#[cfg(not(any(target_os = "linux", target_os = "android")))]
fn copy_file(from: &Path, to: &Path, shared: &Shared) -> Result<(), Halt> {
    let n = std::fs::copy(from, to)?;
    shared.copied.fetch_add(n, Ordering::Relaxed);
    Ok(())
}

/// The bytes all copies together write, or `None` when adding them up takes
/// too long.
fn size_to_copy(job: &FileJob, shared: &Shared) -> Option<u64> {
    fn add(path: &Path, sum: &mut u64, until: Instant, shared: &Shared) -> Option<()> {
        if shared.stopped() || Instant::now() > until {
            return None;
        }
        let Ok(meta) = std::fs::symlink_metadata(path) else {
            return Some(());
        };
        if meta.is_dir() {
            for child in std::fs::read_dir(path).into_iter().flatten().flatten() {
                add(&child.path(), sum, until, shared)?;
            }
        } else if meta.is_file() {
            *sum += meta.len();
        }
        Some(())
    }
    let until = Instant::now() + SIZING_BUDGET;
    let mut sum = 0;
    for step in &job.steps {
        match step {
            FileStep::Copy { from, .. } | FileStep::Cut { from, .. } => {
                add(&entry(from), &mut sum, until, shared)?;
            }
            FileStep::Move { from, to, .. } if other_disk(&entry(from), Path::new(to)) => {
                add(&entry(from), &mut sum, until, shared)?;
            }
            _ => {}
        }
    }
    Some(sum)
}

/// Whether moving `from` to `to` has to copy it, where that can be told.
#[cfg(unix)]
fn other_disk(from: &Path, to: &Path) -> bool {
    use std::os::unix::fs::MetadataExt;
    let here = std::fs::symlink_metadata(from).ok().map(|m| m.dev());
    let there = to
        .ancestors()
        .skip(1)
        .find_map(|dir| std::fs::metadata(dir).ok())
        .map(|m| m.dev());
    here != there
}

#[cfg(not(unix))]
fn other_disk(_from: &Path, _to: &Path) -> bool {
    false
}

// ---------------------------------------------------------------------------
// Renaming
// ---------------------------------------------------------------------------

/// Rename `from` to `to`, never over something else. `std::fs::rename` replaces a
/// file of that name on Linux and macOS without a word. A change of case only is
/// allowed where the file system sees both as one name.
pub fn rename_new(from: &Path, to: &Path) -> std::io::Result<()> {
    if taken(to) && !same_entry(from, to) {
        return Err(ErrorKind::AlreadyExists.into());
    }
    std::fs::rename(from, to)
}

/// Whether two names that differ in case only are one entry. Two links to the same
/// data under different names are two entries, so the names have to agree as well.
fn same_entry(a: &Path, b: &Path) -> bool {
    let lower = |p: &Path| p.file_name().map(|n| n.to_string_lossy().to_lowercase());
    if a.parent() != b.parent() || lower(a) != lower(b) {
        return false;
    }
    let Some(dir) = a.parent() else {
        return false;
    };
    // On a file system that tells them apart, both are listed.
    let both = [a.file_name(), b.file_name()];
    let listed = std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| both.contains(&Some(e.file_name().as_os_str())))
        .count();
    listed < 2
}

#[cfg(test)]
#[path = "file_job/tests.rs"]
mod tests;
