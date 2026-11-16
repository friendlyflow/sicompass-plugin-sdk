//! The plugin runtime in a real process: the channel survives `println!` and
//! children with inherited stdio, and the process ends when the app lets go.
#![cfg(all(unix, feature = "plugin"))]

use sicompass_sdk::plugin_ipc::{
    Message, PROTOCOL_VERSION, Request, Response, read_message, write_message,
};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

/// `target/<profile>/examples/stdio_plugin`, which `cargo test` builds; under
/// `cargo test --test plugin_process` it is built here first.
fn fixture() -> std::path::PathBuf {
    // With `build.build-dir` set in a cargo config the test runs from there, while cargo
    // still puts finished programs in the target folder.
    let exe = std::env::current_exe().unwrap();
    let target = std::env::var_os("CARGO_TARGET_DIR")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("target"));
    // The profile is the folder above the `deps` or `build` on the way to the
    // test: `debug/deps/<test>` until Rust 1.99,
    // `debug/build/<package>/<hash>/.../<test>` from 1.100. Inside the target
    // directory that is the outermost one below it. Outside it (a build-dir)
    // nothing bounds the search, so it is the innermost one.
    let is_deps_or_build = |a: &&std::path::Path| {
        matches!(
            a.file_name().and_then(|n| n.to_str()),
            Some("deps" | "build")
        )
    };
    let fallback = exe.parent().unwrap().parent().unwrap();
    let profile_dir = if exe.starts_with(&target) {
        exe.ancestors()
            .take_while(|a| *a != target.as_path())
            .filter(is_deps_or_build)
            .last()
            .and_then(|a| a.parent())
            .unwrap_or(fallback)
            .to_path_buf()
    } else {
        let profile = exe
            .ancestors()
            .find(is_deps_or_build)
            .and_then(|a| a.parent())
            .unwrap_or(fallback);
        target.join(profile.file_name().unwrap())
    };
    let path = profile_dir.join("examples").join("stdio_plugin");
    if !path.exists() {
        let cargo = std::env::var("CARGO").unwrap_or_else(|_| "cargo".into());
        let ok = Command::new(cargo)
            .args(["build", "--example", "stdio_plugin", "--features", "plugin"])
            .status()
            .unwrap()
            .success();
        assert!(ok, "building the fixture failed");
    }
    path
}

#[test]
fn the_channel_survives_stdout_and_children_and_ends_with_the_app() {
    let mut child = Command::new(fixture())
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let mut to = child.stdin.take().unwrap();
    let mut from = child.stdout.take().unwrap();

    match read_message(&mut from).unwrap() {
        Some(Message::Hello { protocol, .. }) => assert_eq!(protocol, PROTOCOL_VERSION),
        other => panic!("expected Hello, got {other:?}"),
    }
    let mut call = |id, request| {
        write_message(&mut to, &Message::Call { id, request }).unwrap();
        match read_message(&mut from).unwrap() {
            Some(Message::Reply {
                id: got, response, ..
            }) => {
                assert_eq!(got, id);
                response
            }
            other => panic!("expected a reply, got {other:?}"),
        }
    };
    assert_eq!(
        call(
            1,
            Request::ExecuteCommand {
                cmd: "read-stdin".into(),
                selection: String::new()
            }
        ),
        Response::Bool(true)
    );
    let Response::Ffon(blob) = call(2, Request::Fetch) else {
        panic!("expected FFON")
    };
    let page = sicompass_sdk::ffon::deserialize_binary(&blob);
    assert_eq!(
        page,
        vec![sicompass_sdk::FfonElement::new_str("child read []")],
        "the child found stdin empty"
    );

    // Closing the channel ends the process.
    drop(to);
    let start = Instant::now();
    let status = loop {
        if let Some(s) = child.try_wait().unwrap() {
            break s;
        }
        assert!(
            start.elapsed() < Duration::from_secs(5),
            "the plugin did not exit"
        );
        std::thread::sleep(Duration::from_millis(20));
    };
    assert!(status.success());
    let mut log = String::new();
    std::io::Read::read_to_string(&mut child.stderr.take().unwrap(), &mut log).unwrap();
    assert!(
        log.contains("stdout during new"),
        "println! went to the log: {log}"
    );
    assert!(log.contains("stdout during fetch"), "{log}");
    assert!(log.contains("child stdout"), "{log}");
}
