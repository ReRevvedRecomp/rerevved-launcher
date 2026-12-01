# Test authoring

A test earns its place by catching a defect that no cheaper check catches.
Tests are Rust unit tests run by `cargo test`. The front end has no unit tests.
[Development](../development.md#preview-the-interface) covers checking pages in
the browser preview.

## When to add a test

Add the narrowest test that fails for a demonstrated defect or an uncovered
branch. Examples include a setting written with the wrong key or type, a saved
setting leaking into launch arguments, a file the updater must not touch, a
crash at one step of a swap, and a log name the game can write.

Test bytes on disk when keeping a file is the contract. Test the folder after
a failure as well as after success.

## When not to add a test

- Another test already reaches the same branch with the same assertions.
- Only a label or interface text changes.
- An earlier check refuses the fixture before the intended branch runs.
- The expected value is copied from the table under test. Write the expected
  key, type or line literally, as
  `each_curated_setting_writes_the_right_key_and_type` in `settings.rs` does.

## Choose the cheapest fixture

Pick the first level that can expose the defect:

1. Literal values passed to a pure function, such as argument building in
   `launch.rs`, result parsing in `probe.rs` or name parsing in `logs.rs`.
2. A `tempfile::TempDir` with a few files, such as `temp_config` in
   `settings.rs`, for reading and writing one file.
3. The updater environment in `src-tauri/src/update/tests.rs`: `env()` builds
   a game folder and two fake releases from `testkit.rs`, served by `FakeHttp`
   with no network.
4. A `Fuse` from `update/swap.rs` to crash or fail a swap at a chosen step,
   then a second updater run to check recovery.

Keep each mechanism covered once at its cheapest level, then keep one case
that shows its caller uses it.

## Boundaries

Tests never open the network, start `rerevved.exe`, `rexglue.exe` or a script,
or touch a real game folder. Keep every file they write under their temporary
folder. Tests that share process state, such as the `Busy` flag, must hold the
lock their module uses so they do not run at once.

Run `cargo test --locked --manifest-path src-tauri/Cargo.toml` after
`npm run build`. Report test results, preview checks and real runs separately,
following [Evidence and claims](evidence-and-claims.md).
