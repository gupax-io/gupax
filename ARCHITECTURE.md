# Gupax ARCHITECTURE

** This file needs updating**

## Structure
| File/Folder  | Purpose |
|--------------|---------|
|main.rs| Launch the app.
|inits.rs| Launch the threads if auto, including XvB.
|miscs.rs| Useful functions.
|cli.rs| Command line arguments.
|app| Directory with everything related to displaying the UI.
|app/keys.rs| Handle keys input.
|app/window.rs| Size and place of the window.
|app/mod.rs| Define App struct, used by egui.
|app/eframe_impl.rs| First entry to the UI.
|app/panels| All the different parts of the UI.
|disk/| Code for writing to disk: `state.toml/node.toml/pool.toml`; This holds the structs for the [State] struct.
|helper| The "helper" thread that runs for the entire duration Gupax is alive. All the processing that needs to be done without blocking the main GUI thread runs here, including everything related to handling P2Pool/XMRig/XvB.
|helper/node.rs| Node thread and principal loop.
|helper/xrig| All related thread XMRig and Xmrig-Proxy code.
|helper/xrig/xmrig.rs| XMRig thread and principal loop.
|helper/xrig/xmrig-proxy.rs| XMRig-Proxy thread and principal loop.
|helper/xvb| All related thread XvB code.
|helper/xvb/mod.rs| XvB thread and principal loop, checks and triggers, gluing every other code of this directory.
|helper/xvb/algorithm.rs| Algorithm logic with calculations and actions.
|helper/xvb/nodes.rs| Manage connection of XvB nodes.
|helper/xvb/rounds.rs| Struct for Rounds with printing and detecting of current round.
|helper/xvb/public\|private_stats| Struct to retrieve public and private stats with request.
|component| Gupax related features, like updates and nodes.



## Thread Model
![thread_model.png](./assets/images/thread_model.png)

