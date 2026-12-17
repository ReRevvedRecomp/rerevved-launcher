<p align="center">
<img width="640" src="https://github.com/ReRevvedRecomp/rerevved/raw/main/res/rerevved_banner.png" alt="ReRevved banner">
</p>

<p align="center">
Launcher and updater for ReRevved on Windows, Linux and macOS.
</p>

<p align="center">
<a href="LICENSE"><img src="https://img.shields.io/badge/License-GPLv3-blue.svg" alt="License: GPL v3"></a>
<a href="https://github.com/ReRevvedRecomp/rerevved-launcher/actions/workflows/ci.yml"><img src="https://github.com/ReRevvedRecomp/rerevved-launcher/actions/workflows/ci.yml/badge.svg" alt="CI"></a>
<a href="https://discord.gg/j6VttvdnMD"><img src="https://img.shields.io/badge/Discord-Join-5865F2?logo=discord&amp;logoColor=white" alt="Join Discord"></a>
</p>

## Install

Use the launcher in your extracted game folder. For a separate
[download](https://github.com/ReRevvedRecomp/rerevved-launcher/releases),
choose the file for your system.

| System | Download | Game executable |
|---|---|---|
| Windows x64 with WebView2 | `rerevved-launcher.exe` | `rerevved.exe` |
| Linux x64 with GTK 3, WebKitGTK 4.1, xdg-utils and a D-Bus session | `rerevved-launcher-linux-x64` | `rerevved` |
| macOS on Apple Silicon | `rerevved-launcher-macos-arm64` | `rerevved` |

Place the file beside the game executable. On Linux and macOS, rename a
separate download to `rerevved-launcher`, then run `chmod +x rerevved-launcher`
and `./rerevved-launcher` from that folder. The macOS binary has an ad hoc
signature and is not notarized.

Updates need the `rerevved-release.json` in the game archive.

## Features

- **Play:** start the game with any profile, or host an online game.
- **Join:** paste a Discord or Friends' Code invite.
- **Profiles:** create profiles, optionally copying the settings and saves of
  Default.
- **Settings:** change display, language and intro settings without opening the
  game.
- **Updates:** update to the newest release, revert to the previous one, and
  repair changed files.
- **Online** (Windows only): check whether your router opens the online port, and start the
  host scripts when it does not.
- **Logs:** see how the last run ended and zip your newest logs for a bug report.

## Documentation

- [User guide](docs/user-guide.md): what each page does and which files it touches
- [Development](docs/development.md): prerequisites, builds, checks and pull requests
- [Documentation index](docs/README.md): everything else

## Support

Report bugs and request features in [GitHub issues](https://github.com/ReRevvedRecomp/rerevved-launcher/issues/new/choose), and ask for help on [Discord](https://discord.gg/j6VttvdnMD).

## Acknowledgements

- [Tauri](https://github.com/tauri-apps/tauri), [Svelte](https://github.com/sveltejs/svelte),
  [Vite](https://github.com/vitejs/vite), [toml_edit](https://github.com/toml-rs/toml),
  [Inter](https://github.com/rsms/inter) and [Lucide](https://github.com/lucide-icons/lucide).
  Their terms are in [Dependency licenses](licenses/README.md).

## License

<a href="LICENSE"><img src="https://upload.wikimedia.org/wikipedia/commons/9/93/GPLv3_Logo.svg" width="88" alt="GPLv3 License"></a>

ReRevved Launcher contains no game assets. It is an unofficial project and is
not affiliated with or endorsed by Firaxis Games, 2K or Take-Two Interactive.
Civilization Revolution and all other trademarks belong to their owners.
