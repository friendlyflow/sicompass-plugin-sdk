use super::*;
use std::sync::mpsc;
use tempfile::TempDir;

/// The trash, simulated: a folder of its own. Nothing a test deletes ever reaches
/// the developer's real trash.
#[derive(Clone, Default)]
struct FakeDesk {
    kept: Arc<Mutex<Vec<(PathBuf, PathBuf)>>>,
    dir: Arc<Mutex<Option<TempDir>>>,
    refuse: Option<String>,
}

impl FileDesk for FakeDesk {
    fn trash(&self, path: &Path) -> Result<(), String> {
        if let Some(why) = &self.refuse {
            return Err(why.clone());
        }
        let mut dir = self.dir.lock().unwrap();
        let dir = dir.get_or_insert_with(|| TempDir::new().unwrap());
        let mut kept = self.kept.lock().unwrap();
        let to = dir.path().join(kept.len().to_string());
        std::fs::rename(path, &to).map_err(|e| e.to_string())?;
        kept.push((path.to_path_buf(), to));
        Ok(())
    }

    fn restore(&self, path: &Path) -> Result<(), String> {
        let mut kept = self.kept.lock().unwrap();
        let at = kept
            .iter()
            .rposition(|(orig, _)| orig == path)
            .ok_or("no matching item in the trash")?;
        let (orig, from) = kept.remove(at);
        std::fs::rename(from, orig).map_err(|e| e.to_string())
    }
}

fn s(p: impl AsRef<Path>) -> String {
    p.as_ref().to_string_lossy().into_owned()
}

fn names(dir: &Path) -> Vec<String> {
    let mut out: Vec<String> = std::fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    out.sort();
    out
}

/// Run `steps` to the end: what was done, and what failed.
fn run_all(steps: Vec<FileStep>, desk: &FakeDesk) -> (Vec<FileDone>, Vec<FileFailed>) {
    let job = FileJobRun::start(FileJob { steps }, Box::new(desk.clone()));
    assert!(job.wait(Duration::from_secs(20)));
    let (mut done, mut failed) = (Vec::new(), Vec::new());
    loop {
        let p = job.take();
        done.extend(p.done);
        failed.extend(p.failed);
        if p.ended {
            return (done, failed);
        }
    }
}

#[test]
fn a_folder_is_copied_whole_and_leaves_no_temporary_name() {
    let tmp = TempDir::new().unwrap();
    let from = tmp.path().join("a");
    std::fs::create_dir_all(from.join("sub")).unwrap();
    std::fs::write(from.join("x.txt"), "x").unwrap();
    std::fs::write(from.join("sub").join("y.txt"), "y").unwrap();
    let to = tmp.path().join("b");
    let steps = vec![FileStep::Copy {
        from: s(&from),
        to: s(&to),
    }];
    let (done, failed) = run_all(steps, &FakeDesk::default());
    assert_eq!((done.len(), failed.len()), (1, 0));
    assert_eq!(names(tmp.path()), ["a", "b"]);
    assert_eq!(
        std::fs::read_to_string(to.join("sub").join("y.txt")).unwrap(),
        "y"
    );
}

#[test]
fn a_copy_goes_over_nothing() {
    let tmp = TempDir::new().unwrap();
    std::fs::write(tmp.path().join("a"), "new").unwrap();
    std::fs::write(tmp.path().join("b"), "old").unwrap();
    let steps = vec![FileStep::Copy {
        from: s(tmp.path().join("a")),
        to: s(tmp.path().join("b")),
    }];
    let (done, failed) = run_all(steps, &FakeDesk::default());
    assert!(done.is_empty());
    assert_eq!(failed[0].reason, FileRefusal::Exists);
    assert_eq!(
        std::fs::read_to_string(tmp.path().join("b")).unwrap(),
        "old"
    );
}

