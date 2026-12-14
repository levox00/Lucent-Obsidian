# Settings, services and Windows integration

- Preserve existing settings keys, serialized names and user choices. Give new fields backward-compatible defaults. Exercise loading an older profile, saving it and reading it again. Check pins, layout order and monitor overrides when affected.
- Use temporary databases. When backing up an active SQLite database, use the online backup API or close it cleanly first. Copying only the database file can omit recent changes.
- Follow the existing translation path for each string. Dictionary keys use `i18n/translations.ts` and `i18n/locales/`. Native entries use `src/i18n/dict.rs` and `i18n/native.txt`. Cover all supported languages and preserve placeholders and column order.
- Keep provider requests bounded and demand-driven. Test timeouts, missing credentials, offline behavior and cancellation with fixtures. Avoid exposing account identifiers, authorization headers or payloads in diagnostics.
- Pair each Windows handle, hook, worker and capture resource with cleanup on failure, shutdown and recreation. Handle stale window IDs and changes to monitor coordinates, display mode or DPI.
- For capture changes, verify each screen has the correct background. Exercise switching modes, loss of desktop duplication, sleep and fullscreen recovery. Avoid capturing the dock into its own backdrop.
- Keep the Windows taskbar recovery path intact. Use an isolated environment for tests that change taskbar state, global hooks or startup behavior.
