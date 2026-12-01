//! Custom formats as scripts see them: Ditto's functions take any format by its name.

use super::*;
use crate::script::md5::Md5;

fn md5(bytes: &[u8]) -> String {
    let mut hash = Md5::new();
    hash.update(bytes);
    hash.hex_upper()
}

/// Cells copied in a spreadsheet, with two formats of the spreadsheet's own and one of Windows'.
fn cells() -> ScriptClip {
    let content = ClipContent::from_text("1\t2")
        .with(formats::HTML, b"<table>".to_vec())
        .with("Biff12", vec![1, 2, 3, 4, 5])
        .with("XML Spreadsheet", b"<?xml version=\"1.0\"?>".to_vec())
        .with("CF_DIF", b"TABLE".to_vec());
    ScriptClip::new(content, 500)
}

fn on_cells(source: &str) -> String {
    let ran = run_clip(source, cells());
    if let Verdict::Failed { error } = &ran.verdict {
        panic!("{source}\n=> {error}");
    }
    ran.output.trim_end_matches('\n').to_string()
}

#[test]
fn format_exists_knows_them_by_name() {
    for (name, there) in [
        ("Biff12", 1),
        ("biff12", 1),
        ("XML Spreadsheet", 1),
        ("xml SPREADSHEET", 1),
        ("CF_DIF", 1),
        // Windows' own names are compared exactly, as in Ditto.
        ("cf_dif", 0),
        ("CF_SYLK", 0),
        ("Biff8", 0),
        ("Biff12 ", 0),
        ("", 0),
        // The formats of the tick boxes are found as ever.
        ("CF_TEXT", 1),
        ("HTML Format", 1),
        ("PNG", 0),
    ] {
        assert_eq!(on_cells(&format!("print(clip.FormatExists(\"{name}\"))")), there.to_string(), "{name:?}");
    }
    // A clip without them has none.
    assert_eq!(run_clip("print(clip.FormatExists(\"Biff12\"))", rich()).output, "0\n");
    // Names of macOS and Linux are names like any other.
    let content = ClipContent::from_text("x").with("com.adobe.pdf", vec![1]).with("image/svg+xml", vec![2]);
    let ran = run_clip("print(clip.FormatExists(\"com.adobe.pdf\"))\nprint(clip.FormatExists(\"image/svg+xml\"))", ScriptClip::new(content, 500));
    assert_eq!(ran.output, "1\n1\n");
}

#[test]
fn their_size_and_md5_are_those_of_the_bytes_on_the_clipboard() {
    assert_eq!(on_cells("print(clip.GetClipSize(\"Biff12\"))"), "5");
    assert_eq!(on_cells("print(clip.GetClipSize(\"XML Spreadsheet\"))"), "21");
    assert_eq!(on_cells("print(clip.GetClipSize(\"Biff8\"))"), "0");
    assert_eq!(on_cells("print(clip.GetClipMD5(\"biff12\"))"), md5(&[1, 2, 3, 4, 5]));
    assert_eq!(on_cells("print(\"[\" + clip.GetClipMD5(\"Biff8\") + \"]\")"), "[]");
}

#[test]
fn remove_format_takes_one_away_and_leaves_the_rest() {
    let source = "print(clip.RemoveFormat(\"biff12\"))\nprint(clip.RemoveFormat(\"Biff12\"))\nprint(clip.FormatExists(\"Biff12\"))\n\
                  print(clip.GetClipSize(\"Biff12\"))\nprint(clip.GetClipMD5(\"Biff12\").size())\nreturn false";
    let ran = run_clip(source, cells());
    assert_eq!(ran.output, "1\n0\n0\n0\n0\n");
    assert_eq!(ran.clip.content().format_names(), ["CF_DIF", "XML Spreadsheet", "html", "text"]);
    assert_eq!(ran.clip.format_names(), ["CF_UNICODETEXT", "CF_TEXT", "HTML Format", "CF_DIF", "XML Spreadsheet"]);
    // All of them, one after the other.
    let ran = run_clip("for (name : [\"CF_DIF\", \"Biff12\", \"XML Spreadsheet\"]) { clip.RemoveFormat(name) }\nreturn false", cells());
    assert_eq!(ran.clip.content().format_names(), ["html", "text"]);
    // A script that fails has changed nothing.
    let ran = run_clip("clip.RemoveFormat(\"Biff12\")\nnothing()", cells());
    assert!(matches!(ran.verdict, Verdict::Failed { .. }));
    assert_eq!(ran.clip, cells());
}