#[test]
fn a_folder_does_not_go_into_itself() {
    let tmp = TempDir::new().unwrap();
    let a = tmp.path().join("a");
    std::fs::create_dir_all(a.join("in")).unwrap();
    let into = |to: PathBuf| FileStep::Copy {
        from: s(&a),
        to: s(to),
    };
    let steps = vec![into(a.join("a")), into(a.join("in").join("a"))];
    let (_, failed) = run_all(steps, &FakeDesk::default());
    assert_eq!(failed.len(), 2);
    assert!(failed.iter().all(|f| f.reason == FileRefusal::IntoItself));
    assert_eq!(names(&a), ["in"]);
    assert!(names(&a.join("in")).is_empty());
}

#[test]
fn a_failed_step_does_not_hold_up_the_next() {
    let tmp = TempDir::new().unwrap();
    std::fs::write(tmp.path().join("b"), "b").unwrap();
    let steps = ["a", "b"]
        .map(|n| FileStep::Trash {
            path: s(tmp.path().join(n)),
        })
        .to_vec();
    let (done, failed) = run_all(steps, &FakeDesk::default());
    assert_eq!(done[0].step, 1);
    assert_eq!(failed[0].step, 0);
    assert_eq!(failed[0].reason, FileRefusal::Missing);
    assert!(names(tmp.path()).is_empty());
}

#[test]
fn a_delete_comes_back_from_what_the_job_reported() {
    let tmp = TempDir::new().unwrap();
    let f = tmp.path().join("f");
    std::fs::write(&f, "content").unwrap();
    let desk = FakeDesk::default();
    let (done, _) = run_all(vec![FileStep::Trash { path: s(&f) }], &desk);
    assert!(!f.exists());
    let back = FileStep::Restore {
        side_effect: done[0].side_effect.clone(),
    };
    assert_eq!(back.path(), s(&f));
    // Something new took the name: it stays.
    std::fs::write(&f, "newer").unwrap();
    let (_, failed) = run_all(vec![back.clone()], &desk);
    assert_eq!(failed[0].reason, FileRefusal::Exists);
    assert_eq!(std::fs::read_to_string(&f).unwrap(), "newer");
    std::fs::remove_file(&f).unwrap();
    let (done, _) = run_all(vec![back], &desk);
    assert_eq!(done.len(), 1);
    assert_eq!(std::fs::read_to_string(&f).unwrap(), "content");
}

#[test]
fn a_cut_that_cannot_delete_leaves_the_original_and_no_copy() {
    let tmp = TempDir::new().unwrap();
    std::fs::write(tmp.path().join("a"), "a").unwrap();
    let desk = FakeDesk {
        refuse: Some("Permission denied (os error 13)".into()),
        ..Default::default()
    };
    let steps = vec![FileStep::Cut {
        from: s(tmp.path().join("a")),
        to: s(tmp.path().join("b")),
    }];
    let (done, failed) = run_all(steps, &desk);
    assert!(done.is_empty());
    #[cfg(target_os = "linux")]
    assert_eq!(failed[0].reason, FileRefusal::PermissionDenied);
    assert_eq!(failed.len(), 1);
    assert_eq!(names(tmp.path()), ["a"]);
}

/// The desk of a test that wants to stop a job between two known steps.
struct Gate(mpsc::Sender<()>, mpsc::Receiver<()>);

impl FileDesk for Gate {
    fn trash(&self, path: &Path) -> Result<(), String> {
        std::fs::remove_file(path).map_err(|e| e.to_string())?;
        self.0.send(()).unwrap();
        self.1.recv().unwrap();
        Ok(())
    }
    fn restore(&self, _path: &Path) -> Result<(), String> {
        Err("no".into())
    }
}

#[test]
fn a_stopped_job_says_what_it_did_and_leaves_the_rest() {
    let tmp = TempDir::new().unwrap();
    let paths = ["a", "b", "c"].map(|n| tmp.path().join(n));
    for p in &paths {
        std::fs::write(p, "x").unwrap();
    }
    let (reached_tx, reached) = mpsc::channel();
    let (go, go_rx) = mpsc::channel();
    let steps = paths
        .iter()
        .map(|p| FileStep::Trash { path: s(p) })
        .collect();
    let job = FileJobRun::start(FileJob { steps }, Box::new(Gate(reached_tx, go_rx)));
    reached.recv().unwrap();
    job.stop();
    go.send(()).unwrap();
    assert!(job.wait(Duration::from_secs(20)));
    let p = job.take();
    assert!(p.ended);
    assert_eq!(p.done.iter().map(|d| d.step).collect::<Vec<_>>(), [0]);
    assert!(p.failed.is_empty());
    assert_eq!(names(tmp.path()), ["b", "c"]);
}

