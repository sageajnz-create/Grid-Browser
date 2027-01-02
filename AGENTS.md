# Grid Browser Workspace Rules

## Post-Fix Workflow (Required)
After implementing any fix or change in this repository:
1. Bump the version in `Cargo.toml` and `docs/index.html` (patch bump `vX.Y.Z+1` unless a minor/major bump is warranted), and let `cargo test` sync `Cargo.lock`.
2. Run `cargo test` and verify both `grid` and `grid-setup` test suites pass.
3. Check whether `grid` is currently running (`Get-Process -Name "grid" -ErrorAction SilentlyContinue`).
   - If it is **not** running, rebuild the registered release binaries with `cargo build --release --bin grid` and `cargo build --release --bin grid-setup` (Windows `GridHTML` launches `target\release\grid.exe`).
   - If it **is** running and locking the binary, notify the user instead of force-killing it.
4. Check `git status -s` and `git diff -w --stat` to confirm only intended files changed.
5. Stage the intended files, commit with a concise descriptive message, create an annotated `vX.Y.Z` tag summarizing the changes, and push both the current branch and the `vX.Y.Z` tag (`git push origin <branch>` and `git push origin vX.Y.Z`) so GitHub Releases & auto-update ship automatically to all installs.
6. Watch the triggered `Release` GitHub Actions workflow (`release.yml`) for `vX.Y.Z` and ping the user when the release is ready:
   - Locate the run with `gh run list --workflow release.yml --branch vX.Y.Z --limit 1 --json databaseId,status,url` (if empty immediately after tag push, retry briefly once GitHub queues the run) and attach asynchronously with `gh run watch <run-id> --exit-status` as a background task (relying on reactive task wakeup instead of shell polling loops).
   - On success, verify the published release & assets (`gh release view vX.Y.Z --json url,assets`) and notify the user with the release URL and published assets (`GridSetup.exe`, `grid-windows-x86_64.exe`, `GridSetup-linux-x86_64`, `Grid-linux-x86_64.tar.gz`, `Grid-android.apk`, `SHA256SUMS.txt`).
   - If any job fails, inspect `gh run view <run-id> --log-failed` and report the failing job and error immediately.

## Architecture & Guardrails
- **Keep `src/state.rs` standalone:** `src/bin/installer.rs` (`grid-setup`) includes `src/state.rs` directly without `platform` or `adblock`. Do not add cross-module dependencies on `platform` or `adblock` inside `src/state.rs`.
- **Shared WebView2 defaults:** Whenever adding a new `WebViewBuilder` sharing the main `WebContext`, call `platform::configure_webview_defaults(&webview)` after build. Profile-level settings like `IsReputationCheckingRequired(false)` only stay disabled if applied to every WebView sharing the user-data folder.
- **COM STA safety (`src/platform/windows.rs`):** Never send `ICoreWebView2DownloadOperation` or other WebView2 COM objects across threads. Background threads may only signal via `EventLoopProxy` and atomics; perform COM calls on the UI thread.
- **AdBlock & popup-shield stealth (`src/adblock.rs`):** Never introduce branded globals (e.g., `__grid`, `__pacbrowse`) in injected page scripts. Keep `popup_shield_script` excluding YouTube domains and preserve existing YouTube stealth contracts (`JSON.parse` and `Response.prototype.json` untouched).
