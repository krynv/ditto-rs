//! Command-line interface. Without arguments the GUI starts (or, if Ditto-RS is already
//! running, the existing instance opens its quick-paste window).

use std::path::PathBuf;

use ditto_core::clip_file;
use ditto_core::ditto_import::{self, ImportOptions};
use ditto_core::store::ListQuery;
use tauri::AppHandle;

use crate::paths::Paths;
use crate::popup;

pub const USAGE: &str = "\
Ditto-RS - a cross-platform clipboard manager re-creating Ditto

USAGE:
    ditto-rs [OPTIONS]
    ditto-rs <FILE.dto>  Put the clips of an exported file on the clipboard

GUI OPTIONS:
    --show              Open the quick-paste window (also forwarded to a running instance)
    --options           Open the options window
    --background        Start hidden in the tray (used when starting on login)
    --quit              Ask a running instance to exit
    --zoom <SIZE>       Set the interface size as a percentage, 50 to 300 (100 is normal)

DITTO'S SWITCHES (also as Ditto writes them: -open everywhere and /open on Windows, in capitals or not):
    --open              Open the quick-paste window of the running instance
    --close             Close the quick-paste window of the running instance
    --exit              Ask a running instance to exit, as --quit does
    --connect           Connect to the clipboard: copies are saved again
    --disconnect        Disconnect from the clipboard: copies are not saved, also after a restart
    --PlainTextPaste    Paste what is on the clipboard as plain text into the program in front
    --paste:<ID>        Paste the clip with this id into the program in front (a group's id opens it)
    --edit:<ID>         Edit the clip with this id (only its text while Shift is held)
    They go to the running instance. Without one, --disconnect starts Ditto-RS disconnected and
    --connect starts it as it was when it last ran; the others do nothing.

COMMANDS (no GUI):
    --list [N] [TEXT]   Print the N most recent clips (default 20), optionally filtered
    --import <FILE>     Import a Ditto database (Ditto.db) or exported clips (.dto) into the history
    --ocr <IMAGE>       Print the text found in a PNG or BMP image (what search sees for an image clip)
    --paths             Print where the history and settings are stored
    -V, --version       Print the version
    -h, --help          Print this help

ENVIRONMENT:
    DITTO_RS_DATA_DIR   Store data in this folder instead of the default location
    RUST_LOG            Log filter, e.g. RUST_LOG=debug

Under Wayland, global hotkeys cannot be registered by apps: bind `ditto-rs --show` to a
shortcut in your desktop's keyboard settings instead. `--PlainTextPaste` and `--paste:<ID>` can
be bound in the same way.";

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Command {
    /// `switch` is the one of Ditto's switches that is acted on.
    Gui { show: bool, options: bool, background: bool, quit: bool, zoom: Option<u32>, switch: Option<Switch> },
    Help,
    Version,
    List { limit: usize, query: Option<String> },
    Import(PathBuf),
    /// A file of exported clips, for the clipboard (Ditto: `m_strFileName`).
    Open(PathBuf),
    Ocr(PathBuf),
    Paths,
}

/// Ditto's own switches (`DittoCommandLineInfo`). What they do is in shell.rs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Switch {
    Connect,
    Disconnect,
    Open,
    Close,
    Exit,
    PlainTextPaste,
    /// A clip, or a group, by its id.
    Paste(i64),
    Edit(i64),
}

/// The switches of one command line. Ditto keeps one id for `paste:` and `edit:` together, which the
/// last of them sets.
#[derive(Debug, Default)]
struct Switches {
    connect: bool,
    disconnect: bool,
    open: bool,
    close: bool,
    exit: bool,
    plain_text_paste: bool,
    paste: bool,
    edit: bool,
    clip: i64,
}

impl Switches {
    fn add(&mut self, switch: Switch) {
        match switch {
            Switch::Connect => self.connect = true,
            Switch::Disconnect => self.disconnect = true,
            Switch::Open => self.open = true,
            Switch::Close => self.close = true,
            Switch::Exit => self.exit = true,
            Switch::PlainTextPaste => self.plain_text_paste = true,
            Switch::Paste(id) => (self.paste, self.clip) = (true, id),
            Switch::Edit(id) => (self.edit, self.clip) = (true, id),
        }
    }

