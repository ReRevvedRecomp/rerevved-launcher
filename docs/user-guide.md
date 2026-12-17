# User guide

[Install the launcher](../README.md#install) beside the game and start it.
The launcher reads `rerevved-release.json` in that folder to show the game
version. Without it the version shows as unknown and updates are off.

The launcher has two tabs. **Play** starts the game, and **Settings** holds the
**Game**, **Updates** and **Logs** sections. Windows also has **Online**.

## Play

- **Play** and **Host** start the game and close the launcher.
  **Host** passes `--online_host=true --live_sessions=true`, as the game's
  Host Game button does.
- **Join** takes a pasted code. A Discord code (`rr1.`) is passed as
  `--live_invite=<code>` for that launch only. A Friends' Code (`RXR1-`) is
  saved as `system_link_invite` in the profile's `rerevved.toml`, as F1 >
  Online > Invite Code saves it, and stays until you clear it there.
- **Profile** picks the profile passed as `--profile=<id>`. The **+** button
  creates one. The launcher remembers the selected profile and the names you
  create in `userdata/launcher.toml`.
- **Copy Settings and Saves from Default** starts a new profile as a copy of
  Default. Its first launch adds `--profile_copy_from_default=true`. Until
  then, **Settings > Game** cannot edit that profile, because a settings file
  would stop the game from copying.
- The launcher forgets **Launch Options** when it closes. The game keeps
  these arguments if it relaunches for Discord Join or Host Game. The
  profile's `rerevved.toml` stays unchanged. Xenos is the default renderer.
- On Windows, **Native Rendering (Experimental)** uses Direct3D 12 through
  Plume and needs the native shader pack. Graphics may be missing or stutter.
  For a performance report, enable **Detailed Native Logging** and reproduce
  the issue. This uses Info when Log Level is Default. Debug and Trace also
  work. After closing the game, select **Settings > Logs > Export** and
  review the archive before sharing it.

## Settings > Game

This section edits the active profile's `rerevved.toml`
(`userdata/rerevved.toml`, or `userdata/profiles/<id>/rerevved.toml`). It is
disabled while the game runs from this folder. Comments, key order and
unknown keys in the file are kept. A missing file is created when you select
**Save Changes**. Changes apply the next time the game starts.

The launcher writes these settings to the file and never passes them as launch
arguments. The game keeps the arguments of a Discord join or a Host Game
relaunch, so an argument would override F1 from then on.

| Setting | Key | Values |
|---|---|---|
| Fullscreen | `fullscreen` | true, false |
| Monitor | `monitor` | 0 (default) to 16 |
| Window Size | `window_size` | empty (game default), `1280x720`, `1600x900`, `1920x1080`, `2560x1440`, `3840x2160`, `maximized` |
| Aspect Ratio | `display_aspect` | `original`, `16:10`, `4:3`, `auto`, `21:9`, `32:9` |
| Render Resolution | `resolution_scale` | 0 (auto), 1 (default), 2, 3 |
| VSync | `vsync` | true, false |
| Upscaling | `present_effect` | `bilinear`, `cas`, `fsr`, `fsr2`, `fsr3` |
| Anti-Aliasing | `swap_post_effect` | `none`, `fxaa`, `fxaa_extreme` |
| Language | `game_language` | 1 English, 3 German, 4 French, 5 Spanish, 6 Italian |
| Button Icons | `button_icons` | `auto`, `xbox`, `playstation`, `keyboard` |
| Skip Intro | `skip_intro_movie` | true, false |

Render Resolution shows 640x480, 1280x960 and 1920x1440 when Aspect Ratio is
4:3, because the game renders that layout from 640x480. A value the launcher
cannot represent, such as a table, a dotted key or a choice the game does not
offer, is shown as text and left alone. Change it in F1 or the file.

## Settings > Online

The Windows game package includes the network check and hosting scripts.
Close the game and this folder's `rexglue.exe` before using them. Only one
check or script can run at a time. **Host** and **Join** on the Play tab
work independently of these tools.

- **Check Network** runs `rexglue.exe online-probe --json --port <port>` from
  the game folder, with no window, and stops it after 30 seconds. It shows the
  outside address when the router opened the port, or else the cause: no
  network, discovery switched off, no router answer, no free port, a shared
  provider address or a refusal. The
  port is the active profile's plain `online_host_port` in `rerevved.toml` when
  it is 1 to 65535, otherwise 30100. A `rexglue.exe` without the command shows
  "This game version has no network check."
- **Host with Script** is for when the check fails. It opens
  `host-online.cmd` in its own console window, with `-Port` when the profile
  uses another port and the profile in `REX_PROFILE`. The script runs the
  online server, then starts the game. It refuses a profile that was never
  played and a game folder on a network share.
- **Forwarded Port or VPN** opens `host-manual.cmd`, which runs the server
  only.

The launcher closes once either script starts.

## Settings > Updates

When the launcher starts, this section checks GitHub Releases and shows the
installed and newest stable version. **What's New** shows that version's notes,
with a link to the full release notes on GitHub. It needs
`rerevved-release.json` in the game folder. To get that file, install a release
archive for your platform by hand once.

- **Update** is refused while the game runs. It downloads the archive,
  checks its size and SHA-256, unpacks it into `.update/staged/`, checks every
  file against the manifest, then swaps files in through a journal. A failed or
  interrupted swap is undone the next time the launcher starts.
- A file the new release no longer has is removed only if you have not edited
  it. `userdata/`, `game/` and files named in neither manifest are never
  touched.
- The old files go to `.update/previous/<version>/`. **Revert** restores them
  until the next update. Only one previous version is kept.
- **Check Files** compares every release file with the installed manifest.
  **Repair** restores only the missing or changed ones from that version's
  archive.
- If the update replaces the launcher, select **Restart Launcher** to use the
  new version.

## Settings > Logs

- **Last Run** reads the last `Phase:` line of the newest log. `shutting down`
  means a normal end. An earlier phase (`guest launched`, `new game`,
  `new network game`, `new Game of the Week`, `loaded game case=...`) means the
  game stopped before it shut down. Other values are shown as they are.
- **Export** zips the newest three game logs (`rerevved_NNN.log` and its
  rotated `rerevved_NNN.K.log` pieces, newest launch first) from the active
  profile's `logs` folder into
  `log-export/rerevved-logs-<YYYYMMDD-HHMMSS>.zip` in the game folder and
  opens the export folder. The archive excludes settings, saves and screenshots.
- Logs normally hide your user name. **User Name May Appear** shows
  when the profile's `log_redact_user_folder` is set to anything but a plain
  `true`, when its `rerevved.toml` cannot be read, or when the
  `REX_LOG_REDACT_USER_FOLDER` environment variable is set to anything but
  `true`, `1` or `yes`. Check the files before you share them.
