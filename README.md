# Lucent Obsidian

A glass bar that replaces the Windows 10 and 11 taskbar (x64). It is the next version of [Lucent](https://github.com/Ayoub-Yone/Lucent), rewritten as one native Rust program: no WebView, no browser engine.

This is the [levox00 fork](https://github.com/levox00/Lucent-Obsidian) of [Ayoub-Yone/Lucent-Obsidian](https://github.com/Ayoub-Yone/Lucent-Obsidian). The sections below describe the features and downloads available in this fork.

### [Download the Lucent Obsidian fork for Windows](https://github.com/levox00/Lucent-Obsidian/releases/latest)

1. On that page, under **Assets**, click `LucentObsidian_<version>_x64-setup.exe`.
2. Run it. If SmartScreen warns you (the app is not signed), click **More info**, then **Run anyway**.
3. The bar appears at the bottom of the screen. Press **Ctrl + Alt + Shift + R** at any time to get the Windows taskbar back.

[Join the Discord](https://discord.gg/y2U57CQ5CC) · [Support the project on Ko-fi](https://ko-fi.com/ayoubyone)

![The music player pulled off the bar, with live lyrics](docs/player.jpg)

## What it does

- **Music on the bar.** The bar takes the colours of the cover and moves with the sound. Drag the media widget from the bar onto the desktop to place the floating player. Locked widgets stay on the bar. You can also turn on **Settings → Music → Floating player** without a media widget. Enable **Show lyrics** for synced lines in the player when available. Right-click the player to close it and return any detached widget to the bar.
- **Volume by scrolling.** Turn the wheel over an app's icon or over the music to change that app's volume only.
- **Pin by dragging.** Drag shortcuts (`.lnk` or `.url`), programs (`.exe`) or folders from the desktop or Explorer onto the bar. Release at the insertion marker to pin them. Keep the originals in place so the pins can open them.
- **Tray icons.** Open Hidden icons and drag an icon between apps on the dock. Release at the insertion line, or press Esc to cancel. Drag it again to reorder it. Clicks still go to the tray app. Right-click for its menu or choose **Remove from the bar**. If the icon goes offline, its position is saved until it returns. For a compact icon beside the chevron, right-click an unpinned icon in Hidden icons and choose **Keep on the bar**.
- **Live folders.** Drag a folder from Explorer or right-click the bar and choose “Pin folder…”. Click its icon to browse the latest files and subfolders, sorted by modification time. Scroll for older items, click a file to open it or drag it to another app to copy it. “Open in Explorer” opens the current directory. Folder shortcuts still open in Explorer.
- **Desktop folders.** Pull a pinned directory away from the bar to place a tile on your desktop. Tiles stay behind your apps and leave the keyboard focus where it is. Each tile follows the theme of the dock on that screen and previews up to four recent items. Click to browse subfolders and open files or apps. Opening another tile, clicking ×, pressing Esc or clicking outside folds the first one back up. Game mode hides the tiles and releases their previews until you return.
  - Right-click to switch between **Content preview** and **Folder icon** or choose **Remove from desktop**. The original folder and dock pin stay intact. **Liquid Glass → Icons grow on hover** controls both dock icons and individual folder previews.
  - Drag a closed tile to move it or drop it back on the bar to remove it. Right-click and select **Lock this folder** or **Lock all folders** to prevent dragging. A dash means some folders are locked. Click it to lock the rest.
  - **Use grid** aligns unlocked tiles to the nearest free space on each monitor. Choose **Compact**, **Standard** or **Wide** in the same row or under **Dock & taskbar → Windows taskbar**. The grid starts off so existing positions stay unchanged.
  - **Folder size** follows the dock height on each screen by default. Drag the slider in any folder’s menu to set one size for all current and future tiles. Choose **Auto** to follow the dock again.
- **App groups.** Drag a dock app or an Explorer shortcut onto the center of another icon. Release when the highlight says “Create group” or “Add to group”. The line between icons means the app will stay separate. You can also right-click an app, choose “Create app group” and click a second app. Click the group to open it, then click an app to launch or activate it. Right-click a member to return it to the bar, or right-click the group to rename or ungroup it.
- **Move a grouped app.** Open its group and drag the icon to a new position inside the group, to an insertion line on the bar, or onto another app or group. When one app remains, it takes the group's place as a normal pin. Press Esc to cancel.
- **Floating groups.** Drag a group icon away from the bar toward the desktop, or right-click it and choose “Open as floating window”. The group stays pinned and the window remembers its position. Drag the window back to the bar, right-click it or use × to close it.
- **File Shelf.** Drop files directly on the shelf to keep them one click away.
- **Games.** The bar hides in front of a game and gives its memory back while you play.
- **Your look.** Thirteen themes in glass, stone and plain colours, your own picture or GIF as the Start button or as an app's icon, a bar on any edge and on every screen.
- **Recipes.** In Settings → Modules & Recipes, save your current dock under **My recipes**. Apply or export a saved recipe, or import and apply a `.lucent-recipe.json` file.
- Pinned and open apps, search, calendar, weather, prayer times, system stats, clipboard history and the other widgets of Lucent.

![The themes of Lucent Obsidian](docs/themes.jpg)

## Coming from Lucent

Run the fork installer above. Lucent Obsidian takes the place of the old app and copies your settings, pinned apps, widgets and pictures on the first start. The old data stays in `%APPDATA%\lucent` as a backup.

If you installed Lucent with the `.msi` file, Windows asks for administrator rights to remove it.

Custom CSS is still available in [Lucent 2.1.6](https://github.com/Ayoub-Yone/Lucent/releases/tag/v2.1.6).

## Good to know

- Windows 10 or 11, 64-bit. Live glass needs Windows 10 version 2004 or later; older builds keep a frosted surface.
- **Ctrl + Alt + Shift + R** gives the Windows taskbar back at any time.
- **Switching out of a fullscreen game.** Press the Windows key, then click an already-open app on the Lucent bar on the same display. Since [v3.1.19](https://github.com/levox00/Lucent-Obsidian/releases/tag/v3.1.19), Lucent uses Windows mouse activation to hand focus to that window.
- **Fork updates.** If you use v3.1.25 or earlier, install [the latest fork release](https://github.com/levox00/Lucent-Obsidian/releases/latest) manually once. Starting with v3.1.26, the button in **Settings → About → Updates** and the automatic checks use only `levox00/Lucent-Obsidian`. Lucent verifies the installer’s SHA-256, fork signature and signed version. The update signature is separate from Windows code signing.
- No telemetry. Your data stays in `%APPDATA%\lucent-obsidian`.
- Lyrics are off by default: turning them on sends the title of the song that plays to [lrclib.net](https://lrclib.net).
- **Visible in captures** shows the dock in screenshots and streams. Liquid Glass uses a still image while this setting is active. After five minutes it turns off automatically and live glass returns.
- 16 languages, including right-to-left layouts for Arabic and Persian.

## Verify the download

Each release's notes give the SHA-256 hash of the installer. To compare:

```powershell
Get-FileHash .\LucentObsidian_*_x64-setup.exe -Algorithm SHA256
```

## Build from source

For development, start with the [repository guide](AGENTS.md). Additional checks cover [dock interactions](crates/lucent-app/AGENTS.md), [settings and Windows integration](crates/lucent-core/AGENTS.md) and [rendering and memory](crates/lucent-render/AGENTS.md).

Requirements: Windows 10 or 11 x64, Rust stable (MSVC), NSIS 3 for the installer.

```powershell
cargo test --workspace
cargo run --release -p lucent-app
powershell -ExecutionPolicy Bypass -File scripts\build-release.ps1
```

The build goes to `C:\BuildCache\lucent-optimized` (see `.cargo/config.toml`).

### Publishing a fork update

The fork maintainer runs `scripts\build-release.ps1 -Sign` with the fork signing key. The script uses a locally installed Tauri CLI with `--app-version` support (tested with 2.12.2). Pass its path with `-TauriCli` if needed. The key can come from the maintainer's Windows-protected local store or the Tauri signing environment variables. Keep the private key outside the repository.

After verification, upload the installer, its `.sha256` and `.sig` files, and `latest.json` together to the matching stable `vX.Y.Z` release on this fork. An unsigned local build alone cannot supply an in-app update.

## Antivirus transparency

An unsigned installer is sometimes flagged by one or two antivirus heuristics. These are the sensitive system APIs the app uses, and why:

| API | Why |
|---|---|
| DXGI desktop duplication, `WDA_EXCLUDEFROMCAPTURE` | The glass shows what is behind the bar. Frames stay in memory, never saved or sent. |
| `SetWinEventHook` | Know which window comes to the front, to hide the bar in front of a fullscreen game. |
| `SetWindowsHookEx` (mouse, keyboard) | The window animation on Minimize, the Windows key and Alt+Tab. Keys are never recorded. |
| `SendInput` | Paste a clipboard item, media keys, the Windows key. |
| `AddClipboardFormatListener` | Clipboard history. Copies from password managers are ignored. |

The app never reads or writes another program's memory and injects no code.

## Contributors

Code in Lucent Obsidian came from these people, through pull requests:

[levox00](https://github.com/levox00) · [Torfiy](https://github.com/Torfiy) · [74benet](https://github.com/74benet) · [xzcrpw](https://github.com/xzcrpw) · [Rutra09](https://github.com/Rutra09) · [gomeslxy](https://github.com/gomeslxy) · [QJChen-CN](https://github.com/QJChen-CN)

## Thanks

To everyone who reported bugs and tested fixes on GitHub:

[antocaffa](https://github.com/antocaffa) · [Danat3](https://github.com/Danat3) · [danielc1304](https://github.com/danielc1304) · [DejaVuDarren](https://github.com/DejaVuDarren) · [dxrksin](https://github.com/dxrksin) · [F1nty-tech](https://github.com/F1nty-tech) · [gethetheh](https://github.com/gethetheh) · [IMMENSE-BUILDER](https://github.com/IMMENSE-BUILDER) · [Itsdawid14](https://github.com/Itsdawid14) · [knmaomao](https://github.com/knmaomao) · [Mete682](https://github.com/Mete682) · [mitoisgrowing](https://github.com/mitoisgrowing) · [ppholl](https://github.com/ppholl) · [SifouByte](https://github.com/SifouByte) · [tideter](https://github.com/tideter) · [TotallyNotSeif](https://github.com/TotallyNotSeif) · [worldwide22](https://github.com/worldwide22) · [xoteqh](https://github.com/xoteqh) · [zoyadzaka](https://github.com/zoyadzaka)

## License

[MIT](LICENSE). See [CREDITS.md](CREDITS.md).
