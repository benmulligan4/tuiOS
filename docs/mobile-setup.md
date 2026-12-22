# Running tuiOS on a phone or tablet

tuiOS runs natively and locally on **Android** inside [Termux](https://termux.dev).
Termux is a terminal app that provides a real Linux userland, with no root and no
emulation. tuiOS is compiled on the device itself, and the App Store keeps working:
apps you install are built on the phone with `cargo` and run embedded in tuiOS, just
like on a desktop.

**iOS is not supported.** See [iOS](#ios) for the reasons and the alternatives.

---

## Android (Termux)

### Requirements

- Android 7 or newer on a 64-bit (arm64) device.
- About 3 GB of free storage for the Rust toolchain and the tuiOS build, plus more for
  App Store apps.
- 4 GB or more of RAM is recommended for compiling.
- A keyboard is optional. tuiOS can be used by [touch](#touch), though a Bluetooth or USB
  keyboard still helps for longer typing.

### Quick setup (one command)

Install Termux (step 1 below), open it, and run:

```sh
curl -fsSL https://raw.githubusercontent.com/benmulligan4/tuiOS/tuiOS/x/android-setup.sh | bash
```

This does steps 2–5 for you. It installs the build tools, clones tuiOS into
`~/tuios`, builds it, and adds a `tuios` command. It also adds a keyboard row with the
keys tuiOS needs, unless you already have your own `extra-keys` row. When it finishes,
type `tuios` to start.

Re-run the same command at any time to update and rebuild. You can also update from inside
tuiOS: turn on **Settings › Developer › Developer Mode**, then use **Update & Run Latest**.
Useful options (pass them
after `bash -s --`, for example `... | bash -s -- --jobs 2`):

| Option | What it does |
| --- | --- |
| `--with-api` | Also installs `termux-api`, for Wi-Fi details. Needs the Termux:API app. |
| `--jobs N` | Limits parallel compile jobs. The script retries with 2 automatically if the build runs out of memory. |
| `--dir PATH` | Installs somewhere other than `~/tuios`. |
| `--branch NAME` | Builds a specific branch. |
| `--skip-upgrade` | Skips `pkg upgrade`, which makes re-runs faster. |

If you've already cloned the repo, run `bash x/android-setup.sh` from inside it instead.

The manual steps below explain what the script does, in case you'd rather run them
yourself.

### 1. Install Termux

Install **Termux** from [F-Droid](https://f-droid.org/packages/com.termux/) or from the
[GitHub releases](https://github.com/termux/termux-app/releases) (the `arm64-v8a` APK).
These are the builds the Termux project recommends. The Google Play build is packaged
differently and isn't covered by this guide.

**Termux:API** is optional. Install it from the **same source** as Termux, because
mixing sources breaks app signing. It lets the Task Manager's Network tab show Wi-Fi
details. After installing the app, also run `pkg install termux-api` (step 2). If you
want to see the Wi-Fi network name, grant Termux:API the **Location** permission.

### 2. Install the build tools

Open Termux and run:

```sh
pkg update && pkg upgrade
pkg install rust git python clang make pkg-config openssl binutils
```

`cargo install` puts App Store apps in `~/.cargo/bin`, which is not on Termux's `PATH`
by default. Add it so tuiOS can launch them:

```sh
echo 'export PATH="$HOME/.cargo/bin:$PATH"' >> ~/.bashrc
source ~/.bashrc
```

### 3. Get and build tuiOS

Clone into Termux's home directory. Do **not** use shared storage (`/sdcard` or
`~/storage`). Android mounts it `noexec`, so nothing built there can run.

```sh
cd ~
git clone https://github.com/benmulligan4/tuiOS.git tuios
cd tuios
cargo build --release
```

The first build takes a while on a phone (roughly 5–20 minutes, depending on the
device). If the build is killed for running out of memory, limit parallel jobs with
`cargo build --release -j 2`.

### 4. Run tuiOS

tuiOS looks for `config/` and `downloads/` in the current directory, so always start it
from the project folder:

```sh
cd ~/tuios && ./target/release/tuios_rust
```

You can also add a shortcut:

```sh
echo "alias tuios='cd ~/tuios && ./target/release/tuios_rust'" >> ~/.bashrc
```

### 5. Set up the keyboard

With a hardware keyboard, everything works as it does on a desktop.

Without one, tuiOS works by [touch](#touch). Termux's extra-keys row is still useful: it
adds Esc, Tab, the arrows, F12 for the task switcher, and a key that shows or hides
Android's keyboard. Create `~/.termux/termux.properties`:

```properties
extra-keys = [['ESC','TAB','CTRL','ALT','F12','UP','ENTER'], \
              ['SHIFT','HOME','END','KEYBOARD','LEFT','DOWN','RIGHT']]
```

Then run `termux-reload-settings`. Termux also treats **Volume Down** as Ctrl, so
Volume Down + `S` sends Ctrl+S (for example, to save in Notes).

Tips:
- Pinch to zoom changes the font size. Aim for at least 80 columns.
- Landscape works best on phones.

### 6. Install apps from the App Store

The App Store works unchanged:
- "Global" installs run `cargo install`.
- "Local" and "git" installs clone the app into `downloads/` and run `cargo build`.

Apps run embedded in tuiOS through a pseudo-terminal, the same as on a desktop.

What to expect:

- **Every app compiles on the phone**, so each install can take several minutes.
- **Most pure-Rust ratatui apps work.** Apps won't build or run on Android if they
  depend on desktop-only features or libraries: an X11/Wayland clipboard, GPU or NVIDIA
  libraries, systemd or D-Bus, or crates without Android support. A failed install is
  reported in the App Store and logged to `tuios.log`, and nothing else is affected.
- If an app needs a C library, it's usually enough to install it with
  `pkg install <name>` (for example `openssl`, `sqlite` or `libgit2`).
- **"Own window" mode isn't available** on Android, because there's no second terminal
  window. Apps always open embedded.
- The setup scripts in `x/` (for example `bash x/setup.sh`) work in Termux too.

### Android limitations

- **Task Manager stats are partial.** Android restricts apps from reading system-wide
  `/proc` data. CPU usage may show as 0 or N/A, and other apps' processes may not be
  listed. GPU stats aren't available.
- **Wi-Fi & Bluetooth and Audio settings** are Raspberry Pi only and stay hidden.
- **Android may kill background apps.** Android 12 and later limit child processes (the
  "phantom process killer"). If tuiOS apps get killed with
  `[Process completed (signal 9)]`:
  - On Android 14 or later, go to Settings › Developer options and turn on **Disable
    child process restrictions**.
  - On Android 12L/13, run this from a computer with `adb`:
    `adb shell settings put global settings_enable_monitor_phantom_procs false`.
- To keep tuiOS running while Termux is in the background:
  - Pull down the Termux notification and tap **Acquire wakelock**, or run
    `termux-wake-lock`.
  - Exclude Termux from battery optimisation.

### Touch

Touch is on by default on Android and on a Raspberry Pi. On other computers, turn it on in
**Settings › Touchscreen**; it then works with a mouse too.

- **Tap** anything on screen: the navbar, menus, lists, tabs and buttons. Tap beside a
  menu or dialog to close it.
- **Swipe** up or down to scroll.
- **The touch bar** has Back, Home and Apps. Apps lists what is running, to switch to it or
  quit it (✕). Home leaves apps running in the background.
- **Arrow keys, OK and Space** appear on the bar for apps that can't be tapped. That
  includes the built-in apps (Notes, Clock and so on) and any App Store app without mouse
  support. Apps that do support a mouse receive your taps directly.
- **Back** goes up one level. Inside an App Store app, it sends Esc.

#### The Touchscreen page

Tap **Touchscreen** in the navbar for a page with all of tuiOS on big cards. Closing
something you opened from it brings you back to it. Three tabs along the top switch screens:

- **Apps** has a card for every app, with what it does. Categories are listed down the
  side; on a narrow screen, tap **All apps ▾** to pick one. Swipe in any direction, or tap
  **Previous** and **Next**, to turn the page. In Termux, swipe up and down: it doesn't
  report sideways swipes. A green dot marks apps that are running, and ★ your favourites.
- **Running** shows a live picture of each open app. Tap one to switch to it, or pause or
  quit it.
- **System** has the App Store, Task Manager, Settings, Logs, your dashboards, Restart and
  Shut Down.
- **Your favourites** stay along the bottom of all three.
- **Edit** arranges the cards. Tap a card, then tap where it should go. You can also pin it
  to your favourites or hide it. **Reset** undoes the moving and hiding.

To use it as your home screen, go to **Settings › Touchscreen**, turn on **Start on
Touchscreen Page** and set **Home Button** to `Touchscreen`.

It works with a keyboard too: arrow keys to move, Enter to open, Q to go back.

**Typing on Android:** while an app uses touch, Termux doesn't open the keyboard when you
tap. Either tap **Keyboard** on the touch bar and then tap the screen, or use the
`KEYBOARD` key in the extra-keys row.

Settings › Touchscreen can turn touch or the bar off, move or resize the bar, make lists
need a second tap to open, and change the scroll speed and direction. While touch is on,
most terminals need Shift held down to select text with a mouse.

If rows are too small to hit, make the text bigger (pinch in Termux, or Ctrl+Shift+`+` in
most desktop terminals). About 100 columns by 30 rows suits a 7-inch 1024×600 screen.

### Updating

Re-run the setup script (see [Quick setup](#quick-setup-one-command)), or update by hand:

```sh
cd ~/tuios && git pull && cargo build --release
```

### Troubleshooting

| Problem | Fix |
| --- | --- |
| `Permission denied` when running the binary | You built in shared storage. Clone into `~` instead. |
| An App Store app installed but won't launch | Make sure `~/.cargo/bin` is on `PATH` (step 2), then restart tuiOS. |
| `linker cc not found` or missing headers during an install | Run `pkg install clang binutils pkg-config`, plus whatever library the error names. |
| The build is killed, or Termux closes during a compile | Use `cargo build --release -j 2` and close other apps. |
| The Network tab says "Install the Termux:API add-on" or "Termux:API app not responding" | Install the Termux:API app *and* run `pkg install termux-api`. |
| Taps do nothing | Check **Settings › Touchscreen › Touch** is `Auto` or `On`. The terminal must support mouse reporting; Termux and LXTerminal do. |
| Box-drawing characters look broken | Put a monospace font with box-drawing glyphs at `~/.termux/font.ttf`, then run `termux-reload-settings`. |

---

## iOS

There's currently no native, local way to run tuiOS on an iPhone or iPad. Apple doesn't
let App Store apps start child processes, or run code that was compiled on or
downloaded to the device. tuiOS depends on both: it runs apps in pseudo-terminals, and
its App Store builds apps with `cargo`.

Alternatives:

- **iSH** (free on the App Store) emulates x86 Alpine Linux locally. In principle you
  can build tuiOS there (`apk add rust cargo git python3 build-base`). However,
  emulation makes compiling extremely slow (it can take hours) and makes apps sluggish.
  Treat it as experimental.
- **SSH into another machine** using an app such as Blink Shell or Termius, and run
  tuiOS on a Mac, PC or Raspberry Pi. It isn't local, but it gives the best experience
  on iOS.
- A native iOS app that includes only the built-in apps (no App Store and no
  third-party apps) would be possible as a separate project.