#[test]
fn a_stopped_copy_leaves_nothing() {
    let tmp = TempDir::new().unwrap();
    let from = tmp.path().join("a");
    std::fs::create_dir(&from).unwrap();
    std::fs::write(from.join("x"), "x").unwrap();
    let to = tmp.path().join("b");
    let shared = Shared::default();
    shared.stop.store(true, Ordering::Relaxed);
    assert!(matches!(copy(&from, &to, 0, &shared), Err(Halt::Stopped)));
    assert_eq!(names(tmp.path()), ["a"]);
}

#[test]
fn a_job_shares_one_budget_for_its_snapshots() {
    let tmp = TempDir::new().unwrap();
    let f = tmp.path().join("f");
    std::fs::write(&f, vec![7u8; 100]).unwrap();
    let mut budget = 150;
    assert!(matches!(
        fs_snapshot::snapshot_within(&f, &mut budget),
        FsSideEffect::TrashedFile { .. }
    ));
    assert_eq!(budget, 50);
    assert!(matches!(
        fs_snapshot::snapshot_within(&f, &mut budget),
        FsSideEffect::RenameOnly { .. }
    ));
    assert_eq!(budget, 50);
}

#[test]
fn a_large_job_is_split_and_keeps_its_order() {
    let step = |n: u8| FileStep::Restore {
        side_effect: vec![n; JOB_MESSAGE_BYTES * 2 / 3],
    };
    let steps = vec![step(1), step(2), step(3)];
    let parts = FileJob {
        steps: steps.clone(),
    }
    .split();
    assert_eq!(parts.len(), 3);
    let back: Vec<FileStep> = parts.into_iter().flat_map(|p| p.steps).collect();
    assert_eq!(back, steps);
    assert_eq!(FileJob::default().split(), [FileJob::default()]);
}

#[cfg(unix)]
#[test]
fn links_stay_links_and_a_loop_ends() {
    let tmp = TempDir::new().unwrap();
    let from = tmp.path().join("a");
    std::fs::create_dir(&from).unwrap();
    std::os::unix::fs::symlink("..", from.join("up")).unwrap();
    let steps = vec![FileStep::Copy {
        from: s(&from),
        to: s(tmp.path().join("b")),
    }];
    let (done, _) = run_all(steps, &FakeDesk::default());
    assert_eq!(done.len(), 1);
    let link = std::fs::read_link(tmp.path().join("b").join("up")).unwrap();
    assert_eq!(link, Path::new(".."));
}

#[cfg(unix)]
#[test]
fn a_copy_keeps_who_may_open_it() {
    use std::os::unix::fs::PermissionsExt;
    let tmp = TempDir::new().unwrap();
    let from = tmp.path().join("a");
    std::fs::create_dir(&from).unwrap();
    std::fs::write(from.join("run"), "#!/bin/sh\n").unwrap();
    let mode = |p: &Path, m| std::fs::set_permissions(p, PermissionsExt::from_mode(m)).unwrap();
    mode(&from.join("run"), 0o750);
    mode(&from, 0o700);
    let to = tmp.path().join("b");
    let steps = vec![FileStep::Copy {
        from: s(&from),
        to: s(&to),
    }];
    run_all(steps, &FakeDesk::default());
    let of = |p: &Path| std::fs::metadata(p).unwrap().permissions().mode() & 0o777;
    assert_eq!((of(&to), of(&to.join("run"))), (0o700, 0o750));
}