    /// The one that is acted on: Ditto's `InitInstance` asks for them in this order.
    fn chosen(&self) -> Option<Switch> {
        [
            (self.connect, Switch::Connect),
            (self.disconnect, Switch::Disconnect),
            (self.open, Switch::Open),
            (self.close, Switch::Close),
            (self.exit, Switch::Exit),
            (self.plain_text_paste, Switch::PlainTextPaste),
            (self.paste, Switch::Paste(self.clip)),
            (self.edit, Switch::Edit(self.clip)),
        ]
        .into_iter()
        .find_map(|(given, switch)| given.then_some(switch))
    }
}

/// One of Ditto's switches, written as MFC reads them (a `-` before it or a `/` on Windows, where a
/// path does not begin with one) or as the other options here are (`--`), its name in capitals or
/// not. Nothing if `arg` is none of them.
fn switch_of(arg: &str, windows: bool) -> Option<Result<Switch, String>> {
    let name = arg.strip_prefix("--").or_else(|| arg.strip_prefix('-')).or_else(|| arg.strip_prefix('/').filter(|_| windows))?;
    let lower = name.to_lowercase();
    let exact = match lower.as_str() {
        "connect" => Some(Switch::Connect),
        "disconnect" => Some(Switch::Disconnect),
        "open" => Some(Switch::Open),
        "close" => Some(Switch::Close),
        "exit" => Some(Switch::Exit),
        "plaintextpaste" => Some(Switch::PlainTextPaste),
        _ => None,
    };
    if exact.is_some() {
        return exact.map(Ok);
    }
    // Ditto looks at the start of the name only and takes the id from after its last colon.
    let (start, make): (&str, fn(i64) -> Switch) = if lower.starts_with("paste") {
        ("paste", Switch::Paste)
    } else if lower.starts_with("edit") {
        ("edit", Switch::Edit)
    } else {
        return None;
    };
    let id = match name.rsplit_once(':') {
        Some((_, id)) => id.trim().parse::<i64>().ok(),
        None if lower == start => None,
        None => return None,
    };
    Some(id.map(make).ok_or_else(|| format!("{arg} needs the id of a clip, such as --{start}:12")))
}

pub fn parse(args: &[String]) -> Result<Command, String> {
    let (mut show, mut options, mut background, mut quit) = (false, false, false, false);
    let mut zoom = None;
    let mut switches = Switches::default();
    let mut it = args.iter();
    while let Some(arg) = it.next() {
        match arg.as_str() {
            "-h" | "--help" => return Ok(Command::Help),
            "-V" | "--version" => return Ok(Command::Version),
            "--paths" => return Ok(Command::Paths),
            "--import" => {
                let path = it.next().ok_or("--import needs the path of a Ditto.db file")?;
                return Ok(Command::Import(PathBuf::from(path)));
            }
            "--ocr" => {
                let path = it.next().ok_or("--ocr needs the path of a PNG or BMP image")?;
                return Ok(Command::Ocr(PathBuf::from(path)));
            }
            "--list" => {
                let mut limit = 20;
                let mut query: Option<String> = None;
                for rest in it.by_ref() {
                    match rest.parse::<usize>() {
                        Ok(n) if query.is_none() => limit = n,
                        _ => query = Some(query.map_or_else(|| rest.clone(), |q| format!("{q} {rest}"))),
                    }
                }
                return Ok(Command::List { limit, query });
            }
            "--show" => show = true,
            "--options" => options = true,
            "--background" | "--minimized" => background = true,
            "--quit" => quit = true,
            "--zoom" => {
                let range = ditto_core::settings::UI_ZOOM_RANGE;
                let usage = format!("--zoom needs a percentage from {} to {}, such as --zoom 150", range.start(), range.end());
                let value = it.next().ok_or(usage.clone())?;
                let percent = value.trim_end_matches('%').parse::<u32>().ok().filter(|p| range.contains(p)).ok_or(usage)?;
                zoom = Some(percent);
            }
            // macOS adds a process serial number when launched from Finder.
            other if other.starts_with("-psn_") => {}
            other => match switch_of(other, cfg!(windows)) {
                Some(switch) => switches.add(switch?),
                // Ditto takes whatever does not start with a dash for the name of a file. Here it has
                // to end in `.dto`, so that a mistyped option is still found out.
                None if !other.starts_with('-') && clip_file::has_name_of_export(other.as_ref()) => return Ok(Command::Open(PathBuf::from(other))),
                None => return Err(format!("unknown argument: {other}\n\n{USAGE}")),
            },
        }
    }
    Ok(Command::Gui { show, options, background, quit, zoom, switch: switches.chosen() })
}

