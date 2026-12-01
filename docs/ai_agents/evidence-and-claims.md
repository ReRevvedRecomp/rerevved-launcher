# Evidence and claims

Use the narrowest evidence that answers the claim:

| Claim | Required evidence |
|---|---|
| The launcher edits or reads a setting | `settings.rs` and the game's own setting definition. |
| A command passes an argument or variable | `launch.rs` or `hostscript.rs` and their tests. |
| An update, revert or repair keeps files safe | The updater tests in `src-tauri/src/update/tests.rs`. |
| A page shows a state correctly | The page source and an interface preview at 900x600. |
| An update works against a real release | An update between two published releases. |
| The network check reads a router | A real `rexglue online-probe` run on that network. |
| A workflow runs or publishes an artifact | The workflow's triggers, commands and upload steps. |

Keep unit tests, the browser preview and real runs separate. The preview uses
the mock backend and proves layout only. A passing updater test uses a fake
release server and a temporary folder, not GitHub or a player's folder.

When reporting a change, name the files or tests supporting it, the checks
actually run, and any skipped or unavailable checks. Preserve negative
results and known limits. Do not claim builds, tests, downloads, launches or
runtime observations that were not performed.
