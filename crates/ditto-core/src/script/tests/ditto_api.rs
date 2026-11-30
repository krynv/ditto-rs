//! Ditto's own functions: every one registered on `clip`, and `FormatCurrentTime`.

use super::*;
use crate::script::md5::Md5;

fn md5(bytes: &[u8]) -> String {
    let mut hash = Md5::new();
    hash.update(bytes);
    hash.hex_upper()
}

/// What a script prints when run on the clip with every format.
fn on_rich(source: &str) -> String {
    let ran = run_clip(source, rich());
    if let Verdict::Failed { error } = &ran.verdict {
        panic!("{source}\n=> {error}");
    }
    ran.output.trim_end_matches('\n').to_string()
}

#[test]
fn every_function_ditto_registers_is_there() {
    // The names of ChaiScriptOnCopy.cpp, in its order.
    let registered = [
        "GetClipMD5",
        "GetClipSize",
        "GetAsciiString",
        "SetAsciiString",
        "GetActiveApp",
        "GetActiveAppTitle",
        "SetMakeTopSticky",
        "SetMakeLastSticky",
        "SetReplaceTopSticky",
        "FormatExists",
        "RemoveFormat",
        "SetParentId",
        "AsciiTextMatchesRegex",
        "AsciiTextReplaceRegex",
        "DescriptionMatchesRegex",
        "DescriptionReplaceRegex",
        "FormatCurrentTime",
    ];
    for name in registered {
        assert_eq!(show(&format!("function_exists(\"{name}\")")), "true", "{name}");
    }
    // Every one of them is in the reference the editor shows.
    let reference = reference();
    for name in registered {
        assert!(reference.clip.iter().any(|entry| entry.call.contains(&format!("{name}("))), "{name} is not in the reference");
    }
    assert_eq!(reference.clip.len(), registered.len());
    // Ditto does not register these two, although its class has them.
    fails_with("clip.GetUnicodeString()", "'GetUnicodeString' is not a function.");
    fails_with("clip.SetUnicodeString(\"x\")", "'SetUnicodeString' is not a function.");
}

#[test]
fn get_ascii_string_gives_the_text() {
    assert_eq!(run_text("print(clip.GetAsciiString())", "héllo wörld 日本").output, "héllo wörld 日本\n");
    assert_eq!(run_text("print(GetAsciiString(clip))", "as a plain function").output, "as a plain function\n");
    assert_eq!(run_text("print(clip.GetAsciiString().size())", "héllo").output, "5\n");
    let image = ScriptClip::new(ClipContent::from_png(tiny_png()), 500);
    assert_eq!(run_clip("print(\"[\" + clip.GetAsciiString() + \"]\")", image).output, "[]\n");
    assert_eq!(run_text("print(type_name(clip.GetAsciiString()))", "x").output, "string\n");
    fails_with("clip.GetAsciiString(1)", "it is called as clip.GetAsciiString()");
    fails_with("GetAsciiString()", "GetAsciiString is a function of clip");
    fails_with("\"abc\".GetAsciiString()", "GetAsciiString is a function of clip");
}

#[test]
fn set_ascii_string_makes_the_clip_that_text_alone() {
    let ran = run_clip("clip.SetAsciiString(\"only this\")\nreturn false", rich());
    assert_eq!(ran.verdict, Verdict::Continue);
    assert_eq!(ran.clip.content(), &ClipContent::from_text("only this"));
    assert_eq!(ran.clip.format_names(), vec!["CF_TEXT"]);
    // What the script reads afterwards is what it set.
    let ran = run_clip("clip.SetAsciiString(clip.GetAsciiString() + \"!\")\nprint(clip.GetAsciiString())\nprint(clip.FormatExists(\"HTML Format\"))\nprint(clip.FormatExists(\"CF_UNICODETEXT\"))", rich());
    assert_eq!(ran.output, "Hello, World!\n0\n0\n");
    assert_eq!(run_text("clip.SetAsciiString(\"ünï 日本\")\nreturn false", "x").clip.content().text(), Some("ünï 日本"));
    fails_with("clip.SetAsciiString(5)", "it is called as clip.SetAsciiString(\"text\")");
    fails_with("clip.SetAsciiString()", "it is called as clip.SetAsciiString(\"text\")");
    fails_with("print(clip.SetAsciiString(\"x\"))", "cannot be turned into text");
}

