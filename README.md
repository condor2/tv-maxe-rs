<div align="center">

<img src="data/icons/hicolor/scalable/apps/TvMaxe.svg" width="96" alt="TV-Maxe icon">

# TV-Maxe

**Internet TV and radio player for Linux**

A from-scratch Rust rebuild of the classic TV-Maxe, with GTK 4 and libmpv.

[![CI](https://github.com/condor2/tv-maxe-rs/actions/workflows/ci.yml/badge.svg)](https://github.com/condor2/tv-maxe-rs/actions/workflows/ci.yml)
[![License: GPL v3+](https://img.shields.io/badge/license-GPL--3.0--or--later-blue.svg)](LICENSE)
![Rust 1.92+](https://img.shields.io/badge/rust-1.92%2B-orange.svg)
![GTK 4](https://img.shields.io/badge/GTK-4.14%2B-4a86cf.svg)

<img src="docs/screenshot.png" width="800" alt="TV-Maxe main window">

</div>

TV-Maxe keeps the window layout of the original application by Ovidiu Nițan and opens its channel
lists, but it is a complete rewrite and contains no code from the original project.

> [!NOTE]
> TV-Maxe ships without channel lists. Only add lists you have the right to use.

## Contents

- [Features](#features)
- [Installation](#installation)
- [Usage](#usage)
- [Favourites and zapping](#favourites-and-zapping)
- [Media keys and desktop controls](#media-keys-and-desktop-controls)
- [Audio tracks](#audio-tracks)
- [Recording](#recording)
- [Sleep timer](#sleep-timer)
- [Xtream Codes accounts](#xtream-codes-accounts)
- [Supported list formats](#supported-list-formats)
- [Language](#language)
- [Data and settings](#data-and-settings)
- [KDE Plasma](#kde-plasma)
- [Development](#development)
- [Troubleshooting](#troubleshooting)
- [Roadmap](#roadmap)
- [License](#license)

## Features

- **TV and radio tabs** with channel logos and a *Channel list* picker for each subscription
- **TV guide (EPG)** from XMLTV (`.xml` / `.xml.gz`): what is on now under every channel, and the
  current programme with its progress and the next one under the video
- **Subscriptions** from the internet or from disk (TV-Maxe `.db`, M3U, PLS, XSPF), which can be
  enabled, disabled and updated
- **Xtream Codes accounts**: sign in to an IPTV panel with a server, user name and password; the live
  channels and their groups are loaded automatically
- **Several sources per channel**: when one URL fails, the next is tried automatically; right-click a
  channel to pick a source yourself, and the info bar shows which one is playing (*source 2/3*)
- **My channels**: your own channels, added by hand, editable from the right-click menu and exportable
  as a TV-Maxe `.db`
- **Large lists**: filter by group, diacritics-insensitive search, logos downloaded only for the
  visible rows (a 12,000-channel list loads in about two seconds)
- **Per-channel HTTP headers** (`http-referrer`, `http-user-agent`, `#EXTVLCOPT`) for servers that
  require them
- **Smooth playback on slow machines**: switches to mpv's fast scaling on software OpenGL or when too
  many frames are dropped
- **Favourites**: star the channels you watch most and show only them with one click
- **Keyboard zapping**: Page Up / Page Down, channel numbers typed on the keyboard, Backspace for the
  last channel watched, with the channel shown over the video
- **Media keys and desktop controls** (MPRIS): play/pause, stop, next/previous channel and volume
  from the keyboard, the sound applet or `playerctl`, with the channel shown
- **Audio track selection** for channels with several languages, with preferred languages that
  are picked automatically
- **Hidden channels**: take the ones that do not work, or that you never watch, out of the list
- **Aspect ratio** (automatic, 16:9 or 4:3) for channels that look squashed or stretched, remembered
  for each channel
- **Recording and scheduler**: record the channel you are watching with one click, or schedule
  recordings (once, daily or weekly) from the channel menu or the Recordings window
- **The screen stays on** while a TV channel plays; with radio it may turn off, and paused or
  stopped playback changes nothing.
- **Sleep timer**: stops playback, quits, suspends or shuts down the computer after a while,
  with the volume fading out
- **Imports** the old TV-Maxe local list (`~/.tvmaxe/userlist.db`) on first start
- **English and Romanian** interface, following the system language or chosen in *Preferences*
- Works on **Wayland and X11**

## Installation

### 1. Dependencies

You need Rust 1.92 or newer, GTK 4.14 or newer and libmpv.

| Distribution | Command |
|---|---|
| Arch Linux | `sudo pacman -S --needed base-devel rust gtk4 mpv` |
| Debian / Ubuntu 24.04+ | `sudo apt install build-essential pkg-config libgtk-4-dev libmpv-dev`, plus Rust from [rustup.rs](https://rustup.rs) |
| Fedora | `sudo dnf install gcc pkgconf-pkg-config gtk4-devel mpv-libs-devel rust cargo` |

### 2. Install

Run the script as your normal user, not as root. It asks for `sudo` only to copy the files.

```sh
git clone https://github.com/condor2/tv-maxe-rs.git
cd tv-maxe-rs
./install.sh
```

The script checks the dependencies, builds the release binary and installs:

| File | Path |
|---|---|
| Program | `/usr/local/bin/tvmaxe` |
| Menu entry | `/usr/local/share/applications/TvMaxe.desktop` |
| Icon | `/usr/local/share/icons/hicolor/scalable/apps/TvMaxe.svg` |

If a step fails, the previously installed version is restored. To install somewhere else, set the
prefix: `PREFIX=/usr ./install.sh`.

### Uninstall

```sh
./uninstall.sh            # removes the program; your channels and settings are kept
./uninstall.sh --purge    # also deletes ~/.local/share/tvmaxe
```

If you installed with a custom prefix, pass the same one: `PREFIX=/usr ./uninstall.sh`.

## Usage

Start **TV-Maxe** from the application menu (*Multimedia*), or from a terminal:

```sh
tvmaxe                         # normal start
tvmaxe ~/lists/channels.m3u    # add a subscription from a file
tvmaxe https://…/list.m3u      # add a subscription from a URL
```

Add your channel lists in **Channels → Subscriptions…**, then double-click a channel to play it.

Right-click a channel for more:

| Menu item | What it does |
|---|---|
| Play | Plays the channel from its first source |
| Add to / Remove from favourites | Stars the channel (★) or removes the star |
| Source → 1, 2, 3… | Plays a specific URL (shown for channels with several sources). If it fails, the next ones are tried, then the earlier ones; ▶ marks the source that is playing |
| Record now | Starts recording the channel (until you stop it) |
| Schedule recording… | Opens the schedule form for the channel |
| Edit channel… | Changes the name, type and URLs of a channel in *My channels* (one URL per line, in order of preference) |
| Delete channel | Removes a channel from *My channels* |
| Hide channel | Takes a channel of a subscription out of the list, also after list updates. **Channels → Hidden channels…** brings it back |

Channels that come from a subscription cannot be edited, because the next list update would
overwrite them; add your own version to *My channels* instead.

### Keyboard shortcuts

| Key | Action |
|---|---|
| Double-click, Enter | Play the selected channel |
| Ctrl+B | Subscriptions |
| Ctrl+R, F5 | Update the lists |
| Ctrl+N | Add a channel |
| Ctrl+, | Preferences |
| Page Down / Page Up | Next / previous channel |
| 0–9 | Channel number (1 = first channel in the list) |
| Backspace | Last channel watched |
| A | Next audio track |
| M | Sound off / on |
| Right click on the video | Menu: playback, mute, audio track, aspect ratio, fullscreen, recording |
| Ctrl+D | Add the current channel to the favourites / remove it |
| Ctrl+Shift+R | Record the current channel / stop recording it |
| Ctrl+J | Recordings |
| Ctrl+T | Sleep timer |
| Ctrl+F | Search |
| F11, double-click on the video | Fullscreen (Esc leaves it) |
| F9 | Hide or show the channel list |
| Ctrl+Q | Quit |

### Preferences

**Tools → Preferences…** has the interface language, hardware decoding, network buffer, connection
timeout, video quality (*Automatic*, *Best quality*, *Fast*), preferred audio languages, the
User-Agent for lists and streams, TV guide addresses, the recordings folder, updating the lists at
startup, logo downloads and playing the last channel on startup. Changes apply immediately, except
for the language, which needs a restart.

## Favourites and zapping

- Click **☆** under the video (Ctrl+D), or right-click a channel → **Add to favourites**. Favourite
  channels get a ★ in the list.
- Choose **★ Favourites** in the *Channel list* picker (or **View → Show favourites**) to see only
  them. The entry appears once you have at least one favourite, separately for TV and radio.
- Favourites are kept by channel URL, so they survive list updates and work across subscriptions.

Zapping works on the list **as it is shown** in the current tab: search, group filter and
favourites included, so with *★ Favourites* selected Page Up / Page Down go only through your
favourites.

| Key | What it does |
|---|---|
| Page Down / Page Up | Next / previous channel, wrapping around at the end of the list |
| 0–9 | Type a channel number; it switches after a short pause (*12* = the twelfth channel shown) |
| Backspace | Back to the channel you watched before |

The channel number and name appear over the video for a few seconds. The keys are ignored while
you type in the search field.

## Media keys and desktop controls

TV-Maxe appears on the session bus as an [MPRIS](https://specifications.freedesktop.org/mpris-spec/latest/)
player (`org.mpris.MediaPlayer2.tvmaxe`), so the desktop can control it:

| From the desktop | In TV-Maxe |
|---|---|
| Play / Pause / Play-Pause key | Resume, pause or toggle playback |
| Stop key | Stop the channel |
| Next / Previous key | Next / previous channel in the list as shown (like Page Down / Page Up) |
| Volume slider of the sound applet | The volume of TV-Maxe |
| Player name in the panel or lock screen | Raises the window; *Quit* closes it |

The channel name is shown as the title. It works with GNOME, KDE Plasma, Xfce and anything that
speaks MPRIS:

```sh
playerctl -p tvmaxe play-pause
playerctl -p tvmaxe next
playerctl -p tvmaxe metadata
```

There is nothing to set up; without a session bus the feature stays idle.

## Audio tracks

When a channel has more than one audio track, an **audio track** button (♪) appears under the video,
next to fullscreen. It lists the tracks with their language, codec and channels (*English (AAC,
5.1)*); press **A** to go to the next one.

To have your language chosen automatically, set **Preferences → Preferred audio languages** to a
list in order of preference, for example `ro, en`. Two- and three-letter codes both work (`ro`,
`ron`, `rum`).

## Recording

| How | What it does |
|---|---|
| **●** button (Ctrl+Shift+R) | Records the channel you are watching until you press it again |
| Channel menu → **Record now** | The same, for any channel, without switching to it |
| **Next …** under the video | Schedules the next programme from the TV guide, 2 minutes early and 5 minutes late, since broadcasts rarely run exactly on time |
| Channel menu → **Schedule recording…** | Schedules a recording: date, start, end (an end before the start is the next day) and repeat (once, every day, every week) |
| **Tools → Recordings…** (Ctrl+J) | Lists running, scheduled and finished recordings: stop, edit or cancel them, play a finished one in TV-Maxe, show it in its folder or save a copy as MP4 or MKV |

While something is being recorded, the status bar shows a red **● REC**; click it to open the
Recordings window. Quitting TV-Maxe during a recording asks first, and keeps what was recorded.

How it works:

- Recordings are written to **`~/Videos/TV-Maxe`** (change it in *Preferences*), as
  `Channel 2026-10-14 20.30 - Title.ts`.
- The stream is saved **as it arrives, without re-encoding** (MPEG-TS), by a separate, hidden mpv
  instance. It does not depend on what you are watching, so you can watch one channel and record
  another, or record several at once. Each recording opens its own connection to the server: lists
  that allow a single connection per account cannot play and record at the same time.
- **Save as…** in the Recordings window makes an MP4 or MKV copy, for devices that do not play `.ts`
  files. Nothing is re-encoded, so it takes seconds and loses no quality; the parts of an interrupted
  recording are joined, and the original stays. It needs the `ffmpeg` program (package `ffmpeg`).
- Like playback, a recording tries the channel's other sources when one fails. If the stream drops
  in the middle, it reconnects and continues in a new part (`… (2).ts`).
- **TV-Maxe must be running** for scheduled recordings to start. A recording whose time passed
  while TV-Maxe was closed is marked *Missed*; a repeating one moves on to its next occurrence.

## Sleep timer

**Tools → Sleep timer…** (Ctrl+T) sets what happens and when:

- **After:** a number of minutes (one click for 15, 30, 45, 60, 90 or 120).
- **Then:** stop playback, quit TV-Maxe, suspend the computer or shut it down. Suspend and shut down
  go through logind and are offered only when the system allows them.

The countdown (**☾ 29:41**) stays in the status bar; click it to change or cancel the timer. The
volume fades out during the last 30 seconds. A running recording is never cut off: if one is in
progress when the time is up, TV-Maxe only stops playback and stays open.

## Xtream Codes accounts

Many IPTV providers give you a server, a user name and a password instead of a list. Add them from
**Channels → Xtream Codes account…**, or from the **Xtream Codes…** button in *Subscriptions*:

1. Type the server (`http://example.com:8080`; a pasted `…/get.php?…` or `…/player_api.php` address
   is cleaned up for you), the user name and the password.
2. TV-Maxe asks the panel for the account, the live categories and the live channels, and reports a
   wrong password or an expired account in plain words.

Details:

- A *Subscriptions* address like `http://server/player_api.php?username=…&password=…` works too.
  A `get.php` address stays a plain M3U list.
- Only **live channels** are loaded (no movies or series). Channels whose category contains
  *radio* go to the Radio tab.
- Each channel has two sources: MPEG-TS first, HLS (`.m3u8`) as the fallback, when the panel offers
  both.
- The password is hidden in the interface. The subscription is named after the server.
- Most panels allow only a few simultaneous connections per account: while a recording runs, watching
  another channel counts as a second connection.

## Supported list formats

The format is detected from the content, not from the file extension.

| Format | Details |
|---|---|
| TV-Maxe `.db` | SQLite with `info`, `tv_channels`, `radio_channels`; icons as base64 PNG (0.x) or blob (NG); `streamurls` as JSON |
| TV-Maxe text (old) | `\|tvchannels\|\|newchannel\|Name\|-\|url\|-\|logo…` |
| M3U / M3U8 | `tvg-id`, `tvg-logo`, `group-title`, `#EXTGRP`, `url-tvg` / `x-tvg-url`, `radio="true"`, `http-referrer`, `http-user-agent`, `#EXTVLCOPT` |
| PLS, XSPF | Titles and addresses; in XSPF also logos and fallback URLs. Channels go to radio or TV by the kind of stream |

HTTP headers may also follow an address, as in Kodi lists:
`http://example.org/live.m3u8|User-Agent=VLC&Referer=https://example.org/`.

In M3U files, consecutive URL lines after the same `#EXTINF` become fallback URLs of one channel.

**TV guide:** the address comes from the list (`url-tvg` in M3U, `epgurl` in TV-Maxe, `xmltv.php` of
an Xtream panel) or from *Preferences → TV guide*. Channels are matched by `tvg-id`, then by name,
ignoring diacritics, notes in brackets and HD/FHD suffixes, unless the two are for different
countries. Only the channels in your enabled lists and the next four days are kept; the guide is
downloaded again after 12 hours.

## Language

The interface is in **English**, or in **Romanian** on a Romanian system. The language is picked
like for any Linux program, from `LANGUAGE`, then `LC_ALL`, `LC_MESSAGES` and `LANG`, or chosen in
**Preferences → Language** (it takes effect after a restart). While Preferences is set to
*Automatic*, the language can also be chosen for one run:

```sh
LANGUAGE=ro tvmaxe    # Romanian
LANGUAGE=en tvmaxe    # English
```

Translations are ordinary gettext files, `po/<language>.po`. They are compiled into the binary, so
there are no extra files to install; a text that is not translated yet is shown in English.

### Adding or updating a translation

You need gettext and the [build dependencies](#1-dependencies), but no Rust knowledge.

1. Create the file for your language, for example German: `scripts/update-translations.sh de`
   (an existing language: `scripts/update-translations.sh`).
2. Translate `po/de.po` with [Poedit](https://poedit.net) or a text editor. Keep `%1`, `%2`… and
   `%n`: they are replaced with names and numbers.
   In the header, fill in `X-Language-Name` (*Deutsch*): the name shown in *Preferences*, where the
   language appears by itself.
3. Try it: `LANGUAGE=de cargo run`, then `cargo test -p tvmaxe-core i18n`.

The menu entry is translated separately, in [`data/TvMaxe.desktop`](data/TvMaxe.desktop).

## Data and settings

Everything is stored in one SQLite database, `~/.local/share/tvmaxe/tvmaxe.db`:

| Table | Contents |
|---|---|
| `subscriptions` | Subscriptions: name, URL, enabled, last update, last error |
| `channels` | Local copy of the channels, so TV-Maxe starts without internet too |
| `epg_sources`, `epg_channels`, `epg_programmes` | The downloaded TV guide |
| `logos` | Downloaded logos, shrunk to 128 pixels; failures are remembered and not retried on every start |
| `recordings` | Recordings: channel and URLs, start, end, repeat, status and the files written |
| `settings` | Preferences (`pref.*`), volume, window size, tab and last channel |

## KDE Plasma

TV-Maxe is a GTK 4 application, not Qt/Kirigami. It runs normally on Plasma (Wayland and X11), but
it looks like a GTK application. For a better fit:

- Install the Breeze theme for GTK (`breeze-gtk` on Arch, `breeze-gtk-theme` on Debian/Ubuntu) and
  select it in *System Settings → Application Style → Configure GNOME/GTK Application Style*.
- For the KDE file dialog, install `xdg-desktop-portal-kde` and set `GDK_DEBUG=portals`. Without it,
  GTK 4 uses its own file dialog outside Flatpak.

## Development

### Build and run

```sh
cargo build --release
./target/release/tvmaxe
cargo run -p tvmaxe-core --example inspect -- list.db    # print what a list contains
```

All application code is Rust. GTK 4 (interface) and libmpv/FFmpeg (video) are system libraries.
SQLite is compiled into the binary (`rusqlite` with `bundled`).

### Tests

```sh
cargo test --workspace                   # unit tests + translation coverage, no display needed
scripts/integration-tests.sh x11         # integration tests on Xvfb
scripts/integration-tests.sh wayland     # integration tests on headless Weston
```

The integration tests run the real application with libmpv and GTK on a virtual display with
software OpenGL. They need no internet: the video is generated by mpv (`lavfi`) or, for the
recording tests, by `ffmpeg` (H.264/AAC), and the HTTP server is local. Without ffmpeg the recording
tests are skipped (in CI they are mandatory).

| Test | What it checks |
|---|---|
| [`mpris.rs`](crates/tvmaxe/tests/mpris.rs) | TV-Maxe on a private `dbus-daemon`, driven by a second D-Bus connection: name and properties, Play / Pause / PlayPause / Stop, Next / Previous, Volume (set and clamped), `PropertiesChanged` for changes made in the window; the screen kept on while a TV channel plays, against stand-in desktop services |
| [`player.rs`](crates/tvmaxe/tests/player.rs) | mpv under a non-C locale; playback **and rendering** in GtkGLArea (a capture of the video area must show the colour bars); fallback URLs; failure when every URL fails; switching away from a dead URL (its late error must not fail the new channel); Referer / User-Agent headers; pause and stop; stop and play again; radio; choosing an audio track by preferred language and by hand |
| [`ui.rs`](crates/tvmaxe/tests/ui.rs) | Main window and menu; a subscription from a local M3U; an Xtream Codes account against a fake panel (the password never shown); playback with a fallback URL; choosing a source; editing a channel in *My channels*; the ● button, a scheduled recording, a missed daily one; the schedule form; the sleep timer (and that it never ends a recording); favourites, zapping by key, by number and back; hiding channels and bringing them back; mute, the aspect ratio kept per channel and the menu of the video; every dialog opened and closed three times; F9; closing the window during playback |
| [`xtream.rs`](crates/tvmaxe-core/tests/xtream.rs) | The Xtream Codes client against a fake panel on a local socket: channels and groups, radio, wrong password, expired account, a server that is not a panel, a panel that is down (no display needed) |
| [`recorder.rs`](crates/tvmaxe/tests/recorder.rs) | The recording engine: a usable MPEG-TS file, fallback URLs, failure when every URL fails, reconnecting into a new part (no display needed) |
| [`translations.rs`](crates/tvmaxe/tests/translations.rs) | `po/tvmaxe.pot` has every `tr("…")` of the code, the Romanian translation is complete, and no language has unused entries |

Any GTK warning (for example *"A window is shown after it has been destroyed"*) fails the test.
Without a display, `cargo test` skips the integration tests; `TVMAXE_REQUIRE_DISPLAY=1` makes them
mandatory, and `TVMAXE_TEST_CAPTURE=/tmp/capture.png` saves the video capture.

**CI** ([`ci.yml`](.github/workflows/ci.yml), Ubuntu 24.04) runs `cargo fmt --check`,
`cargo clippy -D warnings`, `shellcheck`, `cargo test`, and the integration tests on both X11 and
Wayland. The video capture and the mpv log are kept as artifacts.

### Project layout

```text
crates/tvmaxe-core/          no UI, fully unit-tested
  src/formats/               list detection and parsers (TV-Maxe .db, TV-Maxe text, M3U, PLS, XSPF), .db export
  src/formats/xtream.rs      Xtream Codes: account, API addresses, channels from the JSON answers
  src/epg.rs                 XMLTV parser (gzip, filtering, name matching)
  src/db.rs                  SQLite storage: subscriptions, channels, logos, guide, recordings, settings
  src/net.rs                 downloads of lists, logos and guides (worker threads)
  src/recording.rs           recordings: model, scheduling rules, file names
  src/i18n.rs, src/i18n/     tr / trn / fill and the reader for the .po files
crates/tvmaxe/               GTK 4 application
  src/main.rs                the binary: calls tvmaxe::run()
  src/lib.rs                 application, menu and style
  src/window.rs, window/     main window, playback, subscriptions, logos, guide, recording scheduler, sleep timer,
                             keeping the screen on
  src/channel_list.rs        TV / Radio tab
  src/dialogs/               Subscriptions, Xtream Codes account, Add channel, Preferences, Recordings, Sleep timer, About
  src/settings.rs            preferences stored in SQLite
  src/sleep.rs               sleep timer: actions, volume fade, countdown text
  src/mpris.rs               MPRIS D-Bus service (media keys, sound applet, playerctl)
  src/player/mod.rs          Player facade and Backend trait
  src/player/mpv/            libmpv backend rendering into a GtkGLArea (render.rs: render API wrapper); headless recorder
  tests/                     integration and translation tests
po/                          translations: tvmaxe.pot (template) and one .po file per language
data/                        .desktop file and icon
install.sh, uninstall.sh     system-wide install / uninstall
scripts/integration-tests.sh integration tests on Xvfb or headless Weston
scripts/update-translations.sh updates po/ after texts changed in the code
```

### Video backend

The interface talks to `Player` ([`player/mod.rs`](crates/tvmaxe/src/player/mod.rs)), not to mpv
directly. `Player` holds the channel logic: the URL list, switching to the next URL when one fails,
state and pause. A backend implements only the simple operations of the `Backend` trait:

| Method | Purpose |
|---|---|
| `widget()` | The widget that shows the picture |
| `load(url, http)` / `stop()` | Start / stop a URL |
| `set_paused`, `is_paused`, `set_volume`, `position` | Playback controls |
| `apply_settings` | Playback preferences (hwdec, buffer, timeout, User-Agent, quality) |
| events | `Connecting`, `Playing`, `Buffering(%)`, `Ended`, `Failed(message)` |

The only backend today is `mpv` (default Cargo feature). A new one, such as libVLC 4 once it is
stable, needs a `player/<name>/` module, a Cargo feature and a branch in `create_backend()`; the
rest of the application stays the same.

## Troubleshooting

| Problem | What to do |
|---|---|
| A channel does not play | Run `TVMAXE_MPV_LOG=/tmp/mpv.log tvmaxe` and check the full mpv log. Some servers need a specific User-Agent (*Preferences*). |
| Choppy video on an old computer | Set *Preferences → Video quality* to *Fast*. On software OpenGL this happens automatically. |
| TV-Maxe is missing from the menu | Log out and back in. If `/usr/local/share` is not in `XDG_DATA_DIRS`, reinstall with `PREFIX=/usr ./install.sh`. |
| Radio plays no sound | Check that an audio output (PipeWire or PulseAudio) is running. |

## Roadmap

- [x] Recording and scheduler
- [x] Sleep timer
- [x] Favourites, keyboard zapping, audio track selection
- [x] MPRIS (media keys, sound applet, `playerctl`)
- [x] Xtream Codes accounts (live channels)
- [ ] AUR and Flatpak packages
- [ ] More interface languages

## License

TV-Maxe is free software, released under the
[GNU General Public License, version 3 or later](LICENSE) (`GPL-3.0-or-later`).

The original TV-Maxe was created by **Ovidiu Nițan**. This rewrite keeps the credit to the original
author but contains no code from the original project.