#[test]
fn a_rename_goes_over_nothing() {
    let tmp = TempDir::new().unwrap();
    let (a, b) = (tmp.path().join("a"), tmp.path().join("b"));
    std::fs::write(&a, "a").unwrap();
    std::fs::write(&b, "b").unwrap();
    let e = rename_new(&a, &b).unwrap_err();
    assert_eq!(e.kind(), ErrorKind::AlreadyExists);
    assert_eq!(std::fs::read_to_string(&a).unwrap(), "a");
    assert_eq!(std::fs::read_to_string(&b).unwrap(), "b");
    rename_new(&a, &tmp.path().join("A")).unwrap();
    assert_eq!(names(tmp.path()), ["A", "b"]);
}

/// A trash that says what it holds: `files` and the notes about them in `info`, as on
/// Linux, all in a folder of the test's own.
#[derive(Clone)]
struct ListedDesk {
    items: Arc<Mutex<Vec<TrashItem>>>,
    dir: Arc<TempDir>,
    asked: Arc<AtomicU64>,
}

impl ListedDesk {
    fn new() -> Self {
        ListedDesk {
            items: Arc::default(),
            dir: Arc::new(TempDir::new().unwrap()),
            asked: Arc::default(),
        }
    }

    fn item(&self, name: &str) -> Option<TrashItem> {
        let items = self.items.lock().unwrap();
        items.iter().rev().find(|i| i.name == name).cloned()
    }
}

impl FileDesk for ListedDesk {
    fn trash(&self, path: &Path) -> Result<(), String> {
        let mut items = self.items.lock().unwrap();
        let at = items.len();
        let file = self.dir.path().join(format!("kept-{at}"));
        let is_dir = std::fs::symlink_metadata(path).unwrap().is_dir();
        std::fs::rename(path, &file).map_err(|e| e.to_string())?;
        items.push(TrashItem {
            id: format!("id-{at}"),
            name: path.file_name().unwrap().to_string_lossy().into_owned(),
            original: Some(s(path)),
            deleted: Some(at as i64),
            file: s(&file),
            is_dir,
            size: None,
        });
        Ok(())
    }

    fn restore(&self, _path: &Path) -> Result<(), String> {
        Err("not asked for".into())
    }

    fn trashed(&self) -> Result<Vec<TrashItem>, String> {
        self.asked.fetch_add(1, Ordering::Relaxed);
        Ok(self.items.lock().unwrap().clone())
    }

    fn forget(&self, id: &str) -> Result<(), String> {
        self.items.lock().unwrap().retain(|i| i.id != id);
        Ok(())
    }
}

fn run_listed(steps: Vec<FileStep>, desk: &ListedDesk) -> (Vec<FileDone>, Vec<FileFailed>) {
    let job = FileJobRun::start(FileJob { steps }, Box::new(desk.clone()));
    assert!(job.wait(Duration::from_secs(20)));
    let p = job.take();
    assert!(p.ended);
    (p.done, p.failed)
}

fn delete(path: &Path, desk: &ListedDesk) -> FileDone {
    let (mut done, _) = run_listed(vec![FileStep::Trash { path: s(path) }], desk);
    done.remove(0)
}

/// Nothing of a delete that was undone stays in the trash.
#[test]
fn an_undone_delete_leaves_the_trash() {
    let tmp = TempDir::new().unwrap();
    let desk = ListedDesk::new();
    let (file, dir) = (tmp.path().join("f"), tmp.path().join("d"));
    std::fs::write(&file, "content").unwrap();
    std::fs::create_dir_all(dir.join("sub")).unwrap();
    std::fs::write(dir.join("sub").join("x"), "x").unwrap();
    let steps = [delete(&file, &desk), delete(&dir, &desk)]
        .map(|d| FileStep::Restore {
            side_effect: d.side_effect,
        })
        .to_vec();
    desk.asked.store(0, Ordering::Relaxed);
    let (done, failed) = run_listed(steps, &desk);
    assert_eq!((done.len(), failed.len()), (2, 0));
    assert_eq!(std::fs::read_to_string(&file).unwrap(), "content");
    assert_eq!(names(&dir.join("sub")), ["x"]);
    assert!(desk.items.lock().unwrap().is_empty());
    assert!(names(desk.dir.path()).is_empty());
    assert_eq!(desk.asked.load(Ordering::Relaxed), 1, "listed once a job");
}