#[test]
fn format_exists_answers_one_or_zero_for_windows_names() {
    for (name, there) in [
        ("CF_UNICODETEXT", 1),
        ("CF_TEXT", 1),
        ("HTML Format", 1),
        ("html format", 1),
        ("Rich Text Format", 1),
        ("CF_DIB", 1),
        ("PNG", 1),
        ("CF_HDROP", 1),
        ("text", 1),
        ("html", 1),
        ("rtf", 1),
        ("png", 1),
        ("files", 1),
        ("cf_text", 0),
        ("CF_BITMAP", 0),
        ("FileNameW", 0),
        ("", 0),
    ] {
        assert_eq!(on_rich(&format!("print(clip.FormatExists(\"{name}\"))")), there.to_string(), "{name}");
    }
    assert_eq!(run_text("print(clip.FormatExists(\"HTML Format\"))\nprint(clip.FormatExists(\"CF_DIB\"))", "plain").output, "0\n0\n");
    // It is Ditto's BOOL: an int to ChaiScript, which wants a comparison in a condition.
    assert_eq!(on_rich("print(type_name(clip.FormatExists(\"CF_TEXT\")))"), "int");
    assert_eq!(on_rich("if (clip.FormatExists(\"PNG\") == 1) { print(\"picture\") }\nif (clip.FormatExists(\"nope\") != 0) { print(\"never\") }"), "picture");
    let error = fails_with("if (clip.FormatExists(\"PNG\")) { }", "Condition not boolean");
    assert!(error.message.contains("== 1 or != 0"), "{error}");
    fails_with("clip.FormatExists(13)", "it is called as clip.FormatExists(\"format name\")");
}

#[test]
fn remove_format_takes_one_format_away() {
    let ran = run_clip("print(clip.RemoveFormat(\"HTML Format\"))\nprint(clip.RemoveFormat(\"HTML Format\"))\nprint(clip.RemoveFormat(\"nope\"))\nreturn false", rich());
    assert_eq!(ran.output, "1\n0\n0\n");
    assert!(!ran.clip.content().has(formats::HTML));
    assert_eq!(ran.clip.format_names(), vec!["CF_UNICODETEXT", "CF_TEXT", "Rich Text Format", "CF_DIB", "CF_HDROP"]);
    // The text has two Windows names and stays until both are removed; a picture goes with either of its names.
    let ran = run_clip("clip.RemoveFormat(\"CF_TEXT\")\nprint(clip.FormatExists(\"CF_UNICODETEXT\"))\nprint(clip.GetAsciiString().size())\nreturn false", rich());
    assert_eq!(ran.output, "1\n0\n");
    assert_eq!(ran.clip.content().text(), Some("Hello, World"));
    let ran = run_clip("clip.RemoveFormat(\"CF_TEXT\")\nclip.RemoveFormat(\"CF_UNICODETEXT\")\nclip.RemoveFormat(\"CF_DIB\")\nprint(clip.FormatExists(\"PNG\"))\nreturn false", rich());
    assert_eq!(ran.output, "0\n");
    assert_eq!(ran.clip.format_names(), vec!["HTML Format", "Rich Text Format", "CF_HDROP"]);
    let ran = run_clip("clip.RemoveFormat(\"Rich Text Format\")\nclip.RemoveFormat(\"CF_HDROP\")\nclip.RemoveFormat(\"PNG\")\nreturn false", rich());
    assert_eq!(ran.clip.content(), &ClipContent::from_text("Hello, World").with(formats::HTML, b"<b>Hello</b>, World".to_vec()));
}

