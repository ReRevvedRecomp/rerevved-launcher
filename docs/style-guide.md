# Style guide

These are the conventions for Rust, Svelte, TypeScript, CSS, interface text
and documentation.

## Layout

- `src-tauri/src/` holds the backend, one module per concern, including
  `folder`, `process`, `launch`, `profiles`, `settings`, `logs`, `probe`,
  `hostscript` and the `update` module. `busy`, `error`, `fsguard` and
  `tomlfile` are shared helpers. `commands.rs` and the `*_commands.rs` files
  expose them to the window as Tauri commands.
- `src/lib/` holds the Svelte components, one per file in `UpperCamelCase`,
  plus `api.ts`, the only place that calls `invoke`.
- `src/app.css` holds the colour and size tokens on `:root` and the shared
  element styles. `src/dev/mock.ts` is the browser preview backend.
- `licenses/` holds the terms of material from other projects that the exe
  bundles.

## Rust

- Return `crate::error::Result`. An `Error` message is shown to the player
  as is, so write it as a plain sentence that says what to do.
- Refuse an unsafe state before changing anything on disk. Never read or write
  through a junction or symbolic link where the game would refuse one.
- Put a `// SAFETY:` line before each `unsafe` block, saying why the call is
  sound.
- Keep unit tests in a `#[cfg(test)] mod tests` at the end of their module.
  Updater tests live in `src-tauri/src/update/tests.rs` with the fake release
  in `testkit.rs`.
- Keep the surrounding formatting. The repository does not run `rustfmt` as a
  check.

## Svelte and TypeScript

- Use Svelte 5 runes (`$state`, `$derived`, `$props`, `$effect`) and typed
  props. Keep a component's styles in its own `<style>` block.
- Call the backend only through `api.ts`, and keep the mock in
  `src/dev/mock.ts` in step with any changed command.
- Use the tokens in `app.css` rather than new colour values. The palette and
  the Options page styling come from ReRevved Tools and the game.
- Every page fits the fixed 900x600 window without scrolling.

## Interface text

- Use Title Case for labels, headings, buttons, tabs and dialog titles, as the
  game's own menus do: **Save Changes**, **Host with Script**. Short words
  such as a, an, and, or, to, in, with and from stay lowercase unless they
  start the label.
- Write messages, hints and errors as full sentences in sentence case.
- Name game settings by their F1 labels.

## Comments and prose

- Use plain ASCII and no semicolons. Prefer plain words to hyphenated
  compounds, except in identifiers, file names and fixed terms such as
  Anti-Aliasing.
- A comment explains a reason, a boundary or a source that the code cannot
  show. [Comments and prose](ai_agents/comments-and-prose.md) has the full
  checklist.
- Wrap documentation at about 80 columns. Tables, links and code may run
  longer.