/// Run a non-GUI command; returns the process exit code.
pub fn run(cmd: Command, paths: &Paths) -> i32 {
    ditto_platform::attach_parent_console();
    match cmd {
        Command::Help => {
            println!("{USAGE}");
            0
        }
        Command::Version => {
            println!("ditto-rs {}", env!("CARGO_PKG_VERSION"));
            0
        }
        Command::Paths => {
            println!("data folder: {}", paths.data_dir.display());
            println!("history:     {}", paths.db.display());
            println!("settings:    {}", paths.settings.display());
            println!("portable:    {}", paths.portable);
            0
        }
        Command::List { limit, query } => match list(paths, limit, query.as_deref()) {
            Ok(()) => 0,
            Err(e) => {
                eprintln!("error: {e}");
                1
            }
        },
        // By its name or by what is in it.
        Command::Import(file) if clip_file::has_name_of_export(&file) || clip_file::is_export(&file) => {
            crate::import_export::import_from_command_line(&file, paths)
        }
        Command::Import(file) => {
            let result = paths.open_store().map_err(|e| e.to_string()).and_then(|mut store| {
                ditto_import::import_ditto_db(&file, &mut store, &ImportOptions::default()).map_err(|e| e.to_string())
            });
            match result {
                Ok(r) => {
                    println!(
                        "imported {} clip(s) and {} group(s); skipped {} duplicate(s) and {} unsupported clip(s)",
                        r.clips_imported, r.groups_imported, r.duplicates_skipped, r.unsupported_skipped
                    );
                    for e in &r.errors {
                        eprintln!("warning: {e}");
                    }
                    0
                }
                Err(e) => {
                    eprintln!("error: {e}");
                    1
                }
            }
        }
        Command::Ocr(file) => {
            let status = ditto_platform::ocr::status();
            eprintln!("engine: {} ({})", status.engine, status.detail_text());
            if !status.available {
                return 1;
            }
            match read_image_text(&file) {
                Ok(text) => {
                    println!("{text}");
                    0
                }
                Err(e) => {
                    eprintln!("error: {e}");
                    1
                }
            }
        }
        // Started through Tauri (main.rs).
        Command::Gui { .. } | Command::Open(_) => 0,
    }
}

/// The text in an image file, recognised the same way as for an image clip.
fn read_image_text(file: &std::path::Path) -> Result<String, String> {
    let bytes = std::fs::read(file).map_err(|e| format!("cannot read {}: {e}", file.display()))?;
    // Image clips are stored as PNG; convert anything else the same way a copy would be.
    let png = if ditto_core::model::png_dimensions(&bytes).is_some() {
        bytes
    } else {
        ditto_core::imaging::decode(&bytes).and_then(|image| ditto_core::imaging::encode_png(&image)).map_err(|e| e.to_string())?
    };
    ditto_platform::ocr::recognize_png(&png).map_err(|e| e.to_string())
}

fn list(paths: &Paths, limit: usize, query: Option<&str>) -> Result<(), String> {
    let store = paths.open_store().map_err(|e| e.to_string())?;
    let settings = ditto_core::Settings::load(&paths.settings);
    let spec = ditto_core::SearchSpec {
        query: query.unwrap_or_default().to_string(),
        mode: settings.search_mode,
        scopes: settings.search_scopes,
        regex_case_sensitive: !settings.advanced.regex_case_insensitive,
    };
    let search = ditto_core::CompiledSearch::compile(&spec).map_err(|e| e.to_string())?;
    let page = store
        .list(&ListQuery { include_grouped: true, search: search.as_ref(), limit: limit.max(1), ..Default::default() })
        .map_err(|e| e.to_string())?;
    for (i, clip) in page.items.iter().enumerate() {
        let first_line = clip.description.lines().find(|l| !l.trim().is_empty()).unwrap_or("").trim();
        let short = ditto_core::text::truncate_chars(first_line, 90);
        let marker = if clip.sticky { "*" } else { " " };
        println!("{:>3}{marker} [{}] {short}", i + 1, clip.kind.as_str());
    }
    if page.items.is_empty() {
        println!("(no clips)");
    }
    Ok(())
}