#[test]
fn clip_size_and_md5_are_those_of_the_windows_forms() {
    // "Hello, World" is 12 characters.
    assert_eq!(on_rich("print(clip.GetClipSize(\"CF_UNICODETEXT\"))"), "26");
    assert_eq!(on_rich("print(clip.GetClipSize(\"CF_TEXT\"))"), "13");
    assert_eq!(on_rich("print(clip.GetClipSize(\"HTML Format\"))"), "19");
    assert_eq!(on_rich("print(clip.GetClipSize(\"Rich Text Format\"))"), "20");
    assert_eq!(on_rich("print(clip.GetClipSize(\"PNG\"))"), tiny_png().len().to_string());
    assert_eq!(on_rich("print(clip.GetClipSize(\"CF_DIB\"))"), "64");
    assert_eq!(on_rich("print(clip.GetClipSize(\"nope\"))"), "0");
    assert_eq!(on_rich("print(type_name(clip.GetClipSize(\"CF_TEXT\")))"), "size_t");
    assert_eq!(on_rich("print(clip.GetClipSize(\"CF_TEXT\") > 10 && clip.GetClipSize(\"CF_DIB\") < 5000000)"), "true");

    assert_eq!(on_rich("print(clip.GetClipMD5(\"CF_TEXT\"))"), md5(b"Hello, World\0"));
    let wide: Vec<u8> = "Hello, World".encode_utf16().chain([0]).flat_map(u16::to_le_bytes).collect();
    assert_eq!(on_rich("print(clip.GetClipMD5(\"CF_UNICODETEXT\"))"), md5(&wide));
    assert_eq!(on_rich("print(clip.GetClipMD5(\"HTML Format\"))"), md5(b"<b>Hello</b>, World"));
    assert_eq!(on_rich("print(clip.GetClipMD5(\"PNG\"))"), md5(&tiny_png()));
    assert_eq!(on_rich("print(clip.GetClipMD5(\"CF_DIB\"))"), md5(&tiny_png()));
    assert_eq!(on_rich("print(\"[\" + clip.GetClipMD5(\"nope\") + \"]\")"), "[]");
    assert_eq!(on_rich("print(clip.GetClipMD5(\"CF_TEXT\").size())"), "32");
    // The example in Ditto's own source: recognise one particular copy and do not save it.
    let script = format!("var md5 = clip.GetClipMD5(\"CF_TEXT\")\nreturn md5 == \"{}\"", md5(b"Hello, World\0"));
    assert_eq!(run_clip(&script, rich()).verdict, Verdict::Cancel);
    assert_eq!(run_text(&script, "something else").verdict, Verdict::Continue);
    fails_with("clip.GetClipMD5(13)", "it is called as clip.GetClipMD5(\"format name\")");
    fails_with("clip.GetClipSize()", "it is called as clip.GetClipSize(\"format name\")");
}

#[test]
fn the_app_and_its_window_title() {
    assert_eq!(out("print(clip.GetActiveApp())\nprint(clip.GetActiveAppTitle())"), "chrome.exe\nInbox - Mail");
    assert_eq!(verdict("return clip.GetActiveApp() == \"chrome.exe\""), Verdict::Cancel);
    assert_eq!(verdict("return clip.GetActiveAppTitle().find(\"Mail\") != -1"), Verdict::Cancel);
    // Ditto hands over the name of the app in lower case; the title is left as it is.
    let copy = ScriptEnv::for_copy(Some("Google Chrome"), Some("Ditto-RS - GitHub"), vec![1]);
    assert_eq!((copy.active_app.as_str(), copy.active_app_title.as_str()), ("google chrome", "Ditto-RS - GitHub"));
    assert_eq!(ScriptEnv::for_copy(Some("EXCEL.EXE"), None, vec![]).active_app, "excel.exe");
    assert_eq!(ScriptEnv::for_copy(None, None, vec![]).active_app, "");
    // A paste script is given neither, as in Ditto.
    let mut clip = text_clip("x");
    let run = run("print(\"[\" + clip.GetActiveApp() + clip.GetActiveAppTitle() + \"]\")", &mut clip, &ScriptEnv::for_paste(), &Limits::default());
    assert_eq!(run.output, "[]\n");
    fails_with("clip.GetActiveApp(1)", "it is called as clip.GetActiveApp()");
}

