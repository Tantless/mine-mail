# Mine Mail Windows NSIS installer

Windows publishes Tauri's native NSIS installer directly. There is no separate
React/Tauri installer shell, branded background, header image, palette, or
custom window chrome.

`installer.nsi` is derived from the official Tauri CLI 2.11.4 template. Keep it
identical to that upstream template except for the documented native finish-page
autostart checkbox. When Tauri CLI changes, review the upstream template diff
before updating this copy so upgrade detection, WebView2 bootstrap, shortcuts,
uninstall behavior, and updater flags remain maintained.

The native finish page offers three options:

- run Mine Mail after setup (Tauri default, checked);
- create the desktop shortcut (Tauri default, checked);
- start Mine Mail at login (Mine Mail addition, unchecked on a fresh install).

The autostart registration uses the same HKCU Run entry and `--background`
argument as the application setting. Passive, silent, and updater installs skip
the finish page and never change that setting. Interactive upgrades reflect the
effective current state, including a Task Manager override. A full uninstall
removes the entry.

## Local verification

From `web`:

```powershell
npm run tauri build -- --bundles nsis
```

The result is written to `src-tauri/target/release/bundle/nsis/`.
Silent installation remains available through the uppercase `/S` argument.
