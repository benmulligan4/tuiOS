# tuiOS

**A desktop for your terminal.** Open apps, keep several running at once, and find new ones
in the built-in App Store. Written in Rust with [ratatui](https://ratatui.rs).

![A tour of tuiOS: the boot animation, dashboards, Apps menu, Clock, App Store, Task Manager, app switcher and Settings](docs/demo.gif)

[Features](#features) · [Quick start](#quick-start) · [Controls](#controls) ·
[App Store](#app-store) · [Configuration](#configuration) ·
[Troubleshooting](#troubleshooting) · [Development](#development)

## Features

- **Dashboards**: a home screen with a clock and date, or live CPU, memory and disk stats.
- **Multitasking**: apps keep running in the background. Switch between them with
  `Shift+Tab`, or from the bar beside the navbar.
- **App Store**: browse, install and uninstall terminal apps, read their READMEs, and add
  more from [Awesome Ratatui](https://github.com/ratatui/awesome-ratatui).
- **Task Manager**: running apps, performance graphs, network details, and which apps start
  with tuiOS.
- **Touch support**: tap, swipe and an on-screen touch bar, for a Raspberry Pi touchscreen
  or a phone.
- **Make it yours**: 14 accent colours, border styles, boot animations, navbar layout, key
  bindings and hotkeys.
- **Backup and restore**: export your settings to a file and import them on another device.
- **Guided tutorial**: offered the first time you start tuiOS, and available later in
  **Settings › About tuiOS**.

### Built-in apps

| App | What it does |
| --- | --- |
| Clock | World clock with a day/night map, alarms, timers, stopwatch, meeting planner and Pomodoro focus timer |
| Notes | Notes with Markdown preview, checklists, search, pinning, undo, trash, and export to `.md` or `.txt` |
| File Explorer | Browse your files and folders |
| Text Editor | A scratchpad for quick text. It can't open or save files yet |
| Character Set | Browse Unicode characters, arrows, symbols and box-drawing glyphs |

## Platforms

| Platform | Notes |
| --- | --- |
| macOS | |
| Linux | |
| Windows | Use Windows Terminal for the best results |
| Raspberry Pi | Touch is on by default. Adds Wi-Fi, Bluetooth and audio settings |
| Android | Runs in Termux. See the [phone and tablet guide](docs/mobile-setup.md) |

## Quick start

### 1. Install the requirements

- **[Rust](https://rustup.rs) 1.89 or newer.** Run `rustc --version` to check, and
  `rustup update` to upgrade.
- **Git**
- **A C compiler and linker:**
  - macOS: `xcode-select --install`
  - Debian, Ubuntu and Raspberry Pi OS: `sudo apt install build-essential`
  - Windows: the C++ Build Tools, which the Rust installer offers to set up for you

On Linux and Raspberry Pi, install Rust with rustup. The version in your package manager may
be too old.

### 2. Get the code

```sh
git clone https://github.com/benmulligan4/tuiOS.git
cd tuiOS
```

### 3. Build and run

```sh
cargo run --release
```

The first build downloads and compiles the dependencies, so it takes the longest. After that
you can start the program directly:

```sh
./target/release/tuios_rust          # macOS, Linux, Raspberry Pi
```

```powershell
.\target\release\tuios_rust.exe      # Windows
```

> [!IMPORTANT]
> Always start tuiOS from the project folder. It looks for `config/` and `downloads/` in the
> current directory.

### Android

Install [Termux](https://f-droid.org/packages/com.termux/), open it and run:

```sh
curl -fsSL https://raw.githubusercontent.com/benmulligan4/tuiOS/tuiOS/x/android-setup.sh | bash
```

Then type `tuios` to start. The [phone and tablet guide](docs/mobile-setup.md) covers the
manual steps, touch, and Android's limitations. iOS isn't supported.

### Updating

```sh
git pull
cargo build --release
```

You can also update from inside tuiOS: turn on **Settings › Developer › Developer Mode**, then
choose **Update & Run Latest**.

## Controls

| Key | Action |
| --- | --- |
| `↑` `↓` `←` `→` or `W` `A` `S` `D` | Move |
| `Enter` or `E` | Open or select |
| `Backspace` or `Q` | Go back, or close the current app |
| `Tab` | Move between the navbar and the main area |
| `Shift+Tab` | Switch between running apps |
| `F12` | Open the Task Manager |
| `[` `]` | Change tab in the Task Manager and Clock |
| `?` | Show shortcuts in Clock and Notes |
| `Esc` | Close a dialog, Clock, Notes or the App Store. Anywhere else, quit tuiOS |

- **Number pad:** `8` `2` `4` `6` move, `9` selects and `7` goes back.
- **Hotkeys:** assign an app or dashboard to a number key in **Settings › Hotkeys**, then
  press it on the home screen. Use `1`, `3` or `5`, because the other digits are reserved for
  the number pad controls above.
- **Apps from the App Store** receive most keys directly, including `Esc` and `Q`. tuiOS keeps
  `Tab`, `Shift+Tab`, `F12`, `Backspace` (which closes the app) and the number pad digits
  above, so `7` also closes the app.
- **Changing keys:** set your own keys for `Tab`, `Shift+Tab` and `F12` in
  **Settings › Button Mapping**.
- **Touch and mouse:** turn on in **Settings › Touchscreen**.

To quit, choose **System › Shutdown**. tuiOS asks first if apps are still running.

## App Store

Open **System › App Store**, pick an app and choose **Install**. tuiOS offers up to three ways
to install it:

| Option | What it runs | Where it goes |
| --- | --- | --- |
| PATH | `cargo install` | `~/.cargo/bin` |
| PATH from Git | `cargo install --git` | `~/.cargo/bin` |
| Downloads | `git clone`, then a release build | `downloads/` in the project folder |

Installs run one at a time in a queue, and you can read each one's output. Installed apps
appear in the **Apps** menu and open inside tuiOS, or in their own window if you prefer.

Choose **Browse Awesome Ratatui** to find more apps and add them to your store. These are
marked *Experimental*, because they haven't been checked with tuiOS.

> [!NOTE]
> App Store apps are third-party projects with their own authors and licenses. Installing one
> downloads and compiles its code on your machine, so check its repository first.

## Configuration

Change settings inside tuiOS. They're saved in the project folder, and Git ignores all of
these files, so updating won't overwrite them:

| Path | Contents |
| --- | --- |
| `config/settings.json` | Your settings |
| `config/apps.json`, `config/dashboards.json` | Installed apps and dashboards |
| `config/notes.json`, `config/clock.json` | Your notes, alarms, timers and cities |
| `downloads/` | Apps built from source, and saved READMEs |
| `backups/` | Exported settings |
| `tuios.log`, `logs/` | Logs. You can also read these in **System › Logs** |

Two files in `config/` are part of the project: `default-settings.json` holds the settings new
installs start with, and `registered-apps.json` is the App Store's app list.

To go back to the defaults, use **Settings › Backup & Restore**. Your current settings are
backed up first.

## Troubleshooting

| Problem | Fix |
| --- | --- |
| The build fails with a "requires rustc" error | Run `rustup update`. tuiOS needs Rust 1.89 or newer. |
| `linker 'cc' not found` | Install a C compiler. See [the requirements](#1-install-the-requirements). |
| Settings or apps are missing | Start tuiOS from the project folder. |
| Boxes, graphs or the map look broken | Use a monospace font with box-drawing and braille characters. |
| Colours look wrong | Use a terminal with true colour support, such as iTerm2, WezTerm, kitty or Windows Terminal. |
| The layout looks cramped | Make the window bigger or the text smaller. About 100 columns by 30 rows works well. |
| An app won't install or start | Check its output in the App Store queue, then **System › Logs**. |

## Development

```sh
cargo run      # debug build
cargo test     # run the tests
```

```text
config/              Default settings and the App Store's app list
docs/                Guides and images
src/
├── app_store/       App Store, install queue and README viewer
├── applications/    Built-in apps
├── dashboards/      Built-in dashboards, and running installed apps
├── settings/        Settings pages, backups and updates
├── task_manager/    Task Manager, system metrics and app switcher
├── touch/           Touch input and the touch bar
├── touchscreen/     Touchscreen page
├── tuios/           Main loop, navbar, sessions, boot animation and tutorial
└── utilities/       Logging, crash reports and on-screen keyboard
x/                   Setup and maintenance scripts (.sh and .bat)
```

The scripts in `x/` need Python 3:

| Script | What it does |
| --- | --- |
| `x/setup.sh` | Reinstalls everything listed in your `config/apps.json` and `config/dashboards.json` |
| `x/test-registered-apps.sh` | Tests every install method for the App Store's apps in a temporary folder |
| `x/android-setup.sh` | Installs or updates tuiOS in Termux. Doesn't need Python installed first |

Found a bug or have an idea? [Open an issue](https://github.com/benmulligan4/tuiOS/issues).

## Author

Made by **Ben Mulligan**: [website](https://benmulligandev.com/) ·
[LinkedIn](https://www.linkedin.com/in/ben-mulligan-87972323b/)

## License

tuiOS is available under the [MIT License](LICENSE).