#[test]
fn set_parent_id_files_the_clip_in_a_group_that_exists() {
    let ran = run_text("print(clip.SetParentId(3))\nreturn false", "x");
    assert_eq!((ran.output.as_str(), ran.clip.group_id()), ("1\n", Some(3)));
    let ran = run_text("print(clip.SetParentId(99))\nreturn false", "x");
    assert_eq!((ran.output.as_str(), ran.clip.group_id()), ("0\n", None));
    // A group that does not exist leaves an earlier choice alone; any number will do for the number.
    let ran = run_text("clip.SetParentId(7.0)\nclip.SetParentId(-1)\nreturn false", "x");
    assert_eq!(ran.clip.group_id(), Some(7));
    assert_eq!(run_text("if (clip.SetParentId(3) == 1) { print(\"filed\") }", "x").output, "filed\n");
    fails_with("clip.SetParentId(\"3\")", "it is called as clip.SetParentId(number of the group)");
    fails_with("clip.SetParentId()", "it is called as clip.SetParentId(number of the group)");
}

#[test]
fn the_three_sticky_requests() {
    assert_eq!(run_text("return false", "x").clip.sticky(), None);
    assert_eq!(run_text("clip.SetMakeTopSticky()\nreturn false", "x").clip.sticky(), Some(StickyRequest::Top));
    assert_eq!(run_text("clip.SetMakeLastSticky()\nreturn false", "x").clip.sticky(), Some(StickyRequest::Last));
    assert_eq!(run_text("clip.SetReplaceTopSticky()\nreturn false", "x").clip.sticky(), Some(StickyRequest::ReplaceTop));
    assert_eq!(run_text("clip.SetMakeTopSticky()\nclip.SetMakeLastSticky()\nreturn false", "x").clip.sticky(), Some(StickyRequest::Last), "the last request counts");
    fails_with("clip.SetMakeTopSticky(1)", "it is called as clip.SetMakeTopSticky()");
    fails_with("print(clip.SetMakeTopSticky())", "cannot be turned into text");
}

#[test]
fn ascii_text_matches_regex_wants_the_whole_text_to_match() {
    let matches = |pattern: &str, text: &str| run_text(&format!("print(clip.AsciiTextMatchesRegex(\"{pattern}\"))"), text).output;
    assert_eq!(matches("test", "test"), "1\n");
    assert_eq!(matches("test", "a test"), "0\n");
    assert_eq!(matches(".*test.*", "a test here"), "1\n");
    assert_eq!(matches("^[0-9]+$", "12345"), "1\n");
    assert_eq!(matches("[0-9]+", "123 45"), "0\n");
    assert_eq!(matches("\\\\d{3}-\\\\d{4}", "555-0199"), "1\n");
    assert_eq!(matches("\\\\s*", "  \t "), "1\n");
    assert_eq!(matches("https?://.*", "https://example.com/page"), "1\n");
    // A dot does not match the end of a line, so text of several lines needs another way to say "anything".
    assert_eq!(matches(".*secret.*", "one\nsecret\nthree"), "0\n");
    assert_eq!(matches("[\\\\s\\\\S]*secret[\\\\s\\\\S]*", "one\nsecret\nthree"), "1\n");
    assert_eq!(matches("\\\\w+", "héllo"), "1\n");
    assert_eq!(matches("...", "日本語"), "1\n");
    assert_eq!(run_clip("print(clip.AsciiTextMatchesRegex(\"\"))", ScriptClip::new(ClipContent::from_png(tiny_png()), 500)).output, "1\n", "no text is the empty text");
    assert_eq!(verdict("if (clip.AsciiTextMatchesRegex(\"sam.*\") == 1) { return true }\nreturn false"), Verdict::Cancel);
    // A pattern that cannot be used is an error of the script, with the reason.
    let error = fails_with("clip.AsciiTextMatchesRegex(\"(unclosed\")", "Invalid regular expression");
    assert_eq!((error.kind, error.line, error.column), (ErrorKind::Runtime, 1, 1));
    fails_with("clip.AsciiTextMatchesRegex(\"(a)\\\\1\")", "back-references such as \\1 are not supported in Ditto-RS");
    fails_with("clip.AsciiTextMatchesRegex(\"a(?=b)\")", "look-ahead");
    fails_with("clip.AsciiTextMatchesRegex()", "it is called as clip.AsciiTextMatchesRegex(\"regular expression\")");
    fails_with("clip.AsciiTextMatchesRegex(1)", "it is called as clip.AsciiTextMatchesRegex");
}