/// Arguments forwarded by a second launch (single-instance plugin). The plugin calls this
/// from a background thread, so the work is moved to the main thread.
pub fn handle_forwarded(app: &AppHandle, argv: &[String]) {
    log::info!("started again with {:?}", argv.get(1..).unwrap_or_default());
    let command = parse(argv.get(1..).unwrap_or_default());
    let handle = app.clone();
    let result = app.run_on_main_thread(move || {
        let Ok(Command::Gui { show, options, background, quit, zoom, switch }) = command else { return };
        if quit || switch == Some(Switch::Exit) {
            handle.exit(0);
            return;
        }
        if let Some(percent) = zoom {
            if let Err(e) = crate::commands::set_ui_zoom(handle.clone(), percent) {
                log::warn!("could not set the interface size: {e}");
            }
        }
        if let Some(switch) = switch {
            // One of Ditto's switches does what it says and no more: it does not open the window.
            crate::shell::forwarded(&handle, switch);
            if options {
                popup::open_settings(&handle);
            } else if show {
                popup::on_hotkey(&handle);
            }
        } else if options {
            popup::open_settings(&handle);
        } else if show {
            // `--show` is what people bind to a key where global hotkeys cannot be registered, so
            // it does what the hotkey does.
            popup::on_hotkey(&handle);
        } else if !background {
            // Started again without a switch, Ditto shows its tray icon, for a while if it is
            // turned off, so that its menu can be reached (CMainFrame::OnShowTrayIcon). It does
            // not open the window.
            crate::tray::show_for_a_while(&handle);
        }
    });
    if let Err(e) = result {
        log::warn!("could not handle a second launch: {e}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(args: &[&str]) -> Result<Command, String> {
        parse(&args.iter().map(|s| s.to_string()).collect::<Vec<_>>())
    }

    #[test]
    fn parses_arguments() {
        let gui = Command::Gui { show: false, options: false, background: false, quit: false, zoom: None, switch: None };
        assert_eq!(p(&[]).unwrap(), gui);
        assert_eq!(p(&["--show", "-psn_0_123"]).unwrap(), Command::Gui { show: true, options: false, background: false, quit: false, zoom: None, switch: None });
        assert_eq!(p(&["--background", "--zoom", "150"]).unwrap(), Command::Gui { show: false, options: false, background: true, quit: false, zoom: Some(150), switch: None });
        assert_eq!(p(&["--zoom", "125%"]).unwrap(), Command::Gui { show: false, options: false, background: false, quit: false, zoom: Some(125), switch: None });
        for bad in [&["--zoom"][..], &["--zoom", "big"], &["--zoom", "20"], &["--zoom", "1000"]] {
            assert!(p(bad).unwrap_err().contains("--zoom needs a percentage"), "{bad:?}");
        }
        assert_eq!(p(&["--list"]).unwrap(), Command::List { limit: 20, query: None });
        assert_eq!(p(&["--list", "5", "foo", "bar"]).unwrap(), Command::List { limit: 5, query: Some("foo bar".into()) });
        assert_eq!(p(&["--import", "/x/Ditto.db"]).unwrap(), Command::Import("/x/Ditto.db".into()));
        assert!(p(&["--import"]).is_err());
        assert_eq!(p(&["clips.dto"]).unwrap(), Command::Open("clips.dto".into()));
        assert_eq!(p(&["C:\\My Clips\\A.DTO", "--bogus"]).unwrap(), Command::Open("C:\\My Clips\\A.DTO".into()));
        assert_eq!(p(&["--show", "/tmp/a.dto"]).unwrap(), Command::Open("/tmp/a.dto".into()));
        assert_eq!(p(&["--import", "/tmp/a.dto"]).unwrap(), Command::Import("/tmp/a.dto".into()));
        for not_a_file in ["list", "clips.db", "dto", ".dto", "--clips.dto", "clips.dto "] {
            assert!(p(&[not_a_file]).unwrap_err().starts_with("unknown argument"), "{not_a_file}");
        }
        assert_eq!(p(&["--ocr", "shot.png"]).unwrap(), Command::Ocr("shot.png".into()));
        assert!(p(&["--ocr"]).is_err());
        assert!(p(&["--bogus"]).is_err());
        assert_eq!(p(&["--help", "--bogus"]).unwrap(), Command::Help);
    }

    fn switch(args: &[&str]) -> Option<Switch> {
        match p(args) {
            Ok(Command::Gui { switch, .. }) => switch,
            other => panic!("{args:?}: {other:?}"),
        }
    }

    #[test]
    fn dittos_switches_are_read_as_ditto_reads_them() {
        // One dash or two (as the other options have) and the name in capitals or not.
        for (written, read) in [
            ("-Connect", Switch::Connect),
            ("--connect", Switch::Connect),
            ("-DISCONNECT", Switch::Disconnect),
            ("-open", Switch::Open),
            ("--Close", Switch::Close),
            ("-exit", Switch::Exit),
            ("--PlainTextPaste", Switch::PlainTextPaste),
            ("-plaintextpaste", Switch::PlainTextPaste),
            ("--paste:12", Switch::Paste(12)),
            ("-Paste:7", Switch::Paste(7)),
            ("--edit:3", Switch::Edit(3)),
            ("-EDIT:42", Switch::Edit(42)),
        ] {
            assert_eq!(switch(&[written]), Some(read), "{written}");
        }
        // Ditto looks at the start of the name and takes the id after the last colon.
        assert_eq!(switch(&["-pasteClip:5"]), Some(Switch::Paste(5)));
        assert_eq!(switch(&["--paste:1:2"]), Some(Switch::Paste(2)));
        assert_eq!(switch(&["--edit: 9 "]), Some(Switch::Edit(9)));
        // An id that is not one is said, and so is a name that is not a switch.
        for bad in ["--paste", "--paste:", "-paste:abc", "--edit", "--edit:x1"] {
            assert!(p(&[bad]).unwrap_err().contains("needs the id of a clip"), "{bad}");
        }
        for unknown in ["--pastes", "-editor", "--opened", "-quit", "-show"] {
            assert!(p(&[unknown]).unwrap_err().starts_with("unknown argument"), "{unknown}");
        }
    }

    #[test]
    fn a_slash_is_a_switch_on_windows_only() {
        assert_eq!(switch_of("/paste:12", true).map(Result::unwrap), Some(Switch::Paste(12)));
        assert_eq!(switch_of("/Disconnect", true).map(Result::unwrap), Some(Switch::Disconnect));
        assert!(switch_of("/paste:12", false).is_none());
        assert!(switch_of("/open", false).is_none());
        // A path on Windows is not one, and a file of exported clips still goes to the clipboard.
        assert!(switch_of("/tmp/clips.dto", true).is_none());
        assert!(switch_of("C:\\Clips\\open.dto", true).is_none());
        if !cfg!(windows) {
            assert!(p(&["/open"]).unwrap_err().starts_with("unknown argument"));
            assert_eq!(p(&["/tmp/open.dto"]).unwrap(), Command::Open("/tmp/open.dto".into()));
        }
    }

    #[test]
    fn of_several_switches_the_one_ditto_asks_for_first_is_done() {
        assert_eq!(switch(&["--paste:3", "--disconnect", "--open"]), Some(Switch::Disconnect));
        assert_eq!(switch(&["--disconnect", "--connect"]), Some(Switch::Connect));
        assert_eq!(switch(&["--close", "--open"]), Some(Switch::Open));
        assert_eq!(switch(&["--exit", "--close"]), Some(Switch::Close));
        assert_eq!(switch(&["--paste:3", "--PlainTextPaste", "--exit"]), Some(Switch::Exit));
        assert_eq!(switch(&["--edit:4", "--PlainTextPaste"]), Some(Switch::PlainTextPaste));
        // Ditto keeps one id for both: the last one given.
        assert_eq!(switch(&["--paste:1", "--edit:2"]), Some(Switch::Paste(2)));
        assert_eq!(switch(&["--edit:1", "--paste:2"]), Some(Switch::Paste(2)));
        assert_eq!(switch(&["--edit:5"]), Some(Switch::Edit(5)));
        // With the options of the start.
        assert_eq!(
            p(&["--background", "-disconnect", "--zoom", "125"]).unwrap(),
            Command::Gui { show: false, options: false, background: true, quit: false, zoom: Some(125), switch: Some(Switch::Disconnect) }
        );
        // A file of exported clips goes before them, as in Ditto.
        assert_eq!(p(&["--paste:3", "clips.dto"]).unwrap(), Command::Open("clips.dto".into()));
    }

    #[test]
    fn the_help_lists_the_switches() {
        for switch in ["--open", "--close", "--exit", "--connect", "--disconnect", "--PlainTextPaste", "--paste:<ID>", "--edit:<ID>"] {
            assert!(USAGE.contains(&format!("\n    {switch} ")), "{switch}");
        }
    }
}
