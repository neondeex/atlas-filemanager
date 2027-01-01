# Changelog

Write user-facing release notes here. Release headings use
`## [VERSION] - YYYY-MM-DD`; the workflow requires notes for the version it builds.

## [Unreleased]

### Fixed

- Undoing a deletion restores the item that was just deleted without also reporting an error for every older Recycle Bin item from the same place, reads the bin in the background, and says so when the item is no longer there.

## [0.3.4] - 2026-12-27

### Added

- Tabs & views: remember the chosen folder order (folders first, last, or mixed) across new tabs, splits, and windows (#142).
- Preview & conversion: preview text, code, Markdown, and CSV files saved as UTF-16 or in the Windows system code page (#140), format Excel dates, times, and durations accurately (#150), and preserve RGB ICC color profiles (such as Display P3) when converting or compressing images (#149).

### Fixed

- Undo & file safety: undoing a folder merge/replace now keeps pre-existing items instead of deleting or moving the entire merged folder (#144), and batch renames undo in a single step without silently overwriting files on Unix, plus fixed Windows tag database prefix matching (#138).
- Windows title bar: disabling the custom title bar now restores the native Windows title bar with minimize, maximize, and close buttons on new windows/restart without hiding buttons on the active window (#152).
- Linux suspend & cloud mounts: excluded Atlas's rclone mount directory and active FUSE/network filesystems (such as `fuse.rclone`, `fuse.sshfs`, `nfs`, `cifs`) from background search indexing, inotify watches, and folder-size crawling so Linux can suspend cleanly (#153).
- Performance & watcher: eliminated multi-second UI freezes when thousands of files change at once (#146), kept files visible after atomic editor saves or name swaps (#145), and preserved selection and scroll position when refreshing large folders (#143).
- Windows cloud folders: OneDrive and Dropbox folders are now counted accurately in Disk Map, folder sizes, and search without hydrating cloud-only root folders (#148).
- Thumbnails & archives: applied EXIF orientation and content-based format detection to grid and in-archive thumbnails with strict memory limits (#147), decoded legacy non-UTF-8 ZIP filenames safely (#139), fixed adjacent-item hover tooltips (#134), and removed blank lines inside converted subtitle cues (#151).

## [0.3.3] - 2026-12-26

### Security

- **SVG previews, thumbnails, and icon themes:** disabled external `href` file/UNC loading in `resvg::usvg` (preventing arbitrary local file reads and Windows SMB/NTLM credential leaks from untrusted `.svg` files), capped SVG input sizes, clamped SVG pixmap dimensions to prevent OOM bypasses, and confined icon-theme `iconPath` lookups to the theme directory (thanks to `chrisbk1111` for responsibly reporting the SVG preview issue).
- **3D model previews (glTF & FBX):** restricted glTF `load_uri` to strictly relative paths canonicalized inside the model's folder (blocking UNC `\\server\share`, absolute paths, and symlink escapes), enforced total byte/node/vertex/triangle budgets to prevent DAG and buffer blowups, and validated FBX array lengths before allocation/decompression (thanks to `chrisbk1111` for responsibly reporting the glTF path issue).
- **Markdown, HTML, and Converter external links:** restricted `open_url` in `gpui` / `gpui-component` and Converter license/download links to HTTP, HTTPS, and mailto URLs, preventing crafted Markdown previews or manifests from launching local/UNC executables or arbitrary protocol handlers via `ShellExecuteW` / `xdg-open` (thanks to `chrisbk1111`).
- **Windows terminal & window spawning:** resolved `%SystemRoot%\System32\cmd.exe` directly instead of `cmd /c start cmd` in the browsed folder (preventing CWD binary hijacking), stopped inheriting untrusted browsed working directories in new windows, and hardened `shlwapi.dll` loading with `LOAD_LIBRARY_SEARCH_SYSTEM32`.
- **Linux `.desktop` launcher:** rejected empty `Exec=` entries and prevented raw filename interpolation inside compound shell strings (`sh -c "viewer %f"`).
- **Archives, extensions, and compression:** added `--` end-of-options and `-`/`@`/symlink filtering to UnRAR invocations, bounded ZIP/extension extraction against zip bombs and symlink escapes, confined extension `tool.path` and marketplace installers to their provider directories over HTTPS, and prevented `compress_to_zip` from following symlink cycles or bundling external files.
- **Media & XML conversion:** added `-nostdin -protocol_whitelist file` to `ffmpeg`/`ffprobe` invocations (plus `-i` before input paths in `ffprobe`) and rejected `<!ENTITY` declarations in EPUB/FB2 XML parsing to prevent quadratic entity expansion.
- **Cloud, Search Service & IPC:** passed `rclone rcd` credentials via environment variables instead of CLI arguments, pinned WinFsp v2.1 SHA-256 verification and System32 `msiexec.exe` in cloud mount setup, staged `rclone` downloads in a private directory instead of `/tmp`, hardened `AtlasSearchService` against query/header OOMs, pipe squatting/DoS, reparse-point redirection, and `/tmp` socket fallbacks, and enforced clock-skew & `NotConfigured` guards in offline license grace checks.

### Added

- Sidebar drives: Linux drive labels are now resolved from `/dev/disk/by-label` with mount-folder fallback, and drives can be given custom display names via the sidebar right-click menu (#131).
- Keyboard & mouse navigation: `Ctrl` + marquee selection toggles items (XOR), `Ctrl` + double-click opens folders in a new tab, hardware `BrowserBack`/`BrowserForward` keys navigate history, and WSL distributions are detected as terminal profiles.

### Fixed

- Linux & multi-view refresh: deleted paths are immediately pruned across Flat, Tree, and Miller views (including symlinks and expanded Tree/Miller nodes), and `F5` / Refresh now refreshes expanded Tree children and Miller columns (#130).
- Windows: verified single-instance Named Pipe ownership via SID, added config read/lock anti-overwrite protection, restored original `Win+E` handlers safely on uninstall, and hid the window immediately before exit teardown.
- Linux: added automatic Wayland → Xwayland fallback when Wayland initialization fails, and improved accented Latin filename sorting.

## [0.3.2] - 2026-12-22

### Added

- Remember main window position, size and maximized state across launches, and cascade new windows so existing title bars remain accessible (#117).
- Reworked folder preview ring (`DirRing`) with smooth subpixel rendering, endless scrolling through folder media, and grab-and-throw inertia (#95).
- Cloud (Google Drive): optional **Advanced (Custom OAuth Client)** fields for custom OAuth Client ID and Client Secret in the Add Cloud Drive dialog, plus an extended directory-listing timeout for large Google Drive folders (#121).
- Windows: optional **Run in system tray** setting (Settings → General) that keeps Atlas in the notification area when closed—no taskbar button, instant reopen on click, and a tray menu for Open Atlas, New Window, Settings, and Quit (#74).

### Fixed

- Windows: fixed intermittent startup freeze ("Not Responding") during the fast-boot WARP to hardware GPU hot swap by draining WARP before swapping the DirectComposition visual (#133).
- Windows: embedded the Atlas application icon in `atlas.exe` so Alt+Tab, the taskbar, title bar, and Explorer show the Atlas logo (#126).
- Windows: clamped default window bounds to the display's visible working area so first launch at high DPI scaling (such as 150% on 1080p) no longer places the title bar off-screen (#124).
- Windows (installer build): **Open Atlas with Win+E** works again on newer Windows 11 builds that launch File Explorer directly without consulting Explorer shell verbs, using the same lightweight Win+E helper as the Microsoft Store build (#125).
- Windows: re-enabling `Win+E` integration after another application took over the shell command now backs up the current owner and switches cleanly to Atlas instead of failing permanently (#103).
- Linux: **Always open with…** now queries `xdg-mime query filetype`, writes all specific MIME aliases (including `application/x-yaml` / `application/yaml` / `text/yaml`) to `mimeapps.list` and existing desktop-specific `$desktop-mimeapps.list` files without hijacking `text/plain`, and no longer renders every "Always open with…" item with a checkmark icon (#113).
- Linux: removed the overlapping `n assets` drag tooltip badge on non-Windows platforms (#94).
- Preview: fitted images in the inspector can no longer be accidentally dragged off-center and no longer show a grab cursor when already fitted (#107).
- Columns view: **Paste** (Ctrl+V, the command palette and the background menu) now pastes into the folder shown in the breadcrumb, the deepest open column, instead of the first column (#122).
- Columns view: pressing a file or folder in an earlier column no longer closes the columns to its right, so it can be dragged into one of them; pressing an unselected item and dragging moves the file instead of drawing a selection box (#123).
- Columns view: marquee selection accounts for the column header height so rows select immediately on first touch (#127).
- Dropzone: dragging an unselected file drags it right away instead of drawing a selection box; dragging from empty Dropzone space still draws the box (#128).
- Icons: switching away from an Atlas Windows theme no longer leaves some folders (open tabs, bookmarks, Dropzone items) with the yellow Windows folder icon while the rest use the new theme's folder icon (#129).

## [0.3.1] - 2026-12-16

### Added

- Custom icons per folder: right-click any folder → **Change folder icon…** to assign a custom PNG, ICO, SVG, WEBP or JPG icon (with **Reset folder icon** to restore the default) across Grid, List and Details views.
- Breadcrumb / path bar is now horizontally scrollable with the mouse wheel or trackpad and stays anchored to the current folder so deep paths are never cut off (#112).
- Linux: **Always open with…** entries in the **Open with** menu update `~/.config/mimeapps.list` to set the default application for that file type (#113).
- Linux: mounted GVfs volumes (Android MTP devices, cameras, SMB/SFTP) now appear in the sidebar's **Drives** section (#118).

### Fixed

- Windows (Microsoft Store / MSIX): settings and profiles now persist reliably inside MSIX-redirected AppData (#116).
- Windows: dragging files from Atlas to the Desktop or Explorer now moves on the same volume and copies across volumes instead of always copying.
- Windows: dragging audio or other files into Win32/Delphi applications such as FL Studio no longer shows a prohibited cursor (`lindex == 0`, `tymed` validation and `FileNameW` support).
- Switching between Grid, List and Details views resets stale scroll offsets, and compact List view now includes a horizontal scrollbar so items never disappear off-screen (#111).
- Clicking the **Modified** or **Size** column header in Details view now defaults to descending order on first click, matching the Sort menu.
- Linux (GVfs / MTP): copying files ≤ 8 MiB to MTP devices no longer fails with `Operation not supported` when `chmod` is unsupported, and deleting to trash reports trash-unsupported cleanly (#119).
- Linux (Cloud): stale FUSE mount points are automatically unmounted before remounting so Google Drive / cloud remotes no longer fail with `directory already mounted` (#109).
- Linux (Search): `atlas-search-service` now enforces a safe inotify watch budget (25% of `fs.inotify.max_user_watches`, capped at 16,384, overridable via `ATLAS_MAX_INOTIFY_WATCHES`), skips additional cache/build trees, and recreates its watcher on full re-crawls (#110).
- Linux (X11): dragging images from web browsers into Atlas now supports `image/*` XDND payloads and falls back when `text/uri-list` only contains a web URL (#108).

## [0.3.0] - 2026-12-11

### Added

- Dropbox can be added as a cloud remote (browser sign-in, like Google Drive and OneDrive).
- The Win+E / default file manager entry in the Atlas menu is now a switch, like in the settings palette.
- A new first-run setup: a full-window stage that names your space, picks a theme with a live preview, chooses how files look and ends on a membership pass. Every choice applies live and everything works from the keyboard.
- The feature guide draws shortcuts as keys, spotlights the real controls, and remembers the topics you've finished.
- **Sort by** in the right-click menu of every view (Details, Grid, List, Columns): Name, Date modified, Size or Type, ascending or descending. Settings → Files → **Default sort** sets the order for folders that don't have one saved yet.
- Each place in the sidebar (Desktop, Recycle Bin, …) can be shown or hidden on its own: right-click the Places header → Show.
- With the sidebar collapsed, resting the pointer on it opens the full sidebar over the view, Dropzone included; dragging files onto it opens it too.
- **Compress to zip** in the right-click menu of files and folders, on every platform (on Linux there was no way to compress from the menu before). It creates `<name>.zip` next to the selection, with progress and cancel.
- **Extract Here**, **Extract to "<archive>/"** and **Extract to…** in the right-click menu and the command palette for ZIP, TAR (gz, bz2, xz), 7Z and RAR, with progress, cancel and protection against malicious archives.
- Windows: a portable ZIP build. Unzip it anywhere and Atlas keeps its settings in a `data` folder next to `atlas.exe`.

### Changed

- Sidebar icons use the Phosphor duotone style everywhere, including Windows themes, and the drop zone icon is larger. Folders, documents and the Recycle Bin now fill their whole shape like the other icons.
- Atlas Ember is the default theme for new profiles. Existing profiles keep their theme.
- Hidden files and folders are slightly dimmed in every view.
- Ctrl+W on the last tab closes the window.
- Linux: the native package is now named `atlas-filemanager` (the command is still `atlas`). Existing installs of the old `atlas` package upgrade to it.

### Fixed

- Symbolic links to folders are listed and sorted as folders (with a small link badge) and open inside Atlas instead of the system's default file manager.
- Columns view: dragging files no longer closes the columns to the right of the one you started from, so you can choose where to drop.
- Columns view: a horizontal scrollbar keeps the first columns reachable when many are open.
- Columns view: the hover tooltip follows the file under the pointer instead of keeping the first one.
- Dragging files out of 7-Zip or WinRAR into Atlas works: the extracted files are kept while the drop finishes instead of vanishing with the archiver's temporary folder.
- Linux: the published installer installs Atlas from its own repository, also for releases whose packages are still named `atlas`, and never the distribution's ATLAS math library.
- Linux: the native repositories are now registered as `atlas-filemanager` (not `atlas`) so they are never confused with the distribution's ATLAS math library; the installer removes the old `atlas` repository entries and installs the `atlas-filemanager` package.
- Context menu: navigating flyout submenus (e.g. Tags) with the arrow keys now keeps the selected row scrolled into view, including wrap-around navigation, using the same scroll-to-selection behavior as the root list while preserving selection and flyout behavior.
- Network discovery: mDNS services are now listed under the address their SRV target advertises, never the responding proxy's address; services without an address record are left unresolved instead of showing the wrong machine.
- Folder sizes: totals come from the ledger of the volume a folder actually lives on (mount points included), stop being served while a volume's journal is being rebuilt, and are only returned for folders the signed-in user can inspect.
- Network shares: listing a server's shares now enumerates every batch and grows its buffer when a server has many shares, so later shares are no longer missing from the Network view.
- Windows: the Win+E helper now hears resume-from-sleep notifications and reinstalls its keyboard hook afterwards instead of staying unhooked.
- New-file templates (ShellNew) are now created on a background worker, so creating a file in a slow network folder no longer freezes the window.
- Folder sizes: files whose data is described in NTFS extension records (typically large, heavily fragmented files) are now counted, so folder totals match Windows Properties.
- Opening a folder no longer selects its first entry; going up or back selects the folder you came from.
- Custom icon themes apply immediately in every open pane and new windows, without a manual refresh.
- The image preview zoom controls no longer disappear while you hover them.
- Linux: drag hover frames and the drag badge line up with the pointer under client-side decorations.
- Update checks ignore SemVer build metadata when comparing versions.

## [0.1.10] - 2026-12-05

### Fixed

- The Go to / file finder palette no longer flickers while you type. The previous results stay on screen until the new ones are ready instead of the list emptying on every keystroke, and "Create folder / Create file" only appears once the results settle so it no longer jumps down when matches arrive.

## [0.1.9] - 2026-12-02

### Fixed

- Windows: cloud drives set to mount automatically now mount at startup instead of falling back to browse mode with a "WinFsp missing or not working" notice on every launch.
- Smooth wheel scrolling runs at the display's full frame rate right after launch; it no longer slowed down while the inspector showed a folder preview until a file was clicked.
- Windows: adding a NAS or other SMB share takes the same `\\server\share` path, username and password as File Explorer's "Map network drive". Atlas connects through Windows (no rclone or WinFsp), keeps the sign-in in Credential Manager, lists the share under Network and explains failures in plain language (wrong password, unknown share, unreachable server).
- SMB on Linux accepts `\\server\share` and `smb://server/share` in the Host field, and the Port field now suggests each protocol's real default (445 for SMB instead of 22).
- Browse and Mount in the Add Cloud Drive dialog have tooltips explaining the difference.
- The password field in the Add Cloud Drive dialog is masked.
- Windows: opening a folder on a NAS or mapped network drive that is asleep, off or slow no longer freezes Atlas while Windows waits for the server.

## [0.1.8] - 2026-11-26

### Fixed

- Right-clicking the Recycle Bin in the sidebar (expanded or collapsed) now opens a context menu with Open, Open in new tab, Empty Recycle Bin, and native Windows Recycle Bin Properties.
- Pressing `Ctrl+L` (or clicking the address bar) now selects the pre-filled directory path automatically so it can be copied immediately with `Ctrl+C` or replaced by typing, without duplicating trailing separators on drive roots.

## [0.1.7] - 2026-11-24

### Fixed

- Changing the custom accent color now also updates the sidebar active highlight and ink, list/table active selection, links, and drag targets with dark/light contrast adjustments.
- File and folder icons in Grid view render sharper without dark edge fringes (smooth Catmull-Rom resampling + straight-edge color bleed for built-in icons and supersampled tier selection for SVG icon themes).
- Windows Store (MSIX): Win+E integration now uses `uap5:StartupTask` with `uap10:Parameters` and falls back cleanly to a session shortcut helper when Windows policy reports `DisabledByPolicy`, so Win+E works immediately without rebooting.
- Windows Store (MSIX): taskbar icons now consistently use the dark-navy rounded Atlas brand icon on both dark and light taskbars.

## [0.1.6] - 2026-11-24

### Fixed

- Windows: Arabic and RTL text now renders in the right visual order with properly joined glyphs on DirectWrite (#16).
- Windows: Win+E integration in the Microsoft Store (MSIX) package now uses an opt-in startup shortcut helper with zero registry writes and no `unvirtualizedResources` capability, restoring File Explorer automatically on uninstall. The direct-download Windows installer also restores Win+E automatically on uninstall.
- Scroll overscroll is disabled by default (#42), with theme and Miller column polish.
- File dates (Details, inspector, tooltips, transfer conflicts) show your local time instead of UTC.
- Removing a cloud account works even when its provider extension cannot start.
- Windows 11 glass windows pause blur while dragging or resizing to eliminate drag lag (#6), and Windows 10 uses the legacy blur material.
- Closing Atlas with the window close button saves tabs, panes and grouping; dragging an unselected file moves it directly.
- Dragging files to other applications copies originals safely, Markdown previews scroll smoothly, native Windows PDF previews work reliably, and theme color picker inputs preserve focus and paste.
- Linux: Wayland/GNOME clipboard copy-paste works reliably without stale entries, Drives lists each disk once (including Fedora Atomic), search index stays current, private folders open as folders, and disk cleanup & Recycle Bin integration are available.
- Store packages declare the Microsoft Desktop VCLibs runtime dependency and updated Windows taskbar icons.

### New

- Preview button next to the address bar in each pane, command-palette sort commands, and remappable Quick Look shortcut.
- Linux: default file manager setting, Nix flake, and stripped release binaries with separate debug symbols.

Thanks to @Zayad20 for the Windows Arabic/RTL DirectWrite fix and @Gooder24 for the Linux contributions in this release.

## [0.1.6-beta.4] - 2026-11-21

### Fixed

- File dates (Details, inspector, tooltips, transfer conflicts) now show your local time instead of UTC.
- Removing a cloud account works even when its provider extension cannot start (for example when an antivirus blocks it).
- Linux: copying and pasting files with other apps works on Wayland, including GNOME, and no longer pastes a stale copy after the source app quits.
- Linux: Drives lists each disk once, including Fedora Atomic; the search index stays current; private folders open as a folder; disk cleanup is available; "Open Recycle Bin" is in the palette and Go to.
- Crash report commands are hidden where they do nothing.

### New

- Linux: a setting to make Atlas the default file manager.
- Linux: Nix flake to build and run Atlas on NixOS; release binaries are stripped with symbols shipped separately.

Thanks to @Gooder24 for the Linux contributions in this release.

## [0.1.6-beta.3] - 2026-11-14

### Fixed

- On Windows 11, dragging or resizing a glass window no longer lags or freezes: the blur is paused while the window moves and returns when you let go.

## [0.1.6-beta.2] - 2026-11-13

### Fixed

- Closing Atlas with the window's close button saves tabs, panes and grouping. Previously only
  Ctrl+Q or the one-minute checkpoint saved them.
- Dragging a file that was not selected yet moves it instead of drawing a selection box.
  In Details, dragging from the other columns still draws the box.

### New

- Each pane has a preview button next to the address bar, so the preview panel no longer
  depends on knowing the Space shortcut.
- Sort by name, date modified, size or type, and reverse the order, from the command palette.
  Running the same sort again flips its direction.

## [0.1.6-beta.1] - 2026-11-12

- Keep Enter, Escape, cursor and slider keys inside the open theme color picker,
  preventing Settings from intercepting a pasted color before confirmation.

### Fixed

- Dragging files to other applications copies the originals and never starts a source-deletion operation.
- Markdown previews scroll in the same direction with smooth and precise scrolling.
- Windows PDF previews use the native renderer even with an older Document Previews extension installed.
- Theme color fields keep keyboard focus, accept pasted hex and HSL/HSLA values, and preserve slider precision.
- Conversion format labels use opaque sectors and contrasting text; the selected format is highlighted immediately.
- Windows 10 glass uses the legacy blur material instead of acrylic to avoid the native window-drag penalty.
- Store packages declare the Microsoft Desktop VCLibs runtime dependency; the Inno installer bundles its desktop runtime.

### Changed

- Quick Look is listed in Commands and the shortcut editor. Space can be changed, removed or restored per profile.

### Validation still required

- The new Discord report of a freeze followed by repeated startup crashes needs the affected user's version and crash report.
- Kaspersky's report (#14) requires vendor review of the exact distributed binaries. This beta does not claim an allowlist approval.

## [0.1.5] - 2026-11-05

### New

- Settings redesigned as a searchable palette, with French and more languages selectable.
- Atlas Ember theme, theme editor improvements and new interface icons.
- Local file conversion with a radial menu, including FLAC, H.264/AAC video and optional Opus.
- Quick actions ring for converting and acting on selected files.
- Atlas Free and Atlas Premium. Premium unlocks with a license key, or in-app through the Microsoft Store in regional-price markets.

### Fixed

- Crash on launch caused by some shell extensions, such as Google Drive for desktop (#1, #3).
- Opening sub-folders on SMB and other cloud connections (#2).
- Typing into the fields of the add-connection dialog.

### Stability

- Crash reports with symbolized stacks that can be sent from the app.
- Recovery from worker failures and poisoned locks instead of closing the app.

## [0.1.0] - 2026-10-11

First public alpha.

### Highlights

- Native, GPU-accelerated file manager for Windows built with Rust and GPUI.
- Grid, List, Details, Miller columns and Tree views; tabs and split panes.
- Command palette, fuzzy go-to, indexed search and previews.
- Local file conversion, archives browsed as folders, tags and profiles.
- Optional first-party extensions (icon themes, thumbnails, Pandoc, Opus, cloud drives, document previews).
- Experimental Linux packaging (Debian/Ubuntu, Fedora/openSUSE, Arch, portable); not yet a supported release.