#[test]
fn ascii_text_replace_regex_changes_the_text_and_drops_the_other_formats() {
    let ran = run_clip("clip.AsciiTextReplaceRegex(\"World\", \"Ditto\")\nreturn false", rich());
    assert_eq!(ran.clip.content(), &ClipContent::from_text("Hello, Ditto"), "as in Ditto, the clip is then the new text alone");
    assert_eq!(ran.clip.format_names(), vec!["CF_TEXT"]);
    // Nothing to replace: nothing is touched.
    let ran = run_clip("clip.AsciiTextReplaceRegex(\"absent\", \"x\")\nreturn false", rich());
    assert_eq!(ran.clip, rich());
    let replace = |pattern: &str, with: &str, text: &str| {
        let ran = run_text(&format!("clip.AsciiTextReplaceRegex(\"{pattern}\", \"{with}\")\nreturn false"), text);
        assert_eq!(ran.verdict, Verdict::Continue, "{pattern}");
        ran.clip.content().text().unwrap_or_default().to_string()
    };
    assert_eq!(replace("o", "0", "foo boo"), "f00 b00");
    assert_eq!(replace("(\\\\w+)@(\\\\w+)", "$2 at $1", "me@host"), "host at me");
    assert_eq!(replace("b+", "[$&]", "abbbc"), "a[bbb]c");
    assert_eq!(replace("\\\\s+\\$", "", "trailing  \n"), "trailing");
    assert_eq!(replace("^\\\\s+|\\\\s+\\$", "", "  both ends  "), "both ends");
    assert_eq!(replace("é", "e", "café"), "cafe");
    assert_eq!(replace("(http://www\\\\.)(.*)", "$2", "http://www.example.com"), "example.com");
    assert_eq!(replace("\\r?\\n", " ", "one\r\ntwo\nthree"), "one two three");
    // As in Ditto, a clip without text has the empty text, which a pattern can match.
    let image = ScriptClip::new(ClipContent::from_png(tiny_png()), 500);
    assert_eq!(run_clip("clip.AsciiTextReplaceRegex(\"x\", \"y\")\nreturn false", image.clone()).clip, image);
    assert_eq!(run_clip("clip.AsciiTextReplaceRegex(\"^\", \"new\")\nreturn false", image).clip.content(), &ClipContent::from_text("new"));
    fails_with("clip.AsciiTextReplaceRegex(\"[\", \"x\")", "Invalid regular expression");
    fails_with("clip.AsciiTextReplaceRegex(\"a\")", "it is called as clip.AsciiTextReplaceRegex(\"regular expression\", \"replacement\")");
}

