# Guidance for coding agents

Read these before changing the repository:

1. [Pull requests](../development.md#pull-requests): license, branch,
   commit, scope and review requirements.
2. [User guide](../user-guide.md): the behavior players rely on.
3. [Style guide](../style-guide.md): code, interface text and documentation
   style.
4. [Development](../development.md): tools, checks and the interface preview.
5. [Comments and prose](comments-and-prose.md) and
   [Evidence and claims](evidence-and-claims.md): editing and verification.
6. [Test authoring](test-authoring.md): coverage, fixtures and test scope.

The launcher edits a player's game folder. Check that a change is safe before
writing anything. Setting keys,
choices, profile paths and launch options come from ReRevved's source and
documentation. Do not invent one or pass a saved setting as a launch argument.

Do not start the built launcher or the game unless asked. Both open windows
and can change a real game folder.

Preserve unrelated work, source attribution and license files. Do not add
retail content, game logs, credentials, machine paths, private repository
references or session records.
