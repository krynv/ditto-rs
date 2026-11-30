//! Clip compare from end to end: two clips out of a history, compared the built-in way and
//! handed to a diff program the way Ditto does it.
//!
//! The diff program is a stand-in written into a temporary folder: a script that only records
//! the arguments it was started with. No real program is started.
#![cfg(feature = "store")]

use ditto_core::compare::{self, CompareSettings};
use ditto_core::diff::{self, Block};
use ditto_core::store::{AddOptions, Store};
use ditto_core::{ClipContent, Settings, formats};

fn add(store: &mut Store, content: ClipContent) -> i64 {
    store.add_clip(&content, &AddOptions::default()).unwrap().id()
}

#[test]
fn two_clips_from_the_history_are_compared() {
    let mut store = Store::open_in_memory().unwrap();
    let old = add(&mut store, ClipContent::from_text("Dear Sam,\r\nThe meeting is on Thursday.\r\nBring the report.\r\n"));
    let new = add(&mut store, ClipContent::from_text("Dear Sam,\nThe meeting is on Friday.\nBring the report.\nLunch is provided.\n").with(formats::HTML, b"<p>Dear Sam</p>".to_vec()));
    let picture = add(&mut store, ClipContent::from_png(vec![0x89, b'P', b'N', b'G', 1, 2, 3]));
    let files = add(&mut store, ClipContent::from_files(&["/tmp/report.pdf".into()]));

    let text = |id: i64| store.content(id).ok().as_ref().and_then(compare::text_of).map(str::to_string);
    let (left, right) = (text(old).unwrap(), text(new).unwrap());
    let result = diff::compare(&left, &right);
    assert_eq!((result.summary.changed, result.summary.added, result.summary.removed, result.summary.unchanged), (1, 1, 0, 2));
    assert_eq!(result.summary.differences, 2);
    assert!(!result.identical && !result.only_whitespace && !result.approximate);
    assert_eq!(result.left.line_endings, diff::LineEndings::Crlf);
    assert_eq!(result.right.line_endings, diff::LineEndings::Lf);
    let Block::Change { left: at_left, right: at_right, rows } = &result.blocks[1] else { panic!("the second block is the changed line") };
    assert_eq!((*at_left, *at_right), (2, 2));
    assert_eq!(serde_json::to_string(&rows[0]).unwrap(), r#"{"left":[["The meeting is on ",false],["Thursday",true],[".",false]],"right":[["The meeting is on ",false],["Friday",true],[".",false]]}"#);

    // The window gets the whole comparison as JSON.
    let json = serde_json::to_value(&result).unwrap();
    assert_eq!(json["blocks"].as_array().unwrap().len(), 4);
    assert_eq!(json["blocks"][3]["rows"][0], serde_json::json!({ "left": null, "right": [["Lunch is provided.", false]] }));

    // A clip compared with itself.
    assert!(diff::compare(&left, &left).identical);
    // Clips without text cannot be compared; a clip that is gone cannot either.
    assert_eq!(text(picture), None);
    assert_eq!(text(files), None);
    assert_eq!(text(987_654), None);
}

#[test]
fn the_option_is_read_from_the_settings_file() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("settings.json");
    // A settings file from before the option existed.
    std::fs::write(&path, r#"{"max_entries": 7}"#).unwrap();
    let old = Settings::load(&path);
    assert_eq!(old.compare, CompareSettings::default());
    assert!(old.compare.built_in());

    // As the Options window saves it: the path as it was typed, quotes and all.
    let mut edited = old.clone();
    edited.compare = CompareSettings { diff_app: "  \"C:\\Program Files\\WinMerge\\WinMergeU.exe\" ".into(), save_as_utf8: false };
    edited.normalize();
    edited.save(&path).unwrap();
    let loaded = Settings::load(&path);
    assert_eq!(loaded.compare.diff_app, "C:\\Program Files\\WinMerge\\WinMergeU.exe");
    assert!(!loaded.compare.save_as_utf8 && !loaded.compare.built_in());
    assert_eq!(loaded.max_entries, 7);

    // Something that is not the two options does not cost the rest of the settings.
    std::fs::write(&path, r#"{"max_entries": 9, "compare": {"diff_app": "meld", "new_option": [1, 2]}}"#).unwrap();
    let loaded = Settings::load(&path);
    assert_eq!((loaded.max_entries, loaded.compare.diff_app.as_str(), loaded.compare.save_as_utf8), (9, "meld", true));
}

/// A stand-in for a diff program: writes the arguments it gets, one to a line, into
/// `<program>.args` and ends.
#[cfg(unix)]
fn stand_in_program(folder: &std::path::Path, name: &str) -> std::path::PathBuf {
    use std::os::unix::fs::PermissionsExt;
    std::fs::create_dir_all(folder).unwrap();
    let program = folder.join(name);
    std::fs::write(&program, "#!/bin/sh\nprintf '%s\\n' \"$@\" > \"$0.args\"\n").unwrap();
    std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755)).unwrap();
    program
}

