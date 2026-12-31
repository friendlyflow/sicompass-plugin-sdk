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
