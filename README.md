# Lucent Obsidian

A glass bar that replaces the Windows 10 and 11 taskbar (x64). It is the next version of [Lucent](https://github.com/Ayoub-Yone/Lucent), rewritten as one native Rust program: no WebView, no browser engine.

### [Download the Lucent Obsidian fork for Windows](https://github.com/levox00/Lucent-Obsidian/releases/latest)

1. On that page, under **Assets**, click `LucentObsidian_<version>_x64-setup.exe`.
2. Run it. If SmartScreen warns you (the app is not signed), click **More info**, then **Run anyway**.
3. The bar appears at the bottom of the screen. Press **Ctrl + Alt + Shift + R** at any time to get the Windows taskbar back.

[Join the Discord](https://discord.gg/y2U57CQ5CC) · [Support the project on Ko-fi](https://ko-fi.com/ayoubyone)

![The music player pulled off the bar, with live lyrics](docs/player.jpg)

## What it does

- **Music on the bar.** The bar takes the colours of the cover and moves with the sound. Pull the player off the bar to place it anywhere, stretch it, and show the synced lyrics.
- **Volume by scrolling.** Turn the wheel over an app's icon or over the music to change that app's volume only.
- **File Shelf.** Drop files on the bar to keep them one click away.
- **Games.** The bar hides in front of a game and gives its memory back while you play.
- **Your look.** Thirteen themes in glass, stone and plain colours, your own picture or GIF as the Start button or as an app's icon, a bar on any edge and on every screen.
- **Recipes.** In Settings → Modules & Recipes, save your current dock under **My recipes**. Apply or export a saved recipe, or import and apply a `.lucent-recipe.json` file.
- Pinned and open apps, search, calendar, weather, prayer times, system stats, clipboard history and the other widgets of Lucent.

![The themes of Lucent Obsidian](docs/themes.jpg)

## Coming from Lucent

Run the fork installer above. Lucent Obsidian takes the place of the old app and copies your settings, pinned apps, widgets and pictures on the first start. The old data stays in `%APPDATA%\lucent` as a backup.

If you installed Lucent with the `.msi` file, Windows asks for administrator rights to remove it.

Not in Lucent Obsidian yet: tray icons kept on the bar and custom CSS. [Lucent 2.1.6](https://github.com/Ayoub-Yone/Lucent/releases/tag/v2.1.6) stays available if you need them.

## Good to know

- Windows 10 or 11, 64-bit. Live glass needs Windows 10 version 2004 or later; older builds keep a frosted surface.
- **Ctrl + Alt + Shift + R** gives the Windows taskbar back at any time.
- **Switching out of a fullscreen game.** Press the Windows key, then click an already-open app on the Lucent bar on the same display. Since [v3.1.19](https://github.com/levox00/Lucent-Obsidian/releases/tag/v3.1.19), Lucent uses Windows mouse activation to hand focus to that window.
- Download new fork releases from this repository's Releases page. The in-app updater still uses the upstream Lucent Obsidian feed and verifies the upstream signature and SHA-256 hash before installing.
- No telemetry. Your data stays in `%APPDATA%\lucent-obsidian`.
- Lyrics are off by default: turning them on sends the title of the song that plays to [lrclib.net](https://lrclib.net).
- 14 languages, Arabic and Persian right to left.

## Verify the download

Each release's notes give the SHA-256 hash of the installer. To compare:

```powershell
Get-FileHash .\LucentObsidian_*_x64-setup.exe -Algorithm SHA256
```

## Build from source

Requirements: Windows 10 or 11 x64, Rust stable (MSVC), NSIS 3 for the installer.

```powershell
cargo test --workspace
cargo run --release -p lucent-app
powershell -ExecutionPolicy Bypass -File scripts\build-release.ps1
```

The build goes to `C:\BuildCache\lucent-optimized` (see `.cargo/config.toml`).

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

## License

[MIT](LICENSE). See [CREDITS.md](CREDITS.md).
