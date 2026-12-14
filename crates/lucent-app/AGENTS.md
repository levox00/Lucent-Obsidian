# Dock, widgets and desktop interactions

Apply the root guide and the checks relevant to the feature.

- Keep `main.rs` focused on event dispatch and coordination. Put testable transitions in the owning dock, widget or window module.
- Use the active theme, per-monitor size, DPI, text direction and motion preferences. Check long translated labels, hover targets and clipping. Test both normal and reduced motion without relying on the machine's animation settings.
- Prefer existing gestures and compact controls. Keep the closing action discoverable. Avoid stealing focus when showing desktop tiles or overlays.
- Drive redraws from changes, animation deadlines and new frames. Keep file decoding, network requests and blocking Windows calls off the UI thread.

## Regression checks

| Area | Verify |
| --- | --- |
| Tray and drag-and-drop | A valid drop acts once. Esc and releasing outside cancel without launching, losing or duplicating an item. Clicking and right-clicking still work at small and large sizes. |
| Desktop folders | Locks, grid spacing, automatic size and manual overrides survive restart. Hover respects magnification. Opening a second folder closes the first. Removing a tile leaves the real folder intact. |
| Music | Exercise play, pause, track changes and missing artwork or lyrics. Check the dock and floating player, including detaching and returning the widget. |
| Capture visibility | Verify manual disable, re-enable and automatic return to live glass after five minutes. Unrelated setting changes must not restart the timer. Distinguish the explicit `--snapshot` override. |
| Displays and games | Try a secondary screen left of the primary, different scaling and the affected dock edges. Start with one display covered, respect the other-screen preference, then exit fullscreen. Verify hit targets and Windows taskbar restoration on exit. |

For visibility issues, compare the actual window rectangles and visibility flags from `test/dock-state.ps1` with the monitor bounds and first-frame log. The script's summary can miss tall transparent windows. A process ID alone cannot confirm a visible dock. Read `test/README.md` before using interactive checks that restart Lucent or change focus.