/// Another file of that name was deleted later: that one is left where it is.
#[test]
fn an_undo_takes_only_its_own_file_out_of_the_trash() {
    let tmp = TempDir::new().unwrap();
    let desk = ListedDesk::new();
    let file = tmp.path().join("f");
    std::fs::write(&file, "mine").unwrap();
    let mine = delete(&file, &desk);
    std::fs::write(&file, "other").unwrap();
    delete(&file, &desk);
    let back = FileStep::Restore {
        side_effect: mine.side_effect,
    };
    let (done, _) = run_listed(vec![back], &desk);
    assert_eq!(done.len(), 1);
    assert_eq!(std::fs::read_to_string(&file).unwrap(), "mine");
    let left = desk.item("f").unwrap();
    assert_eq!(std::fs::read_to_string(left.file).unwrap(), "other");
}

#[test]
fn a_file_goes_back_to_a_folder_that_has_gone() {
    let tmp = TempDir::new().unwrap();
    let desk = ListedDesk::new();
    let dir = tmp.path().join("a").join("b");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("f"), "f").unwrap();
    delete(&dir.join("f"), &desk);
    std::fs::remove_dir_all(tmp.path().join("a")).unwrap();
    let item = desk.item("f").unwrap();
    let step = FileStep::Move {
        from: item.file,
        to: item.original.unwrap(),
        trashed: Some(item.id),
    };
    let (done, _) = run_listed(vec![step], &desk);
    assert_eq!(done[0].moved_to(), Some(&*s(dir.join("f"))));
    assert_eq!(std::fs::read_to_string(dir.join("f")).unwrap(), "f");
    assert!(desk.item("f").is_none(), "the trash does not list it now");
}

/// Two of one name, and one that is there again: all three are kept.
#[test]
fn a_file_that_goes_back_replaces_nothing() {
    let tmp = TempDir::new().unwrap();
    let desk = ListedDesk::new();
    let file = tmp.path().join("f.txt");
    for text in ["1", "2"] {
        std::fs::write(&file, text).unwrap();
        delete(&file, &desk);
    }
    std::fs::write(&file, "now").unwrap();
    let steps = desk
        .trashed()
        .unwrap()
        .into_iter()
        .map(|i| FileStep::Move {
            from: i.file,
            to: s(&file),
            trashed: Some(i.id),
        })
        .collect();
    let (done, failed) = run_listed(steps, &desk);
    assert_eq!((done.len(), failed.len()), (2, 0));
    let text = |n: &str| std::fs::read_to_string(tmp.path().join(n)).unwrap();
    assert_eq!(text("f.txt"), "now");
    assert_eq!(text("f.txt (copy 1)"), "1");
    assert_eq!(text("f.txt (copy 2)"), "2");
}

/// Part of a trashed folder goes back on its own, and the rest stays an item.
#[test]
fn part_of_a_trashed_folder_moves_and_the_folder_stays() {
    let tmp = TempDir::new().unwrap();
    let desk = ListedDesk::new();
    let dir = tmp.path().join("photos");
    std::fs::create_dir_all(dir.join("2024")).unwrap();
    for n in ["a", "b"] {
        std::fs::write(dir.join("2024").join(n), n).unwrap();
    }
    delete(&dir, &desk);
    let item = desk.item("photos").unwrap();
    let inside = Path::new(&item.file).join("2024").join("a");
    let step = |from: &Path, to: &Path| FileStep::Move {
        from: s(from),
        to: s(to),
        trashed: None,
    };
    let back = dir.join("2024").join("a");
    let (done, _) = run_listed(vec![step(&inside, &back)], &desk);
    assert_eq!(done.len(), 1);
    assert_eq!(names(&dir.join("2024")), ["a"]);
    assert_eq!(names(&Path::new(&item.file).join("2024")), ["b"]);
    assert!(desk.item("photos").is_some());
    // And in again, which is its undo.
    run_listed(vec![step(&back, &inside)], &desk);
    assert_eq!(names(&Path::new(&item.file).join("2024")), ["a", "b"]);
}

