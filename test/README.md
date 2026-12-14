# Windows checks for Lucent Obsidian

## Memory

Run `powershell -NoProfile -File test\ram-sample.ps1 -Seconds 96 -Csv "$env:TEMP\lucent-before.csv"` with Lucent running. Use a fresh filename for each run. Omitting `-Csv` prints samples without saving them. The script observes the main process and leaves the dock, settings and Windows working set alone.

Compare the same interval after launch with the same build profile, display count, fullscreen state, music playback and widget activity. For idle cache comparisons, allow 60 seconds after the last interaction. Report the median of the remaining samples. Private resident memory is part of total resident memory. Private commit can include nonresident pages.

In Settings → About, the diagnostics summary shows image and DXGI CPU buffers. The exported JSON includes per-dock rendering resources and capture buffers under `lucentObsidian.buffers`. These are selected buffer capacities and logical texture sizes. They exclude driver overhead and can overlap other counters. Busy capture surfaces can be absent from a sample. Enabling `LUCENT_PERF` also records these counters in the local performance log.

### Repeated launches and popups

- In a temporary profile, pin a test `.lnk` that runs a short-lived helper with a marker argument and a temporary working directory. Launch it once to warm up the shell, then 20 times from the same dock. Check the helper's arguments and directory each time. Sample the main process's handle count after each exit. Registry handles should settle after warm-up instead of increasing with every launch.
- Play a track with two-line pop-out lyrics. Open a large widget, close it and reopen it immediately. Close it again and wait three seconds without stopping playback. The dock should keep its position, shrink back to its initial height and show both lines. Repeat on the top edge and at 125% scaling. Check the preview close button and context menu rows after resizing.
- For a DX12 renderer test, render a large capture, upload a smaller capture and inspect `GlassRenderer::memory_stats().blur_bytes` before presenting again. It should be zero until the next render rebuilds the blur textures. Repeat with alternating sizes and check that allocations settle after warm-up.

## Desktop and animation checks

Everything created for the Lucent Obsidian work of 2026-12-12 (performance + the six requested
changes) lives here, next to the app's own unit tests (those stay inside the modules they test,
per the project's convention).

| File | What it does |
| --- | --- |
| `genie-perf.ps1` | Measures the minimize / restore ("genie") animation: restarts the release build (found in `target\release`, else the `.cargo/config.toml` `target-dir`; `-Exe` overrides) with `LUCENT_PERF=1`, opens Paint, clicks its title-bar minimize button (the app's low-level mouse hook turns it into the genie), then summarises the frame gaps and the GPU calls of one run. `-Mode measure` runs it, `-Mode summary` only re-reads the log. `-Latency`/`-Vsync`/`-AppArgs` pass the A/B knobs (`LUCENT_GENIE_LATENCY`, `LUCENT_GENIE_VSYNC`, `--cpu-genie`). |
| `dock-behavior.ps1` | Checks the dock rule of item 3: with a normal window in front the bar stays, with a maximized one it leaves, back again when restored. Expected: `VISIBLE, VISIBLE, HIDDEN, VISIBLE`. |
| `dock-state.ps1` | Lists the app's top-level windows (class, rect, visibility) and prints which one is the dock. |
| `dock-thumbnail.ps1` | Shows a window through a DWM thumbnail (the dock presents with DirectComposition, which GDI screen captures miss — this tool exists to prove that, screenshots of the app's own UI are not reliable). |
| `PERFORMANCE.md` | The measurements, the diagnosis and the fix. |
| `*.png` | Captures taken while checking the items (not kept in the repository: run a script to take one). |

## The perf log

`LUCENT_PERF=1` makes the app append to `%APPDATA%\lucent-obsidian\perf.log`:

```
dock dock on NVIDIA GeForce RTX 5070 (DiscreteGpu) choice=Auto scanout=Some((4318, 12036))
genie renderer installed on NVIDIA GeForce RTX 5070 (DiscreteGpu, Dx12)
genie minimize style=Genie ms=920 win=(255,143)-(2303,1295)
genie funnel GPU ready in 12.2 ms (2034x1145)
genie gpu acquire=0.15ms submit=0.32ms present=0.65ms wait=false
genie frame 012 p=0.216 gap=16.5ms draw=0.74ms
genie run done asked_ms=920 frames=56 slow=0 worst_gap=17.3ms total=933ms
bar widgets=search,apps,media,hidden-tray,volume,clock
bar dock shown=true visible=true auto_hidden=false full=false peek=false frame=32x16 ... slide=0.00
dock dock render 16.3ms genie=true
```

Nothing is written unless the variable is set, and nothing is sent anywhere. `LUCENT_GENIE_LATENCY`
(1..3, the overlay's frames in flight) and `LUCENT_GENIE_VSYNC` (vsynced presents) exist for A/B runs.
