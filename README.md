<div align="center">

<img src="app/icons/128x128@2x.png" width="112" alt="Ditto-RS icon">

# Ditto-RS

**A fast, keyboard-first clipboard manager for Windows, macOS and Linux.**<br>
A cross-platform re-creation of [Ditto](https://github.com/sabrogden/Ditto), written in Rust.

[![Latest release](https://img.shields.io/github/v/release/krynv/ditto-rs?style=flat-square&color=5a57d6&label=release)](https://github.com/krynv/ditto-rs/releases/latest)
[![CI](https://img.shields.io/github/actions/workflow/status/krynv/ditto-rs/ci.yml?branch=main&style=flat-square&label=CI)](https://github.com/krynv/ditto-rs/actions/workflows/ci.yml)
![Platforms](https://img.shields.io/badge/platforms-Windows%2C%20macOS%20and%20Linux-5a57d6?style=flat-square)
[![Licence: GPL-3.0](https://img.shields.io/badge/licence-GPL--3.0-2f80ed?style=flat-square)](LICENSE)

[**⬇ Download**](https://github.com/krynv/ditto-rs/releases/latest) &nbsp;-&nbsp; [**Website and live demo**](https://krynv.github.io/ditto-rs/) &nbsp;-&nbsp; [Features](#features) &nbsp;-&nbsp; [Keyboard](#keyboard) &nbsp;-&nbsp; [Build from source](#build-from-source)

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/screenshots/demo-dark.gif">
  <img src="docs/screenshots/demo-light.gif" width="680" alt="Ditto-RS in use. Typing narrows the list of clips. A train ticket is found by the words in its picture, a line of its text is copied from the preview and Enter pastes it into a note. Ctrl + ` brings the window back.">
</picture>

</div>

Ditto-RS keeps a searchable history of everything you copy (text, rich text, images and
files). Press **Ctrl + \`** anywhere, type a few letters and hit **Enter**: the clip is pasted
straight into the app you were using. If you have used Ditto on Windows you already know how
it works. Now it works on your Mac and your Linux box too.

## Download

Grab the latest build from the **[Releases page](https://github.com/krynv/ditto-rs/releases/latest)**:

| Platform | Download | First launch |
|---|---|---|
| **macOS** 10.15+ (Apple silicon & Intel) | `Ditto-RS_<version>_universal.dmg` | The app is not notarised yet. After the first launch attempt, open **System Settings → Privacy & Security** and click **Open Anyway** (or run `xattr -dr com.apple.quarantine /Applications/Ditto-RS.app`). Allow **Accessibility** access when asked so it can paste for you. |
| **Windows** 10/11 | `Ditto-RS_<version>_x64-setup.exe` or `.msi` | SmartScreen may warn about an unknown publisher: **More info → Run anyway**. |
| **Linux** | `.AppImage`, `.deb` or `.rpm` | Needs WebKitGTK 4.1 and an AppIndicator-capable tray. See [Wayland notes](#platform-notes). |

Ditto-RS lives in the system tray / menu bar. Launching it again opens the quick-paste window.

## Features

<table>
<tr>
<td width="50%"><img src="docs/screenshots/special-paste.png" alt="The menu of a clip with the Special Paste list open beside it and UPPER CASE chosen"></td>
<td width="50%"><img src="docs/screenshots/organise.png" alt="The list in the dark theme: one clip pinned to the top, two in a group and one with its own hotkey"></td>
</tr>
<tr>
<td align="center">Right-click a clip for Special Paste</td>
<td align="center">Pinned clips, groups and hotkeys, in the dark theme</td>
</tr>
<tr>
<td colspan="2"><picture>
<source media="(prefers-color-scheme: dark)" srcset="docs/screenshots/compare-dark.png">
<img src="docs/screenshots/compare-light.png" alt="The compare window with two versions of a travel plan side by side: the changed words are marked, one line was removed and one was added">
</picture></td>
</tr>
<tr>
<td align="center" colspan="2">Two clips compared, with the words that changed marked</td>
</tr>
<tr>
<td width="50%"><img src="docs/screenshots/qr-code.png" alt="A clip shown as a QR code in the dark theme, with the buttons Copy Image, Save Image and Close"></td>
<td width="50%"><img src="docs/screenshots/ukrainian.png" alt="The list of clips and the Special Paste menu in Ukrainian"></td>
</tr>
<tr>
<td align="center">A clip as a QR code (go on, scan it)</td>
<td align="center">28 languages besides English: here Ukrainian</td>
</tr>
</table>

- **Everything you copy, kept**: plain text, HTML, RTF, images (with thumbnails) and file lists,
  stored locally in SQLite. Copy something again and it simply jumps back to the top.
- **Find as you type**: the list narrows to the clips that contain your text. Press **Contains** at
  the bottom right for wildcards (words are ANDed, with `OR`, `NOT`, `"exact phrases"` and `*`) or
  regular expressions. `/f` adds the full text and `/q` the quick-paste text.
- **Find images by the text in them**: screenshots and other image clips are read on your
  computer (OCR), so typing a word that appears in a picture finds it. Ditto can't do this.
- **Paste where you were**: focus goes back to the previous app and the paste keystroke is sent
  for you. **Shift + Enter** pastes plain text. A small bar marks the clips you have pasted.
- **Special Paste**: UPPER / lower / Capitalise / Sentence / Invert case, trim, CamelCase,
  ASCII only, remove or add line feeds, append the current time, Slugify, Typoglycaemia, Posixify
  paths and combine several images side by side or stacked.
- **Multi-paste**: select several clips and paste them together (your separator, oldest first,
  with their formatting).
- **Edit your clips**: **F2** opens a clip in an editor with a toolbar for fonts, sizes, colours,
  bold, italic, alignment, indents and bullets. A formatted clip keeps its formatting and a plain
  one stays plain until you format it.
- **Organise**: sticky clips pinned to the top, groups and sub-groups, manual ordering, titles,
  "never auto delete" and *quick-paste text* to find a clip by a short name.
- **Hotkeys everywhere**: open the window, paste clips 1 to 10 without opening it, give any clip
  its own global hotkey or paste the clipboard as plain text.
- **Your own shortcuts**: give more than a hundred commands of the window the keys you like, also
  two keys pressed one after the other. *Options → Keyboard* says when two of them clash.
- **Send To your other computers**: add them as friends in *Options → Friends*, then use
  *Send To* in a clip's menu or tick *Send All Copies* to pass every copy on as it is made. It is
  made for Windows, macOS and Linux in any mix. Ditto-RS speaks Ditto's own network protocol
  and encryption, so the original Ditto on Windows can be a friend too. Receiving is off until you
  switch it on and there is no built-in password.
- **Copied files on your other computers**: send a clip of copied files and only their list
  travels. The files themselves are fetched when the clip is pasted and only by computers you
  have sent it to. Between two Ditto-RS they travel encrypted. To and from Ditto they do not,
  because that is how Ditto sends them. Fetched files are deleted after an hour (those of the last
  paste after a day) and when Ditto-RS closes.
- **Import and export**: *Export Clip(s)* writes the selected clips to a file and *Import Clip(s)*
  reads them back. The files are Ditto's own `.dto` files, so clips go from one program to the other.
- **Custom formats**: programs put more on the clipboard than text and pictures, such as the cells
  of a spreadsheet with their formulas. Add a format in *Options → General* and it is saved and
  pasted with the clip.
- **Copy buffers**: five extra clipboards, each with its own Copy, Cut and Paste hotkey. Copy into
  buffer 2 in one app and paste it in another: the normal clipboard is left as it was.
- **Compare two clips**: select two text clips and choose *Compare* to see them side by side with
  the changed words marked. If you would rather use your own diff program, as Ditto does, name it
  in *Options → Quick Paste*.
- **QR codes**: *View as QRCode* shows a clip's text as a QR code for a phone to scan. The code is
  made on your own computer.
- **Scripts**: Ditto's *On Copy Scripts* and *On Paste Scripts* work here too. They are small
  ChaiScript programs that look at a clip, change it, file it in a group or stop it from being
  saved. Scripts made for Ditto run here too, apart from a few seldom used parts of the language.
  They cannot reach files, the network or other programs.
- **Private by design**: your history stays on your own disk. Nothing is sent anywhere unless you
  set up *Send To* for computers you name. Copies that password managers mark as secret are
  skipped and you can exclude apps by name.
- **Moving from Ditto?** *Options → Database → Import Ditto Database…* brings over your clips,
  groups, sticky clips, quick-paste text and hotkeys from `Ditto.db`.
- **Easy on the eyes**: an *Interface size* setting makes everything larger or smaller at once,
  from 75% to 300%: text, pictures and both windows. **Ctrl/⌘ +** and **Ctrl/⌘ -** do the same
  from the keyboard.
- **Languages**: choose one of 28 languages besides English in *Options → General*. Text the two
  programs share comes from Ditto's translators. Corrections are welcome.
- Light & dark themes, adjustable lines per clip and font size, portable mode, tray menu, statistics,
  backup and compact.

<p align="center">
<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/screenshots/options-dark.png">
  <img src="docs/screenshots/options-light.png" width="760" alt="The Options window on its Quick Paste page: theme, interface size, text size and where the window opens">
</picture>
</p>

## Keyboard

| In the quick-paste window | |
|---|---|
| <kbd>Enter</kbd> / double-click | Paste the selected clip(s) |
| <kbd>Shift</kbd> + <kbd>Enter</kbd> | Paste as plain text |
| <kbd>Ctrl</kbd> + <kbd>1</kbd> … <kbd>0</kbd> | Paste clip 1 to 10 |
| <kbd>Ctrl</kbd> + <kbd>C</kbd> | Copy the selected clip(s) without pasting; in the preview, copy the text you have selected |
| <kbd>Shift</kbd> + <kbd>↑</kbd>/<kbd>↓</kbd>, <kbd>Ctrl</kbd>/<kbd>Shift</kbd> + click | Select several clips |
| <kbd>F3</kbd> | View the whole clip (text, HTML, RTF, image, files, info) |
| <kbd>F2</kbd> / <kbd>Ctrl</kbd> + <kbd>E</kbd> | Edit the clip |
| <kbd>Alt</kbd> + <kbd>Enter</kbd> | Clip properties |
| <kbd>Ctrl</kbd> + <kbd>N</kbd> | New clip |
| <kbd>Ctrl</kbd> + <kbd>F2</kbd> | Compare the two selected clips |
| <kbd>F7</kbd> / <kbd>Ctrl</kbd> + <kbd>F7</kbd> | New group from the selection / new group |
| <kbd>Ctrl</kbd> + <kbd>G</kbd> | Switch group |
| <kbd>Ctrl</kbd> + <kbd>Space</kbd> | Keep the window open |
| <kbd>Ctrl</kbd> + <kbd>+</kbd> / <kbd>-</kbd> | Make the interface larger / smaller |
| <kbd>Del</kbd> | Delete the selected clip(s) |
| <kbd>Esc</kbd> | Clear the search, then close |

These are the keys it comes with. Most of them can be changed in *Options → Keyboard*. On macOS,
<kbd>⌘</kbd> works wherever <kbd>Ctrl</kbd> is listed. Right-click a clip for everything
else: Special Paste, Compare, View as QRCode, Send To, clip order, sticky clips, groups and quick
properties.

## Platform notes

- **macOS**: pasting needs *Accessibility* access (System Settings → Privacy & Security →
  Accessibility). Until it is granted, clips are copied and you paste with ⌘V yourself.
  Text in images is read with Apple Vision. The first time you send a clip to another computer,
  macOS asks whether Ditto-RS may reach devices on your local network.
- **Linux (X11)**: everything works. **Wayland**: apps cannot register global hotkeys or move
  focus, so bind `ditto-rs --show` to a shortcut in your desktop's keyboard settings. Clipboard
  history works where the compositor supports the data-control protocol. To search the text in
  images, install [Tesseract](https://github.com/tesseract-ocr/tesseract)
  (`sudo apt install tesseract-ocr`, `sudo dnf install tesseract`); without it everything else
  still works.
- **Windows**: behaves like Ditto. Focus is restored with `SetForegroundWindow`, with
  `AttachThreadInput` as a fallback. Text in images is read with Windows' built-in text
  recognition, in the languages whose packs are installed (Settings → Time & language →
  Language & region).

Data lives in `%APPDATA%\Ditto-RS`, `~/Library/Application Support/Ditto-RS` or
`~/.local/share/Ditto-RS`. Put an empty file named `portable` next to the executable to keep it
beside the app instead, as with Ditto's portable build.

<details>
<summary><b>Command line</b></summary>

```
ditto-rs                     start (or open the quick-paste window of the running instance)
ditto-rs --show              open the quick-paste window
ditto-rs --options           open the options window
ditto-rs --quit              stop the running instance
ditto-rs --zoom 150          set the interface size (50 to 300; 100 is normal)
ditto-rs --list [N] [TEXT]   print recent clips, optionally filtered
ditto-rs --import FILE       import a Ditto database (Ditto.db) or exported clips (.dto)
ditto-rs clips.dto           put the clips of an exported file on the clipboard
ditto-rs --ocr image.png     print the text found in an image (what search sees)
ditto-rs --paths             print where data is stored
```

`DITTO_RS_DATA_DIR` keeps all data in another folder.
</details>

## Build from source

Requires Rust 1.85+ and, on Linux,
`libwebkit2gtk-4.1-dev libayatana-appindicator3-dev librsvg2-dev build-essential`.

```sh
git clone https://github.com/krynv/ditto-rs && cd ditto-rs
cargo test --workspace     # storage, search, transforms, import, network, scripts, compare, …
node --test tests/ui/      # the interface's own tests and the translation tools (no npm packages)
cargo run -p ditto-rs      # run the app
```

Installers are built with the Tauri CLI: `cargo install tauri-cli --version "^2"`, then
`cd app && cargo tauri build`.

**Releasing**: bump the version in `Cargo.toml` and `app/tauri.conf.json`, then push a tag
(`git tag v0.2.0 && git push origin v0.2.0`). The [release workflow](.github/workflows/release.yml)
builds every platform and attaches the installers to a draft GitHub Release for you to publish.

## Project layout

```
crates/ditto-core      clip model, SQLite history, search, Special Paste, settings, Ditto.db import,
                       Ditto's network protocol, the script engine, compare, QR codes, copy buffers
crates/ditto-platform  clipboard read/write/watch, focus tracking, paste keystroke, text recognition (per-OS code)
app/                   Tauri 2 shell: tray, hotkeys, windows, capture loop, paste flow, network, CLI
ui/                    quick-paste, options and compare windows (plain HTML/CSS/JS, no build step);
                       ui/lang holds the translations
tests/                 tests of the interface scripts and of the translation tools
tools/                 website build, icons and the tools that make ui/lang from Ditto's language files
site/                  the website; its live demo runs the files in ui/ (tools/build-site.sh)
```

## Roadmap

Notarised macOS builds. Contributions are welcome!

## Credits & licence

Ditto-RS re-creates [Ditto](https://github.com/sabrogden/Ditto) by Scott Brogden and contributors
in Rust, working from Ditto's source code and feature list. It is a separate project and is not
affiliated with Ditto. Like Ditto, it is licensed under the
[GNU General Public License v3.0](LICENSE). What Ditto's translators wrote is kept apart in
`ui/lang`, where each of them is named. They are named beside the language list in the options too.