/// Start the comparison, wait for the stand-in to end and return the arguments it recorded.
#[cfg(unix)]
fn run(settings: &CompareSettings, dir: &std::path::Path, left: (i64, &str), right: (i64, &str)) -> (compare::Started, Vec<String>) {
    let mut attempt = 0;
    let mut started = loop {
        match compare::start(settings, dir, left, right) {
            Ok(started) => break started,
            // A script that was written a moment ago can still be held open by a process
            // another test is starting just now ("text file busy"). It passes.
            Err(e) if attempt < 40 && e.to_string().to_lowercase().contains("busy") => {
                attempt += 1;
                std::thread::sleep(std::time::Duration::from_millis(25));
            }
            Err(e) => panic!("{e}"),
        }
    };
    assert!(started.child.wait().unwrap().success());
    let recorded = std::fs::read_to_string(format!("{}.args", settings.diff_app)).unwrap();
    (started, recorded.lines().map(str::to_string).collect())
}

#[cfg(unix)]
#[test]
fn a_diff_program_gets_the_two_clips_as_files() {
    let tmp = tempfile::tempdir().unwrap();
    // Spaces in every path: the program's, and the data folder's.
    let dir = tmp.path().join("Ditto RS data").join(compare::FOLDER);
    let program = stand_in_program(&tmp.path().join("My Tools"), "fake diff");
    let settings = CompareSettings { diff_app: program.display().to_string(), save_as_utf8: true };

    // Text that would do harm if it ever reached a command line.
    let left = "first line\n$(touch pwned) `touch pwned` ; touch pwned & \"quoted\" 'single' \\ %PATH% *\n";
    let right = "first line\r\nsecond · naïve 👍\r\n";
    let (started, arguments) = run(&settings, &dir, (11, left), (12, right));

    let (left_file, right_file) = (dir.join("ditto_compare_11.txt"), dir.join("ditto_compare_12.txt"));
    assert_eq!((&started.left, &started.right), (&left_file, &right_file));
    assert_eq!(arguments, [left_file.display().to_string(), right_file.display().to_string()], "two arguments: the two paths, spaces and all");
    assert_eq!(std::fs::read(&left_file).unwrap(), left.as_bytes(), "the text as it is, in the file only");
    assert_eq!(std::fs::read(&right_file).unwrap(), right.as_bytes());
    assert!(!tmp.path().join("pwned").exists() && !std::path::Path::new("pwned").exists());

    // The next comparison keeps recent files and removes those of an hour ago.
    let long_ago = std::time::SystemTime::now() - std::time::Duration::from_secs(2 * 3600);
    std::fs::File::options().write(true).open(&left_file).unwrap().set_modified(long_ago).unwrap();
    let wide = CompareSettings { save_as_utf8: false, ..settings.clone() };
    let (_, arguments) = run(&wide, &dir, (12, "edited"), (13, "x"));
    assert_eq!(arguments.len(), 2);
    assert!(!left_file.exists(), "an hour old: removed");
    assert_eq!(std::fs::read(&right_file).unwrap(), [0xFF, 0xFE, b'e', 0, b'd', 0, b'i', 0, b't', 0, b'e', 0, b'd', 0], "replaced, as UTF-16 this time");
    assert_eq!(std::fs::read(dir.join("ditto_compare_13.txt")).unwrap(), [0xFF, 0xFE, b'x', 0]);

    // A clip compared with itself is one file, given twice (as in Ditto).
    let (started, arguments) = run(&settings, &dir, (13, "same"), (13, "same"));
    assert_eq!(started.left, started.right);
    assert_eq!(arguments, [started.left.display().to_string(), started.left.display().to_string()]);

    // When Ditto-RS starts, whatever is left from the last run goes.
    assert_eq!(compare::remove_files(&dir, None), 2);
    assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 0);
}

#[cfg(unix)]
#[test]
fn visual_studio_code_is_asked_for_a_diff() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join(compare::FOLDER);
    // Named like the program Ditto knows needs a parameter.
    let program = stand_in_program(&tmp.path().join("bin"), "code");
    let settings = CompareSettings { diff_app: program.display().to_string(), ..Default::default() };
    let (started, arguments) = run(&settings, &dir, (1, "a"), (2, "b"));
    assert_eq!(arguments, ["--diff".to_string(), started.left.display().to_string(), started.right.display().to_string()]);
    assert_eq!(started.command.args.len(), 3);
}
