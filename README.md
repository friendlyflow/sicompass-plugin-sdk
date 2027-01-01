# sicompass-plugin-sdk

The official SDK for writing [Sicompass](https://github.com/friendlyflow/sicompass) providers (plugins).

This repo is the source of truth for the SDK. The main `sicompass` repo consumes
it as a dependency, the same way third-party plugin authors do.

## A plugin is a program

A Sicompass plugin is a program of its own. Sicompass starts it, one process per
tab it is open in, and talks to it over its stdin and stdout. It runs with the
user's rights, like any program they start, so it uses plain Rust: threads,
files, sockets, child processes and the network work the way they work
everywhere.

What a plugin asks Sicompass for is only what Sicompass knows: its settings, the
user's language, where the user stands with a paid tier, and the desktop (opening
a file or a URL, the trash, a browser sign-in).

Plugins used to be sandboxed WebAssembly components. That sandbox enforced
`plugin.json`'s permissions, at the price of a second copy of every plugin's
logic and a host function for every capability. A plugin process has no
sandbox. Its `permissions` say what it means to do, and the Store shows them,
with a line saying it runs as a program with the user's rights, before anyone
installs it.

## Crates

| Crate            | For                                         | Install                                 |
| ---------------- | ------------------------------------------- | --------------------------------------- |
| `sicompass-sdk`  | the data model, and writing a plugin        | `cargo add sicompass-sdk -F plugin`     |

(`sicompass-pdk`, the kit for the WASM plugins of Sicompass 0.2, is retired.)

`sicompass-sdk` builds three ways. With default features it is the full
host-side crate the app uses. With `default-features = false` it is the
portable data model: FFON, tags, timeline records, dashboard types. Add the
`plugin` feature for the `Plugin` trait and the runtime that serves it to
Sicompass. Add `system-fonts` to find the computer's fonts by family name
(`sicompass_sdk::fonts`), the lookup the app draws a canvas's `StyledText` with.

## What's in here

- `Provider` trait, command dispatch, navigation, FFON tree types
- Timeline / undo-redo entries
- Tag parsing, dashboard primitives, localization (Fluent)
- Platform helpers (trash, XDG / registry config locations)
- `plugin_ipc`: the protocol between Sicompass and a plugin process
- `plugin`: the `Plugin` trait, `main!`, and the plugin's side of the protocol
  (now 1.11: 1.9 added visual mode, an action on many rows at once, and files
  copied and deleted in the background, 1.10 the trash, to look in it, take
  files out and empty it, and 1.11 the meta row, which `m` shows and hides)
- `file_job`: copying, cutting, deleting and restoring files, and
  moving them out of the trash, on a thread of
  their own
- `fonts` (feature `system-fonts`): installed fonts by family name, with fonts
  of the same widths standing in, on Linux, macOS and Windows
- `package` and `tools/sicompass-plugin`: signed releases, one archive per platform

## Writing a plugin

```toml
[dependencies]
sicompass-sdk = { version = "0.9.1", default-features = false, features = ["plugin"] }
```

```rust
use sicompass_sdk::plugin::{Descriptor, FfonElement, Plugin};

struct Hello {
    path: String,
}

impl Plugin for Hello {
    fn new() -> Self {
        Hello { path: "/".into() }
    }

    fn describe(&self) -> Descriptor {
        Descriptor { name: "hello".into(), display_name: "hello".into(), ..Default::default() }
    }

    fn fetch(&mut self) -> Vec<FfonElement> {
        vec![FfonElement::new_str("hello")]
    }

    fn current_path(&self) -> &str {
        &self.path
    }

    fn set_current_path(&mut self, p: &str) {
        self.path = p.to_owned();
    }
}

sicompass_sdk::plugin::main!(Hello);
```

`main!` makes it the program. Its stdout is the channel to Sicompass, so the
runtime moves it aside before your code runs: `println!` lands in stderr, which
is Sicompass's log for your plugin, and programs you start never see the
channel. Sicompass waits for every answer on its UI thread, so it does not draw
while a call runs. Anything slower than a moment belongs on a thread of your
own, reported through `Plugin::poll`.

Build it, and install it where Sicompass looks, with a manifest beside it:

```sh
cargo build --release
mkdir -p ~/.config/sicompass/plugins/hello
cp target/release/hello ~/.config/sicompass/plugins/hello/plugin
```

```json
{
  "name": "hello",
  "displayName": "hello",
  "type": "process",
  "entry": "plugin",
  "version": "0.1.0",
  "permissions": {}
}
```

`entry` has no extension: Sicompass adds `.exe` on Windows. The plugins folder
is `~/.config/sicompass/plugins/` on Linux, `~/Library/Application
Support/sicompass/plugins/` on macOS and `%APPDATA%\sicompass\plugins\` on
Windows. A plugin installed by hand does not run until the user approves it: restart
Sicompass, open store, then programs, and press approve on its entry, which
shows what it declares first. Once approved, it is in the root list.

A release is one archive per platform, packed and signed with
`tools/sicompass-plugin` (`pack --bin <target>=<executable>` once per platform,
then `sign` and `verify`). The plugin repos' `scripts/release-plugin.sh` and
release workflow do all of it.

### Getting listed in the Store

Anyone can install a plugin by hand. Being listed in the Store, where people
find it and get its updates, needs Sicompass Cloud or Sicompass Commercial,
whether the plugin is free or not.

1. Publish your releases on GitHub, signed with the key from
   `sicompass-plugin keygen`.
2. In Sicompass, open store, then publish. With an active tier it offers
   submit a plugin: the name from your `plugin.json`, the repository as
   `owner/name`, and the public key `keygen` printed.
3. Your submission is reviewed by hand, in a GitHub issue you can follow from
   your plugins in the same place. A plugin must never lock away what people
   made with it, and must say which of its features are paid.
4. Once it is listed, every new release reaches the Store by itself.

If your tier lapses, your plugin stays listed, but its updates are paused at
the last release you made while it was active, until you renew.

### Other languages

The protocol is postcard over length-prefixed frames, defined by the Rust types
in `src/plugin_ipc`. Rust is the only supported language for now.

## Building from source

```bash
nix develop                               # optional, brings the toolchain
cargo test --all --features plugin,package
```

`examples/hello-plugin` is a complete small plugin to start from, and
`examples/canvas-plugin` a small game (a canvas, see `sicompass_sdk::canvas`).

## Releasing

Tags of the form `vX.Y.Z` trigger the release workflow, which runs the tests and
checks that the plugin half builds without the app's dependencies, then
publishes `sicompass-sdk` to crates.io.

**The workflow's crates.io token is currently invalid.** The publish step has
failed with `403 Forbidden: authentication failed` on v0.1.6, v0.2.0 and v0.3.0;
those releases went out via a local `cargo publish` instead. Fix the
`CARGO_REGISTRY_TOKEN` repository secret to make the automated path work.

## License

#### Open source license

If you are creating an open source application under a license compatible with
the GNU GPL license v3, you may use this project under the terms of the GPLv3.
See [LICENSE](LICENSE), which also describes the commercial license.
