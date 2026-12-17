# Development

ReRevved Launcher is a Tauri 2 application: a Rust backend in `src-tauri/` and
a Svelte 5 front end in `src/`, built with Vite and TypeScript. Run commands
from the repository root.

## Prerequisites

Install Node.js 22 with npm and Rust for the host system. The
[CI workflow](../.github/workflows/ci.yml) pins `RUST_VERSION` and lists
the native Rust targets.

- Windows x64 needs the MSVC toolchain and Microsoft Edge WebView2 Runtime.
- On Ubuntu 24.04 x64 install `build-essential`, `pkg-config`,
  `libwebkit2gtk-4.1-dev`, `libayatana-appindicator3-dev`, `librsvg2-dev`
  and `libdbus-1-dev`.
- On Apple Silicon macOS install the Xcode command line tools.

`npm ci` and the first Cargo build download the dependencies pinned in
`package-lock.json` and `src-tauri/Cargo.lock`.

## Build and check

```powershell
npm ci
npm run check
npm run build
cargo test --locked --manifest-path src-tauri/Cargo.toml
npx tauri build --no-bundle
```

`npm run check` runs `svelte-check` over the front end. `npm run build` writes
`dist/`, which the Tauri context needs before `cargo test` can compile. The
executable in `src-tauri/target/release/` is `rerevved-launcher.exe` on Windows
and `rerevved-launcher` on Linux and macOS. Build output stays in `dist/`, `node_modules/` and `src-tauri/target/`.

`npx tauri dev` starts the application with hot reload. In that mode the game
folder is the debug build folder, so most pages report a missing game.

## Preview the interface

`npm run dev` serves the front end in a browser at `http://localhost:1420`.
Outside Tauri, `src/dev/mock.ts` stands in for the backend, so every page can
be checked without a game folder. Pick a scenario with `?s=<name>`:

| Scenario | Shows |
|---|---|
| `update` (default) | A newer release on Updates |
| `current` | The installed release is the newest |
| `manifest` | No `rerevved-release.json`, so updates are off |
| `nogame` | Game executable missing |
| `unix` | Linux and macOS controls without the Windows tools |
| `legacy` | Game installed without the native shader pack |
| `running` | The game is running |
| `busy` | An update in progress |
| `repair` | Check Files found a changed file |
| `netok` | Check Network finds the port open |
| `crash` | The last run did not finish |
| `odd` | A setting the launcher cannot edit |

The window is a fixed 900x600. Check a layout change at that size. The mock
does not exercise the backend, so a page that looks right in the browser is not
proof that its command works.

## Continuous integration

The [CI workflow](../.github/workflows/ci.yml) runs on pull requests and pushes
to `main`. It runs the commands in [Build and check](#build-and-check) on
Windows x64, Ubuntu x64 and macOS arm64 and uploads each executable as an
artifact. It checks the Rust host architecture and signs the macOS binary
with an ad hoc signature. It does not start the launcher or a game.

## Releases

Pushing a tag `v<version>` runs the
[release workflow](../.github/workflows/release.yml). It refuses the tag unless
`package.json`, `src-tauri/Cargo.toml` and `src-tauri/tauri.conf.json` all
declare that version. It calls the same CI workflow and waits for all three
builds before publishing the [platform binaries](../README.md#install) and
`rerevved-launcher-licenses.txt`, which joins the notices for all platforms.
Each file has a matching `.sha256` file.

### License notices

[Dependency licenses](../licenses/README.md) lists everything the executable
embeds. Before a release that changes `src-tauri/Cargo.lock`, regenerate the
Rust notices with [cargo-about](https://github.com/EmbarkStudios/cargo-about):

```powershell
cargo install cargo-about --locked
cargo fetch --locked --manifest-path src-tauri/Cargo.toml
cargo about generate --offline -c licenses/about.toml --manifest-path src-tauri/Cargo.toml licenses/about.hbs -o licenses/THIRD-PARTY-NOTICES.txt
```

The run fails when a crate uses a license missing from `accepted` in
`licenses/about.toml`. Check that license against GPL-3.0 before adding it.
When `package-lock.json` changes a package the executable bundles, copy its
license file again and update its version in the table.

## Pull requests

Contributions are GPL-3.0-only. Open pull requests against `main`. Do not
submit retail files, extracted assets, game logs, build output, credentials or
machine paths.

Read the [user guide](user-guide.md) and the [style guide](style-guide.md)
before changing behavior. Setting keys, choices, profile paths and launch
options belong to [ReRevved](https://github.com/ReRevvedRecomp/rerevved). Take
them from its source and documentation, never invent one. Keep dependency
versions pinned and review their licenses when changing them.

Run the [checks](#build-and-check). Explain the change, the checks run, and
what they do not cover. Passing tests are not proof that an update, a network
check or a launch works against a real release or router.

Commit subjects use `type: imperative summary`, at most 50 characters, with no
body or parentheses, a lowercase type and a lowercase opening verb.