Process's (both Simple/Advanced) have:
- 1 OS thread for the watchdog (API fetching, watching signals, etc)
- 1 OS thread for a PTY-Child combo (combines STDOUT/STDERR for me, nice!)
- A PTY (pseudo terminal) whose underlying type is abstracted with the [`portable_pty`](https://docs.rs/portable-pty/) library

The reason why STDOUT/STDERR is non-async is because P2Pool requires a `TTY` to take STDIN. The PTY library used, [`portable_pty`](https://docs.rs/portable-pty/), doesn't implement async traits. There seem to be tokio PTY libraries, but they are Unix-specific. Having separate PTY code for Windows/Unix is also a big pain. Since the threads will be sleeping most of the time (the pipes are lazily read and buffered), it's fine. Ideally, any I/O should be a tokio task, though.

## Bootstrap
This is how Gupax works internally when starting up:

1. **INIT**
	- Initialize custom console logging with `log`, `env_logger`
	- Initialize misc data (structs, text styles, thread count, images, etc)
	- Start initializing main `App` struct
	- Parse command arguments
	- Attempt to read disk files
	- If errors were found, set the `panic` error screen
	
2. **AUTO**
	- If `auto_update` == `true`, spawn auto-updating thread
	- If `auto_ping` == `true`, spawn remote node ping thread
	- If `auto_p2pool` == `true`, spawn P2Pool
	- If `auto_xmrig` == `true`, spawn XMRig

3. **MAIN**
	- All data should be initialized at this point, either via `state.toml` or default options
	- Start `App` frame
	- Do `App` stuff
	- If `ask_before_quit` == `true`, ask before quitting
	- Kill processes, kill connections, exit

## Scale
Every frame, the layout follows the space the window gives, down to the minimum window of 640x480:

- The top bar puts the tabs on as few lines as they fit, the same count on each line but the last. All the tabs have the same width, 300 at most, and stay in the middle of a wider bar. The bar takes at most a third of the window height, and scrolls past it.
- The bottom bar (`egui_flex`) has three groups: the app info, the process status with start/stop/restart, and the submenu with save/reset. They stay on one line when their widths fit, measured on the previous pass. Else each takes a line across the full width, a group without buttons centered in it. The bar takes at most half of the height under the top bar, and scrolls past it; it scrolls sideways when a group is wider than it. Each tab has its own bar (`bottom_bar_id`): a page keeps its scroll position when the user comes back from a tab with a lower bar.
- The start/stop/restart, submenu and save/reset buttons share the free width of their line. In a bar wide enough for 170 each, they keep this width, and the submenu and save/reset stand on the right.
- Rows of buttons and checkboxes (`src/app/panels/lines.rs`) go on as few lines as they fit. Checkboxes on several lines line up in columns. A block that does not fit beside another goes below it (`next_block`).
- The settings are in titled frames (`Section`, `src/app/panels/sections.rs`), one frame by subject and one setting by line, except checkboxes, which can share one. A `row` has the name of the setting, the setting, then the place of its count or number. The frames one above another share the space of their longest name (`aligned_rows`). Every setting of a column has the same width, except the ones of a `wide_row`, which take the width of the page. The custom start options are above the settings because they replace them. `Columns` puts frames side by side: two columns from a page 1196 wide. A frame outside it is as wide as the page. The last frames of the columns end together, and the frames of a row too (`next_row`).
- From a page 2384 wide, the console of the advanced pages and of the crawler goes on the left of the settings, down to the bottom of the window (`ConsolePage`, `src/app/panels/middle/common/console.rs`). It ignores the console height of the settings there.
- The names, addresses, IPs, ports and tokens of the settings are `Field`s (`src/app/panels/middle/common/fields.rs`), which hold their longest length, their hover text and their checks.
- The middle panel takes the rest and scrolls the page that passes it, in both directions. Its scroll bars stand in the margin of the page, which keeps its size when they come or go. Each page (a tab and its submenu) keeps its own scroll position. The three statistics blocks of the P2Pool status go one below the other in a narrow window.
- A question screen keeps its buttons at the bottom; its picture and text scroll above them. The picture shrinks where the text needs its room, and the question of a reset stands just above the buttons. Each question keeps its own scroll position.
- A frame is laid out again until the bottom bar of a new tab stands in its place, and until the settings start after the longest name of their column: up to six passes (`max_passes`), for the answer of a question after a resize.
- Long texts go through `wrapped` (`src/miscs.rs`): their lines hold `TEXT_LINE_CHARS` (70) characters at most, fewer where they wrap at the edge of their area. The changelog is as wide as such a line. `settings/changelog.rs` parses its Markdown with `pulldown-cmark`, in the version `egui_commonmark` uses, before the viewer draws it: bare links can be clicked, which lets the viewer wrap them, and the blocks the viewer draws wider than the line scroll on their own. Console output, the start options and the debug info wrap at the edge of their area only.
- The hover text of a disabled widget goes through `DisabledHover` (`src/miscs.rs`), which shows it on the part of the widget in view. `clippy.toml` rejects the one of egui, which also shows it over what hides the widget.
- The first window (`src/app/window.rs`), when larger than its screen less `APP_SCREEN_RESERVE_WIDTH`x`APP_SCREEN_RESERVE_HEIGHT` for the title bar and the desktop panels, is reduced before it opens, so the compositor places it where it fits. A dimension eframe did not cap to the monitor is reduced once the window has the focus: on X11, winit knows the monitor of the window from then on. The size saved in the settings is unchanged. On Windows, it moves before it shows, where the place Windows gave it puts its end under the taskbar or past the edge of its screen. A window started in the tray is centered once it is shown on Windows or macOS, or placed higher where the panels below it need the room. A window created again from the tray keeps its size, up to the size of the largest monitor. A frame after Gupax changed its size, with the Set button or to reduce the first window, the window moves where it passes the edge of its screen.

`src/app/panels/tests.rs` draws whole screens at a chosen window size: nothing may be out of reach in the smallest window, and no line may pass 70 characters in the largest one.

## Tests
- `[profile.dev.package."*"]` in `Cargo.toml` optimizes the libraries, where the tests spend most of their time, and keeps only the line numbers in their debug data.
- A pass of a watchdog (`LOOP_TIME`, `src/helper/mod.rs`) takes 1 s in the app and 1 ms in the tests. The pause between two looks at a start (`START_POLL`) goes from 100 ms to 1 ms.
- Tests wait for events. Where only timers count, they run on the virtual clock of tokio (`start_paused`).
- Local `mockito` servers stand in for the real ones.

## Naming Scheme
This is the internal naming scheme used by Gupax when updating/creating default folders/etc:

Windows:
```
Gupax\
├─ Gupax.exe
├─ P2Pool\
│  ├─ p2pool.exe
├─ XMRig\
   ├─ xmrig.exe
```

macOS (Gupax is packaged as an `.app` on macOS):
```
Gupax.app/Contents/MacOS/
├─ gupax
├─ p2pool/
│  ├─ p2pool
├─ xmrig/
   ├─ xmrig
```

Linux:
```
gupax/
├─ gupax
├─ p2pool/
│  ├─ p2pool
├─ xmrig/
   ├─ xmrig
```

When Gupax updates, it walks the directories of the extracted `zip/tar` searching for a valid file. These are the valid filenames Gupax will match against and assume is the new binary we're looking for:
- `[GUPAX, Gupax, gupax]`
- `[P2POOL, P2Pool, P2pool, p2pool]`
- `[XMRIG, XMRig, Xmrig, xmrig]`

Windows versions of Gupax also need the file to end with `.exe`.

The actual `zip/tar` matching is static, however. They have to be packaged exactly with the following naming scheme. If an exact match is not found, it will error:
- `gupax-vX.X.X-(windows|macos|linux)-(x64|arm64).(zip|tar.gz)`
- `p2pool-vX.X.X-(windows|macos|linux)-(x64|aarch64).(zip|tar.gz)`
- `xmrig-X.X.X-(msvc-win64|macos-x64|macos-arm64|linux-static-x64).(zip|tar.gz)`

Exceptions (there are always exceptions...):
- XMRig doesn't have a [v], so it is [xmrig-6.18.0-...]
- XMRig separates the hash and signature
- P2Pool hashes are in UPPERCASE

## Mining Stat Reference
Some pseudo JSON for constants/equations needed for generating mining stats. They're here for easy reference, I was never good at math :)
```
block_time_in_seconds: {
	P2POOL_BLOCK_TIME: 10,
	MONERO_BLOCK_TIME: 120,
}

difficulty: {
	P2POOL_DIFFICULTY: (current_p2pool_hashrate * P2POOL_BLOCK_TIME),
	MONERO_DIFFICULTY: (current_monero_hashrate * MONERO_BLOCK_TIME),
}

hashrate_per_second: {
	P2POOL_HASHRATE: (P2POOL_DIFFICULTY / P2POOL_BLOCK_TIME),
	MONERO_HASHRATE: (MONERO_DIFFICULTY / MONERO_BLOCK_TIME),
}

mean_in_seconds: {
	P2POOL_BLOCK_MEAN: (MONERO_DIFF / P2POOL_HASHRATE),
	MY_SOLO_BLOCK_MEAN: (MONERO_DIFF / my_hashrate),
	MY_P2POOL_SHARE_MEAN: (P2POOL_DIFF / my_hashrate),
}
```



## Technical differences of column XMRig in Status Tab process sub-menu with old Gupax

Status of process for XMRig use for some information an image of data when the process started.
The node of xmrig in could not change without a restart of the process. In this fork, the node used by XMRig needs to be updated without restart (using the config HTTP API of XMRig).
So Gupax needs to refresh the value of status tab submenu process for XMRig where before the values could not change without a restart of the process.
The field node from ImgXmrig needs to be moved to PubXvbApi. This value must be updated by XMRig at start and by XvB process at runtime.

## Updates

A new option in Gupax tab advanced will enable bundled updates.
The binary included of Gupax will have default value for bundled updates depending if it is coming from the standalone or the bundled release.

Updates from Gupax will do the following differently from before v2:
- Check if using bundled or standalone with state. Update only Gupax binary if the latter or xmrig and p2pool from bundle version if the former.
- Prevent user to run updates twice without restart.
- Ask the user to restart Gupax.
- Do not verify if file P2Pool or XMRig exist. (so that the update can create them).