#[test]
fn a_purge_deletes_what_the_trash_lists_and_nothing_else() {
    let tmp = TempDir::new().unwrap();
    let desk = ListedDesk::new();
    let (gone, real) = (tmp.path().join("gone"), tmp.path().join("real"));
    std::fs::create_dir_all(gone.join("sub")).unwrap();
    std::fs::write(gone.join("sub").join("x"), "x").unwrap();
    std::fs::write(&real, "real").unwrap();
    delete(&gone, &desk);
    let item = desk.item("gone").unwrap();
    let purge = |id: &str, file: &str| FileStep::Purge {
        id: id.to_owned(),
        file: file.to_owned(),
    };
    let steps = vec![
        purge(&item.id, &s(&real)),
        purge("other", &s(&real)),
        purge(&item.id, &item.file),
    ];
    let (done, failed) = run_listed(steps, &desk);
    assert_eq!(std::fs::read_to_string(&real).unwrap(), "real");
    assert_eq!(failed.iter().map(|f| f.step).collect::<Vec<_>>(), [0, 1]);
    assert_eq!(done.iter().map(|d| d.step).collect::<Vec<_>>(), [2]);
    assert!(names(desk.dir.path()).is_empty());
    assert!(desk.item("gone").is_none());
    // A desk that cannot list its trash has nothing to purge.
    let (_, failed) = run_all(vec![purge("a", &s(&real))], &FakeDesk::default());
    assert_eq!(failed.len(), 1);
    assert!(real.exists());
}

/// A link in the trash goes, what it points to stays, and a read-only folder is no
/// hindrance.
#[cfg(unix)]
#[test]
fn a_purge_follows_no_link_and_empties_a_read_only_folder() {
    use std::os::unix::fs::PermissionsExt;
    let tmp = TempDir::new().unwrap();
    let desk = ListedDesk::new();
    let (dir, real) = (tmp.path().join("dir"), tmp.path().join("real"));
    std::fs::create_dir_all(dir.join("locked")).unwrap();
    std::fs::create_dir(&real).unwrap();
    std::fs::write(real.join("keep"), "keep").unwrap();
    std::os::unix::fs::symlink(&real, dir.join("locked").join("link")).unwrap();
    std::fs::write(dir.join("locked").join("x"), "x").unwrap();
    let read_only = std::fs::Permissions::from_mode(0o555);
    std::fs::set_permissions(dir.join("locked"), read_only).unwrap();
    delete(&dir, &desk);
    let item = desk.item("dir").unwrap();
    let step = FileStep::Purge {
        id: item.id,
        file: item.file,
    };
    let (done, failed) = run_listed(vec![step], &desk);
    assert_eq!((done.len(), failed.len()), (1, 0));
    assert_eq!(names(&real), ["keep"]);
    assert!(names(desk.dir.path()).is_empty());
}

/// To another disk it is a copy, and then the original goes.
#[cfg(target_os = "linux")]
#[test]
fn a_move_to_another_disk_copies() {
    use std::os::unix::fs::MetadataExt;
    let here = TempDir::new().unwrap();
    let Ok(there) = TempDir::new_in("/dev/shm") else {
        return;
    };
    let disk = |d: &TempDir| std::fs::metadata(d.path()).unwrap().dev();
    if disk(&here) == disk(&there) {
        return;
    }
    let dir = here.path().join("dir");
    std::fs::create_dir(&dir).unwrap();
    std::fs::write(dir.join("x"), "x").unwrap();
    let to = there.path().join("new").join("dir");
    let step = FileStep::Move {
        from: s(&dir),
        to: s(&to),
        trashed: None,
    };
    let (done, _) = run_all(vec![step], &FakeDesk::default());
    assert_eq!(done[0].moved_to(), Some(&*s(&to)));
    assert_eq!(std::fs::read_to_string(to.join("x")).unwrap(), "x");
    assert!(names(here.path()).is_empty());
}