#[test]
fn the_description_functions_work_on_the_text_shown_in_the_list() {
    // The description is the start of the text, as long as the user's setting says.
    let long = ScriptClip::new(ClipContent::from_text("0123456789 and more"), 10);
    assert_eq!(long.description(), "0123456789");
    assert_eq!(run_clip("print(clip.DescriptionMatchesRegex(\"[0-9]+\"))\nprint(clip.AsciiTextMatchesRegex(\"[0-9]+\"))", long).output, "1\n0\n");
    assert_eq!(run_clip("print(clip.DescriptionMatchesRegex(\"Image.*\"))", ScriptClip::new(ClipContent::from_png(tiny_png()), 500)).output, "1\n");
    // A change is seen by what follows, in this script and the next of the chain.
    let ran = run_text("clip.DescriptionReplaceRegex(\"sample\", \"changed\")\nprint(clip.DescriptionMatchesRegex(\"changed\"))\nreturn false", "sample");
    assert_eq!(ran.output, "1\n");
    assert_eq!(ran.clip.description(), "changed");
    assert_eq!(ran.clip.content(), &ClipContent::from_text("sample"), "the clip itself is not touched");
    assert_eq!(run_clip("print(clip.DescriptionMatchesRegex(\"changed\"))", ran.clip).output, "1\n");
    fails_with("clip.DescriptionMatchesRegex(\"(\")", "Invalid regular expression");
    fails_with("clip.DescriptionReplaceRegex(\"a\")", "it is called as clip.DescriptionReplaceRegex");
}

#[test]
fn format_current_time_uses_strftime_codes() {
    assert_eq!(show("FormatCurrentTime(\"%Y-%m-%d %H:%M:%S\")"), "2024-03-06 14:05:09");
    assert_eq!(show("FormatCurrentTime(\"%m/%d/%Y\")"), "03/06/2024");
    assert_eq!(show("FormatCurrentTime(\"%A, %#d %B\")"), "Wednesday, 6 March");
    assert_eq!(show("FormatCurrentTime(\"100%%\")"), "100%");
    assert_eq!(show("\"[\" + FormatCurrentTime(\"%Q\") + \"]\""), "[]", "an unknown code gives an empty string, as in Ditto");
    assert_eq!(show("FormatCurrentTime(\"\").empty()"), "true");
    // With the system's clock: four digits of year, whatever the year.
    let mut clip = text_clip("x");
    let run = run("print(FormatCurrentTime(\"%Y\").size())", &mut clip, &ScriptEnv::default(), &Limits::default());
    assert_eq!(run.output, "4\n");
    fails_with("FormatCurrentTime()", "it is called as FormatCurrentTime(\"format\")");
    fails_with("FormatCurrentTime(5)", "it is called as FormatCurrentTime(\"format\")");
    fails_with("clip.FormatCurrentTime(\"%Y\")", "it is called as FormatCurrentTime(\"format\")");
}

#[test]
fn a_script_that_fails_changes_nothing() {
    // Ditto changes the clip as the script goes; here the work of a failed script is dropped whole.
    let ran = run_clip("clip.RemoveFormat(\"HTML Format\")\nclip.SetAsciiString(\"half done\")\nclip.SetParentId(3)\nclip.SetMakeTopSticky()\nnothing_like_this()", rich());
    assert!(matches!(&ran.verdict, Verdict::Failed { error } if error.line == 5 && error.message.contains("Can not find object: nothing_like_this")), "{:?}", ran.verdict);
    assert_eq!(ran.clip, rich());
    let ran = run_clip("clip.SetAsciiString(\"half done\")\nreturn (", rich());
    assert!(matches!(&ran.verdict, Verdict::Failed { error } if error.kind == ErrorKind::Syntax));
    assert_eq!(ran.clip, rich());
}

#[test]
fn a_script_that_ends_without_true_or_false_keeps_what_it_did() {
    // Ditto notes "cannot perform boxed_cast" and saves the copy as the script left it.
    let ran = run_clip("clip.RemoveFormat(\"HTML Format\")", rich());
    assert_eq!(ran.verdict, Verdict::NotBoolean { found: "the int 1".into() });
    assert!(!ran.clip.content().has(formats::HTML));
    let ran = run_clip("clip.SetAsciiString(\"x\")", rich());
    assert_eq!(ran.verdict, Verdict::NotBoolean { found: "nothing (void)".into() });
    assert_eq!(ran.clip.content(), &ClipContent::from_text("x"));
    // A script that returns true has its changes too; nothing is done with them.
    let ran = run_clip("clip.SetAsciiString(\"x\")\nreturn true", rich());
    assert_eq!(ran.verdict, Verdict::Cancel);
    assert_eq!(ran.clip.content(), &ClipContent::from_text("x"));
}