#[test]
fn the_next_script_of_the_chain_sees_what_the_last_one_left() {
    let mut clip = cells();
    let chain = [("clip.RemoveFormat(\"Biff12\")\nreturn false", 4), ("return clip.FormatExists(\"Biff12\") == 1", 4), ("clip.RemoveFormat(\"CF_DIF\")\nreturn false", 3)];
    for (source, left) in chain {
        let run = run(source, &mut clip, &env(), &Limits::default());
        assert_eq!(run.verdict, Verdict::Continue, "{source}");
        assert_eq!(clip.content().formats().len(), left, "{source}");
    }
}

#[test]
fn setting_the_text_drops_them_with_every_other_format() {
    for source in ["clip.SetAsciiString(\"3\")\nreturn false", "clip.AsciiTextReplaceRegex(\"1\\\\s2\", \"3\")\nreturn false"] {
        let ran = run_clip(source, cells());
        assert_eq!(ran.verdict, Verdict::Continue);
        assert_eq!(ran.clip.content(), &ClipContent::from_text("3"), "{source}");
        assert_eq!(ran.clip.format_names(), ["CF_TEXT"]);
    }
    // Afterwards they can neither be found nor removed.
    assert_eq!(on_cells("clip.SetAsciiString(\"3\")\nprint(clip.FormatExists(\"Biff12\"))\nprint(clip.RemoveFormat(\"Biff12\"))"), "0\n0");
}

#[test]
fn a_clip_of_custom_formats_alone_goes_by_the_name_of_the_first() {
    let alone = || ClipContent::new().with("zeta", vec![1]).with("Alpha", vec![2]);
    let ran = run_clip("print(clip.DescriptionMatchesRegex(\"Alpha\"))\nprint(clip.GetAsciiString().size())\nreturn false", ScriptClip::new(alone(), 500));
    assert_eq!(ran.output, "1\n0\n");
    assert_eq!(ran.clip.format_names(), ["Alpha", "zeta"]);
    // Scripts that leave nothing of a copy keep it from being saved.
    let copied = |source: &str| {
        let item = ScriptItem { active: true, script: source.into(), ..ScriptItem::default() };
        let scripts = Scripts { on_copy: vec![item], on_paste: vec![] };
        run_copy_scripts(&scripts, alone(), &env(), 500, &Limits::default()).copy.map(|copy| copy.content)
    };
    assert_eq!(copied("clip.RemoveFormat(\"alpha\")\nclip.RemoveFormat(\"zeta\")\nreturn false"), None);
    assert_eq!(copied("clip.RemoveFormat(\"alpha\")\nreturn false"), Some(ClipContent::new().with("zeta", vec![1])));
}

#[test]
fn a_script_cannot_reach_what_is_not_a_custom_format() {
    // Formats another part of Ditto-RS may keep with a clip are not handed to scripts this way,
    // and nothing a script names is made up.
    let content = ClipContent::from_text("x").with("DataObject", vec![1]).with("a,b", vec![2]);
    let source = "print(clip.FormatExists(\"DataObject\"))\nprint(clip.FormatExists(\"a,b\"))\nprint(clip.RemoveFormat(\"a,b\"))\nreturn false";
    let ran = run_clip(source, ScriptClip::new(content.clone(), 500));
    assert_eq!(ran.output, "0\n0\n0\n");
    assert_eq!(ran.clip.content(), &content);
    // But SetAsciiString leaves the text alone, whatever else there was (Ditto: `DeleteAll`).
    let ran = run_clip("clip.SetAsciiString(\"y\")\nreturn false", ScriptClip::new(content, 500));
    assert_eq!(ran.clip.content(), &ClipContent::from_text("y"));
    // Names of any length and shape are just names.
    for name in ["x".repeat(100_000), "日本語".into(), "%s%n".into(), "../../x".into()] {
        assert_eq!(on_cells(&format!("print(clip.FormatExists(\"{name}\"))")), "0");
    }
}
