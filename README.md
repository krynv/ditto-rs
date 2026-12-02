<div align="center">

<img src="app/icons/128x128@2x.png" width="128" alt="Ditto-RS icon">

# Ditto-RS

**Everything you copy, one keystroke away.**

A fast, keyboard-first clipboard manager for Windows, macOS and Linux.<br>
A cross-platform re-creation of [Ditto](https://github.com/sabrogden/Ditto), written in Rust.

<a href="https://github.com/krynv/ditto-rs/releases/latest"><img src="docs/screenshots/button-download.svg" height="46" alt="Download"></a>
&nbsp;
<a href="https://krynv.github.io/ditto-rs/"><picture><source media="(prefers-color-scheme: dark)" srcset="docs/screenshots/button-demo-dark.svg"><img src="docs/screenshots/button-demo-light.svg" height="46" alt="Website and live demo"></picture></a>

[![Latest release](https://img.shields.io/github/v/release/krynv/ditto-rs?style=flat-square&color=5a57d6&label=release)](https://github.com/krynv/ditto-rs/releases/latest)
[![CI](https://img.shields.io/github/actions/workflow/status/krynv/ditto-rs/ci.yml?branch=main&style=flat-square&label=CI)](https://github.com/krynv/ditto-rs/actions/workflows/ci.yml)
![Platforms](https://img.shields.io/badge/platforms-Windows%2C%20macOS%20and%20Linux-5a57d6?style=flat-square)
[![Licence: GPL-3.0](https://img.shields.io/badge/licence-GPL--3.0-2f80ed?style=flat-square)](LICENSE)

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/screenshots/hero-dark-08.gif">
  <img src="docs/screenshots/hero-light-08.gif" width="720" alt="Ditto-RS in use. Typing narrows the list of clips. A train ticket is found by the words in its picture, a line of its text is copied from its description window and Enter pastes it into a note. Ctrl + ` brings the window back.">
</picture>

</div>

<br>

Ditto-RS keeps a searchable history of everything you copy: text, rich text, images and files.
Press <kbd>Ctrl</kbd> + <kbd>`</kbd> anywhere, type a few letters and hit <kbd>Enter</kbd>: the clip
is pasted straight into the app you were using. It even finds pictures by the words in them.

If you have used Ditto on Windows you already know how it works. Now it works on your Mac and your
Linux box too.

<br>

## Features

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/screenshots/paste-dark-06.gif">
  <img src="docs/screenshots/paste-light-06.gif" align="right" width="480" vspace="14" alt="A clip is pasted in capitals with Special Paste. Then two clips are selected and pasted together into a note.">
</picture>

### Paste it your way

<kbd>Enter</kbd> pastes a clip into the app you came from. <kbd>Shift</kbd> + <kbd>Enter</kbd> pastes it as plain text.

Right-click for **Special Paste**: UPPER CASE, trimmed, as a web-address slug and a dozen more. Select several clips and they are pasted together.

<br clear="all"><br>

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/screenshots/edit-dark-06.gif">
  <img src="docs/screenshots/edit-light-06.gif" align="left" width="480" vspace="14" alt="A clip in the editor: words are made bold and orange, the line becomes a list item and a second one is typed.">
</picture>

### Edit before you paste

<kbd>F2</kbd> opens a clip with fonts, sizes, colours, lists and alignment.

What was formatted stays formatted. A plain clip stays plain until you format it.

<br clear="all"><br>

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/screenshots/organise-dark-06.gif">
  <img src="docs/screenshots/organise-light-06.gif" align="right" width="480" vspace="14" alt="A clip is pinned to the top of the list. Two others are selected and put into a new group called Work.">
</picture>

### Keep what matters

Pin a clip to the top. Put clips in groups and sub-groups. Give one its own global hotkey.

A small bar marks the clips you have already pasted.

<br clear="all"><br>

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/screenshots/compare-dark-06.gif">
  <img src="docs/screenshots/compare-light-06.gif" align="left" width="480" vspace="14" alt="Two versions of a travel plan compared, stepping from one difference to the next.">
</picture>

### See what changed

Select two clips and press <kbd>Ctrl</kbd> + <kbd>F2</kbd>. They open together with the words that changed marked.

Would you rather use your own diff program? Name it in the options.

<br clear="all"><br>

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/screenshots/qr-dark-06.gif">
  <img src="docs/screenshots/qr-light-06.gif" align="right" width="480" vspace="14" alt="A clip is shown as a QR code and a phone reads the link in it.">
</picture>

### Take it to your phone

Any text as a QR code, made on your own computer.

Go on, scan it.

<br clear="all"><br>

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/screenshots/yours-dark-06.gif">
  <img src="docs/screenshots/yours-light-06.gif" align="left" width="480" vspace="14" alt="The window changes to the other theme, grows to 150 per cent and is shown in Ukrainian, Japanese, Portuguese and Hebrew.">
</picture>

### Make it yours

Light and dark themes, 29 languages and an interface from 75% to 300%.

More than a hundred commands take the keys you like.

<br clear="all"><br>

### And there is more

<table>
<tr><td width="215"><b>Finds pictures by their text</b></td><td width="622">Screenshots are read on your own computer, so a word in a picture finds it.</td></tr>
<tr><td width="215"><b>Send To</b></td><td width="622">Send clips to your other computers or pass every copy on. Ditto on Windows can be one of them.</td></tr>
<tr><td width="215"><b>Copied files</b></td><td width="622">Copy files on one computer and paste them on another.</td></tr>
<tr><td width="215"><b>Copy buffers</b></td><td width="622">Five extra clipboards, each with its own hotkeys.</td></tr>
<tr><td width="215"><b>Scripts</b></td><td width="622">Small programs that change a clip as it is copied or pasted. Ditto's run here too.</td></tr>
<tr><td width="215"><b>Import and export</b></td><td width="622">Clips in files that Ditto reads and writes as well.</td></tr>
<tr><td width="215"><b>Custom formats</b></td><td width="622">Keeps what else a program copies, such as spreadsheet cells with their formulas.</td></tr>
<tr><td width="215"><b>Private by design</b></td><td width="622">Your history stays on your own disk. Nothing is sent anywhere unless you set it up.</td></tr>
<tr><td width="215"><b>Moving from Ditto?</b></td><td width="622">Brings over your clips, groups, sticky clips and hotkeys from <code>Ditto.db</code>.</td></tr>
</table>

<details>
<summary><b>Every feature in detail</b></summary>
<br>

- **Everything you copy, kept**: plain text, HTML, RTF, images (with thumbnails) and file lists,
  stored locally in SQLite. Copy something again and it simply jumps back to the top.
- **Find as you type**: the list narrows to the clips that contain your text. Press **Contains** at
  the bottom right for wildcards (words are ANDed, with `OR`, `NOT`, `"exact phrases"` and `*`) or
  regular expressions. `/f` adds the full text and `/q` the quick-paste text. What you look for is
  marked in the list. **Ctrl/⌘ + Down** lists your past searches and *Go to Entry* leads from a
  search to the clip's place among all others.
- **Find images by the text in them**: screenshots and other image clips are read on your
  computer (OCR), so typing a word that appears in a picture finds it. Ditto can't do this.
- **Paste where you were**: focus goes back to the previous app and the paste keystroke is sent
  for you. **Shift + Enter** pastes plain text. A small bar marks the clips you have pasted.
  Programs that paste with other keys can have their own in *Options → Keyboard*.
- **Special Paste**: UPPER / lower / Capitalise / Sentence / Invert case, trim, CamelCase,
  ASCII only, remove or add line feeds, append the current time, Slugify, Typoglycaemia, Posixify
  paths and combine several images side by side or stacked. *Paste as Image* pastes the picture
  that a path leads to and *Paste new Guid* a fresh GUID.
- **Multi-paste**: select several clips and paste them together (your separator, oldest first,
  with their formatting).
- **Edit your clips**: **F2** opens a clip in an editor with a toolbar for fonts, sizes, colours,
  bold, italic, alignment, indents and bullets. A formatted clip keeps its formatting and a plain
  one stays plain until you format it. Several clips open in tabs. If you would rather use your own
  programs for text, RTF or pictures, name them in the options.
- **See all of a clip**: **F3** opens it in a window beside the list: its text, the picture, RTF and
  HTML as they look and everything there is to know about it. It follows you through the list.
- **Drag clips out**: pull a clip from the list into another program. Where only files are taken,
  a text becomes a text file and an image a picture file.
- **Organise**: sticky clips pinned to the top, groups and sub-groups, manual ordering, titles,
  "never auto delete" and *quick-paste text* to find a clip by a short name. *Show Starred Clips*
  lists those that are never deleted and *Filter On Selected Clip* those that are called like one.
- **Hotkeys everywhere**: up to three open the window and others paste clips 1 to 10 without opening
  it, save the clipboard or paste it as plain text. A clip can have its own, everywhere or only in
  the window. A group's opens it or saves your selection straight into it when pressed twice.
  *Global Hot Keys* lists them all.
- **Your own shortcuts**: give more than a hundred commands of the window the keys or mouse clicks
  you like, also two keys pressed one after the other. *Options → Keyboard* says when two of them
  clash.
- **Only what you want**: keep copies out by regular expression (also per program) and hear a sound
  when one is kept. *Delete Clip Data* finds what is large or old and *Import File Contents* keeps
  copied files themselves, so that you can paste them when the originals are gone.
- **The window as you like it**: transparency, its title bar on any side, rolling up, Ditto's own
  theme files, the font, the scroll bar and colour swatches beside texts such as `#ff6820`. It opens
  at the text caret, at the mouse, where it was last or in the middle of the screen. *Draw RTF Text*
  shows formatted clips as they look.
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
- Light & dark themes, adjustable lines per clip and font size, portable mode, tray menu, statistics
  with a trip odometer, a database wherever you want it, backup, restore and compact.

</details>

## Download

Get the latest build from the **[Releases page](https://github.com/krynv/ditto-rs/releases/latest)**.
Ditto-RS lives in the system tray or menu bar. Open it with its hot key or by clicking its icon.

| System | File | Works with |
|:--|:--|:--|
| **macOS** | `Ditto-RS_<version>_universal.dmg` | 10.15 or later, Apple silicon and Intel |
| **Windows** | `Ditto-RS_<version>_x64-setup.exe`, `.msi` or `_x64-portable.zip` | Windows 10 and 11 |
| **Linux** | `.AppImage`, `.deb` or `.rpm` | Needs WebKitGTK 4.1 and an AppIndicator-capable tray |

<details>
<summary><b>First launch on a Mac</b></summary>
<br>

The app is not notarised yet. After the first launch attempt, open **System Settings → Privacy & Security** and click **Open Anyway** (or run `xattr -dr com.apple.quarantine /Applications/Ditto-RS.app`). Allow **Accessibility** access when asked so it can paste for you.

Pasting needs *Accessibility* access (System Settings → Privacy & Security → Accessibility). Until it is granted, clips are copied and you paste with ⌘V yourself. Text in images is read with Apple Vision. The first time you send a clip to another computer, macOS asks whether Ditto-RS may reach devices on your local network.

</details>

<details>
<summary><b>First launch on Windows</b></summary>
<br>

SmartScreen may warn about an unknown publisher: **More info → Run anyway**.

Behaves like Ditto. Focus is restored with `SetForegroundWindow`, with `AttachThreadInput` as a fallback. Text in images is read with Windows' built-in text recognition, in the languages whose packs are installed (Settings → Time & language → Language & region).

</details>

<details>
<summary><b>Notes for Linux</b></summary>
<br>

On **X11** everything works. **Wayland**: apps cannot register global hotkeys or move focus, so bind `ditto-rs --show` to a shortcut in your desktop's keyboard settings. Clipboard history works where the compositor supports the data-control protocol. To search the text in images, install [Tesseract](https://github.com/tesseract-ocr/tesseract) (`sudo apt install tesseract-ocr`, `sudo dnf install tesseract`); without it everything else still works.

</details>

## Keyboard

<table>
<tr><td width="215"><kbd>Enter</kbd> / double-click</td><td width="622">Paste the selected clip(s)</td></tr>
<tr><td width="215"><kbd>Shift</kbd> + <kbd>Enter</kbd></td><td width="622">Paste as plain text</td></tr>
<tr><td width="215"><kbd>Ctrl</kbd> + <kbd>1</kbd> … <kbd>0</kbd></td><td width="622">Paste clip 1 to 10</td></tr>
<tr><td width="215"><kbd>Shift</kbd> + <kbd>↑</kbd>/<kbd>↓</kbd>, <kbd>Ctrl</kbd>/<kbd>Shift</kbd> + click</td><td width="622">Select several clips</td></tr>
<tr><td width="215"><kbd>F3</kbd></td><td width="622">View the whole clip (text, HTML, RTF, image, files, info)</td></tr>
<tr><td width="215"><kbd>F2</kbd> / <kbd>Ctrl</kbd> + <kbd>E</kbd></td><td width="622">Edit the clip</td></tr>
<tr><td width="215"><kbd>Ctrl</kbd> + <kbd>G</kbd></td><td width="622">Switch group</td></tr>
<tr><td width="215"><kbd>Ctrl</kbd> + <kbd>Space</kbd></td><td width="622">Keep the window open</td></tr>
</table>

<details>
<summary><b>More keys</b></summary>
<br>

<table>
<tr><td width="215"><kbd>Ctrl</kbd> + <kbd>C</kbd></td><td width="622">Copy the selected clip(s) without pasting; in the preview, copy the text you have selected</td></tr>
<tr><td width="215"><kbd>Alt</kbd> + <kbd>Enter</kbd></td><td width="622">Clip properties</td></tr>
<tr><td width="215"><kbd>Ctrl</kbd> + <kbd>N</kbd></td><td width="622">New clip</td></tr>
<tr><td width="215"><kbd>Ctrl</kbd> + <kbd>F2</kbd></td><td width="622">Compare the two selected clips</td></tr>
<tr><td width="215"><kbd>F7</kbd> / <kbd>Ctrl</kbd> + <kbd>F7</kbd></td><td width="622">New group from the selection / new group</td></tr>
<tr><td width="215"><kbd>Ctrl</kbd> + <kbd>+</kbd> / <kbd>-</kbd></td><td width="622">Make the interface larger / smaller</td></tr>
<tr><td width="215"><kbd>Del</kbd></td><td width="622">Delete the selected clip(s)</td></tr>
<tr><td width="215"><kbd>Esc</kbd></td><td width="622">Clear the search, then close</td></tr>
</table>

</details>

These are the keys it comes with. Most of them can be changed in *Options → Keyboard*. On macOS,
<kbd>⌘</kbd> works wherever <kbd>Ctrl</kbd> is listed. Right-click a clip for everything
else: Special Paste, Compare, View as QRCode, Send To, clip order, sticky clips, groups and quick
properties.

## Where it keeps things

Data lives in `%APPDATA%\Ditto-RS`, `~/Library/Application Support/Ditto-RS` or
`~/.local/share/Ditto-RS`. Put an empty file named `portable` next to the executable to keep it
beside the app instead, as with Ditto's portable build. The portable zip for Windows comes with that file.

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

<details>
<summary><b>Project layout</b></summary>
<br>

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

</details>

## Roadmap

Notarised macOS builds. Contributions are welcome!

## Credits & licence

Ditto-RS re-creates [Ditto](https://github.com/sabrogden/Ditto) by Scott Brogden and contributors
in Rust, working from Ditto's source code and feature list. It is a separate project and is not
affiliated with Ditto. Like Ditto, it is licensed under the
[GNU General Public License v3.0](LICENSE). What Ditto's translators wrote is kept apart in
`ui/lang`, where each of them is named. They are named beside the language list in the options too.
