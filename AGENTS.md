# Lucent Obsidian fork

These instructions apply across the repository. Read the relevant crate guide before editing its files. Follow the user's explicit scope for the task.

## Before editing

- Check `git status -sb`, `git diff`, `git diff --cached` and `git remote -v`. Keep unrelated edits intact, including edits in files you also need. Stage only your changes. Avoid repository-wide formatting or cleanup.
- Identify the target. In this checkout, `origin` is the levox00 fork and `upstream` is Ayoub-Yone/Lucent-Obsidian. Check both the base and head of a PR. Look for an equivalent implementation before porting a change, especially after squash merges.
- Write down what success looks like and one adjacent behavior that must keep working. If several agents are involved, assign distinct files or responsibilities and test the combined result.

## Implement and verify

- For a bug, reproduce the trigger, explain the cause and add a regression test that fails before the fix when practical. If it requires a real desktop, record repeatable steps, expected behavior and what you observed.
- For a feature, check existing settings and entry points first. Reuse controls for the same decision. Cover cancellation, disabled states and behavior after restart when relevant.
- Keep changes in the owning module. Put unit tests near the behavior they protect. Avoid new dependencies unless they solve a concrete problem that the workspace cannot already handle.
- Use temporary profiles and synthetic fixtures for tests. Keep personal paths, screenshots, account data, tokens, database contents and logs out of commits and PR descriptions.
- Run the narrowest relevant tests first. After Rust changes, run `cargo test --locked --workspace` on Windows with the MSVC toolchain. Check `git diff --check` and the staged diff. For documentation-only changes, check links, paths and examples.
- Follow `.github/workflows/build.yml` for CI parity. The Windows Server exception for the Control Panel search test is specific to that environment. Report skipped checks and reasons.
- Cargo uses a shared target directory configured in `.cargo/config.toml`. Give concurrent worktrees separate `CARGO_TARGET_DIR` values and verify which binary you are testing.

## Delivery

- On the levox00 fork, a request to push accepted app changes to `main` also authorizes and requires a public signed GitHub release marked Latest and a local upgrade and launch of that same build. The user can opt out of either step. Documentation-only pushes, other branches and upstream PRs do not trigger this workflow.
- Before pushing, check the fork's latest release and existing tags. Use the requested version or default to the next unused patch version. Include the version bump in the push and tag the exact verified commit on `origin/main`. Never reuse a published version or move a release tag.
- Build from the clean pushed commit. Keep unrelated edits and temporary test overrides out of the package. Verify the signed assets before publishing and check the public feed and downloads afterwards. Install the verified installer locally. If publication is skipped, use a verified installer or build from the clean pushed source.
- Keep the previous executable and profile as a local rollback backup. After testing, leave the new build running from the normal install path, with the user's settings, shortcuts and startup preference intact. Verify the running path and binary hash because two builds can share a version number. Restore the backup if the upgrade fails, and report the failure.
- Keep development, local installation, pushes and releases within the requested scope. Do not mix fork-only settings, version bumps or these fork instructions into upstream feature PRs.
- After rebasing, review the complete diff against the updated base. Preserve independent upstream behavior and rerun affected tests. If the requested PR update rewrites history, use an explicit lease against the previously verified remote head. Never force-push `main`.
- For releases, match the version in `Cargo.toml` and `Cargo.lock` to the tag and commit. Use `scripts/build-release.ps1 -Sign`. Verify the packaged executable and downloaded SHA-256 checksum. Publish the installer, checksum, signature and `latest.json` together. Keep the fork updater, signing key and release feed out of upstream PRs.
- Before updating a user's installation, back up the active profile consistently, including SQLite WAL data. Use the normal in-place upgrade path. Verify the running executable, settings and visible dock on each expected screen.
- Summarize the result, tests, remaining uncertainty and any pending CI. For a UI change include a quick way to exercise it.
