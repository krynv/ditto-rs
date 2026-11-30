//! Whole scripts and whole flows: the examples of the reference, the chain of copy scripts,
//! a paste script, the list of scripts in the settings, and saving what the scripts made.

use super::*;

fn script(name: &str, source: &str) -> ScriptItem {
    ScriptItem { active: true, name: name.into(), script: source.into(), guid: format!("guid-{name}"), ..ScriptItem::default() }
}

/// Copy scripts named `s1`, `s2` and so on, all active.
fn copy_scripts(sources: &[&str]) -> Scripts {
    Scripts { on_copy: sources.iter().enumerate().map(|(index, source)| script(&format!("s{}", index + 1), source)).collect(), on_paste: vec![] }
}

fn example(title: &str) -> &'static str {
    reference().examples.into_iter().find(|example| example.title == title).unwrap_or_else(|| panic!("there is no example called {title}")).script
}

/// Run a script for a copy of `clip` made in `app`.
fn copied_in(app: &str, source: &str, clip: ScriptClip) -> Ran {
    let mut clip = clip;
    let env = ScriptEnv { now: env().now, ..ScriptEnv::for_copy(Some(app), Some("A window"), vec![3, 7]) };
    let run = run(source, &mut clip, &env, &Limits::default());
    if let Verdict::Failed { error } = &run.verdict {
        panic!("{source}\n=> {error}");
    }
    Ran { verdict: run.verdict, clip, output: run.output }
}

fn run_chain(scripts: &Scripts, content: ClipContent) -> CopyRun {
    run_copy_scripts(scripts, content, &env(), 500, &tight())
}

fn verdicts(reports: &[RunReport]) -> Vec<(&str, &Verdict)> {
    reports.iter().map(|report| (report.name.as_str(), &report.run.verdict)).collect()
}

// ---- the reference ----------------------------------------------------------------------

#[test]
fn every_example_of_the_reference_runs_and_ends_with_true_or_false() {
    let reference = reference();
    assert_eq!(reference.examples.len(), 6);
    for example in &reference.examples {
        check(example.script).unwrap_or_else(|error| panic!("{}: {error}", example.title));
        let image = ScriptClip::new(ClipContent::from_png(tiny_png()), 500);
        for clip in [rich(), text_clip(""), text_clip("https://example.com/?utm_source=x"), text_clip("  two\nlines  "), image] {
            let ran = run_clip(example.script, clip);
            assert!(matches!(ran.verdict, Verdict::Continue | Verdict::Cancel), "{}: {:?}", example.title, ran.verdict);
        }
        assert!(!example.title.is_empty() && example.script.contains("return "), "{}", example.title);
    }
    assert_eq!(reference.examples.iter().filter(|example| example.paste).count(), 1);
}

#[test]
fn what_the_reference_shows_can_be_run_as_it_stands() {
    let reference = reference();
    // The names the entries use, as a script would have them.
    let setting = "var number = 3\nvar n = 5\nvar x = 1\nvar a = 1\nvar b = 2\nvar c = true\nvar start = 0\nvar length = 2\nvar s = \"sample text\"\nvar v = [1, 2, 3]\nvar list = [1, 2]\nvar m = [\"key\": 1]\ndef f(x) { return x > 1 }\n";
    let mut tried = 0;
    for entry in reference.clip.iter().chain(&reference.language).chain(&reference.text).chain(&reference.containers) {
        assert!(!entry.does.is_empty() && entry.does.ends_with('.'), "{}", entry.call);
        // Two rows only list operators.
        if entry.call.starts_with("&&") || entry.call.starts_with("+  -") {
            continue;
        }
        // Some rows show two calls, three spaces apart.
        for call in entry.call.split("   ").map(str::trim).filter(|call| !call.is_empty()) {
            let source = if call.starts_with("var ") || call.starts_with("def ") { format!("{call}\nreturn false") } else { format!("{setting}{call}\nreturn false") };
            let ran = run_clip(&source, rich());
            assert!(matches!(ran.verdict, Verdict::Continue | Verdict::Cancel), "{call}\n=> {:?}", ran.verdict);
            tried += 1;
        }
    }
    assert!(tried > 45, "only {tried} calls were tried");
    // Every format name of the reference is one a clip can have.
    assert_eq!(reference.formats.len(), 7);
    for format in &reference.formats {
        let ran = run_clip(&format!("print(clip.FormatExists({}))", format.call), rich());
        assert_eq!(ran.output, "1\n", "{}", format.call);
    }
    // And what it says of regular expressions holds.
    assert_eq!(reference.regex.len(), 7);
    let matches = |pattern: &str, text: &str| run_text(&format!("print(clip.AsciiTextMatchesRegex(\"{pattern}\"))"), text).output == "1\n";
    assert!(!matches(".", "\n") && matches("[\\\\s\\\\S]", "\n"));
    assert!(matches("\\\\d+", "2024") && matches("\\\\w+", "a_1") && matches("\\\\s", "\n"));
    assert!(matches("[abc][^abc][a-z]", "axq") && matches("a*b+c?d{2,5}", "bddd") && matches("(a|b)", "b"));
    assert_eq!(run_text("clip.AsciiTextReplaceRegex(\"^(a|b)$\", \"<$1>\")\nprint(clip.GetAsciiString())", "a\nb\nc").output, "<a>\n<b>\nc\n");
    fails_with("clip.AsciiTextMatchesRegex(\"(a)\\\\1\")", "back-references");
    fails_with("clip.AsciiTextMatchesRegex(\"a(?=b)\")", "look-ahead");
    fails_with("clip.AsciiTextMatchesRegex(\"a(?!b)\")", "look-ahead");
}

#[test]
fn copies_made_in_one_app_are_not_saved() {
    let source = example("Do not save copies made in one app");
    assert_eq!(copied_in("KeePassXC", source, text_clip("a password")).verdict, Verdict::Cancel);
    assert_eq!(copied_in("keepassxc", source, text_clip("a password")).verdict, Verdict::Cancel);
    assert_eq!(copied_in("Safari", source, text_clip("a link")).verdict, Verdict::Continue);
    assert_eq!(copied_in("", source, text_clip("no app known")).verdict, Verdict::Continue);
    // The way Ditto's own users write it, for a Windows program and for a window by its title.
    let windows = "if (clip.GetActiveApp() == \"keepass.exe\") { return true; }\nif (clip.GetActiveAppTitle().find(\"Private\") != -1) { return true; }\nreturn false;";
    assert_eq!(copied_in("KeePass.exe", windows, text_clip("x")).verdict, Verdict::Cancel);
    assert_eq!(copied_in("notepad.exe", windows, text_clip("x")).verdict, Verdict::Continue);
    let mut clip = text_clip("x");
    let private = ScriptEnv::for_copy(Some("firefox.exe"), Some("Bank - Private Browsing"), vec![]);
    assert_eq!(run(windows, &mut clip, &private, &Limits::default()).verdict, Verdict::Cancel);
}

#[test]
fn tracking_parameters_are_stripped_from_a_link() {
    let source = example("Strip tracking parameters from a link");
    for (before, after) in [
        ("https://example.com/page?utm_source=news&id=5&utm_medium=email#top", "https://example.com/page?id=5#top"),
        ("https://example.com/?utm_source=a", "https://example.com/"),
        ("https://example.com/?utm_source=a&utm_medium=b&utm_campaign=c", "https://example.com/"),
        ("https://example.com/a?x=1&utm_campaign=z", "https://example.com/a?x=1"),
        ("https://example.com/a?utm_campaign=z&x=1", "https://example.com/a?x=1"),
        ("http://example.com/a?utm_a=1&utm_b=2#frag", "http://example.com/a#frag"),
        ("https://example.com/a?x=1&utm_a=1&utm_b=2&y=2", "https://example.com/a?x=1&y=2"),
        ("https://example.com/a?x=1", "https://example.com/a?x=1"),
        ("https://example.com/", "https://example.com/"),
        ("https://example.com/autumn_sale?mutm_x=1", "https://example.com/autumn_sale?mutm_x=1"),
    ] {
        let ran = copied_in("firefox", source, text_clip(before));
        assert_eq!(ran.verdict, Verdict::Continue, "{before}");
        assert_eq!(ran.clip.content().text(), Some(after), "{before}");
    }
    // Text that is not a link, or more than a link, is left alone with all its formats.
    assert_eq!(copied_in("firefox", source, rich()).clip, rich());
    let sentence = "see https://example.com/?utm_source=a for more";
    assert_eq!(copied_in("firefox", source, text_clip(sentence)).clip, text_clip(sentence));
    // A link copied from a browser comes with HTML; cleaned, it is the plain address.
    let link = ScriptClip::new(ClipContent::from_text("https://example.com/?utm_source=a").with(formats::HTML, b"<a href=\"https://example.com/?utm_source=a\">x</a>".to_vec()), 500);
    assert_eq!(copied_in("firefox", source, link).clip.content(), &ClipContent::from_text("https://example.com/"));
}

#[test]
fn text_is_trimmed() {
    let source = example("Trim spaces and line breaks from text");
    let ran = copied_in("notes", source, text_clip("  hello world \r\n\t"));
    assert_eq!((ran.verdict, ran.clip.content().text()), (Verdict::Continue, Some("hello world")));
    assert_eq!(copied_in("notes", source, text_clip("  line one\n  line two  ")).clip.content().text(), Some("line one\n  line two"));
    // Text that needs no trimming keeps its other formats; so does a clip without text.
    assert_eq!(copied_in("notes", source, rich()).clip, rich());
    let image = ScriptClip::new(ClipContent::from_png(tiny_png()), 500);
    assert_eq!(copied_in("notes", source, image.clone()).clip, image);
    // The same with a regular expression, which runs in Ditto as well.
    let with_regex = "clip.AsciiTextReplaceRegex(\"^\\\\s+|\\\\s+\\$\", \"\")\nreturn false";
    assert_eq!(copied_in("notes", with_regex, text_clip("  hello world \n")).clip.content().text(), Some("hello world"));
}

#[test]
fn the_html_format_is_dropped_from_browser_copies() {
    let source = example("Keep only the plain text of copies from a browser");
    for browser in ["chrome.exe", "Google Chrome", "firefox", "Firefox.exe", "Safari"] {
        let ran = copied_in(browser, source, rich());
        assert_eq!(ran.verdict, Verdict::Continue, "{browser}");
        assert_eq!(ran.clip.format_names(), vec!["CF_UNICODETEXT", "CF_TEXT", "CF_DIB", "CF_HDROP"], "{browser}");
        assert_eq!(ran.clip.content().text(), Some("Hello, World"));
    }
    assert_eq!(copied_in("TextEdit", source, rich()).clip, rich());
    // The one-line way.
    let ran = copied_in("anything", "clip.RemoveFormat(\"HTML Format\")\nreturn false", rich());
    assert!(!ran.clip.content().has(formats::HTML) && ran.clip.content().has(formats::RTF));
}

#[test]
fn very_large_pictures_are_not_saved() {
    let source = example("Do not save very large pictures");
    // The header of a PNG says how large the picture is; nothing more of it is needed here.
    let picture = |width: u32, height: u32| {
        let mut png = vec![0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A, 0, 0, 0, 13, b'I', b'H', b'D', b'R'];
        png.extend(width.to_be_bytes());
        png.extend(height.to_be_bytes());
        png.extend([8, 6, 0, 0, 0]);
        ScriptClip::new(ClipContent::from_png(png), 500)
    };
    assert_eq!(copied_in("preview", source, picture(3000, 2000)).verdict, Verdict::Cancel, "24 million bytes as a bitmap");
    assert_eq!(copied_in("preview", source, picture(1920, 1080)).verdict, Verdict::Continue);
    assert_eq!(copied_in("preview", source, picture(60_000, 60_000)).verdict, Verdict::Cancel, "sizes beyond four thousand million are still sizes");
    assert_eq!(copied_in("preview", source, rich()).verdict, Verdict::Continue);
    assert_eq!(copied_in("preview", source, text_clip("no picture")).verdict, Verdict::Continue);
}

#[test]
fn the_time_is_added_on_paste() {
    let source = example("Paste with the time added");
    let item = script("stamp", source);
    let pasted = run_paste_script(&item, ClipContent::from_text("Meeting notes"), &ScriptEnv { now: env().now, ..ScriptEnv::for_paste() }, 500, &Limits::default());
    assert_eq!(pasted.report.run.verdict, Verdict::Continue);
    assert_eq!(pasted.content, Some(ClipContent::from_text("Meeting notes 2024-03-06 14:05")));
    assert_eq!((pasted.report.guid.as_str(), pasted.report.name.as_str()), ("guid-stamp", "stamp"));
    // With the clock of the machine the result has the same shape.
    let pasted = run_paste_script(&item, ClipContent::from_text("x"), &ScriptEnv::for_paste(), 500, &Limits::default());
    let text = pasted.content.and_then(|content| content.text().map(String::from)).unwrap_or_default();
    assert_eq!(text.len(), "x 2024-03-06 14:05".len(), "{text}");
    assert!(text.starts_with("x 20"), "{text}");
}

#[test]
fn scripts_as_ditto_users_write_them() {
    // Semicolons, braces on their own lines, comments, comparison of the 1 or 0 Ditto answers with.
    let group_by_content = "// file links in a group of their own\r\nif (clip.AsciiTextMatchesRegex(\"https?://.*\") == 1)\r\n{\r\n\tclip.SetParentId(7);\r\n}\r\nreturn false;\r\n";
    let ran = copied_in("chrome.exe", group_by_content, text_clip("https://example.com"));
    assert_eq!((ran.verdict, ran.clip.group_id()), (Verdict::Continue, Some(7)));
    assert_eq!(copied_in("chrome.exe", group_by_content, text_clip("not a link")).clip.group_id(), None);

    let upper_case_on_paste = "var text = clip.GetAsciiString();\nvar result = \"\";\nfor (var i = 0; i < text.size(); ++i)\n{\n\tvar c = text[i];\n\tif (c >= 'a' && c <= 'z') { c = char(c - 32); }\n\tresult += c;\n}\nclip.SetAsciiString(result);\nreturn false;";
    assert_eq!(copied_in("", upper_case_on_paste, text_clip("Hello, World 1")).clip.content().text(), Some("HELLO, WORLD 1"));

    let ignore_short = "if (clip.GetAsciiString().size() < 3 && clip.FormatExists(\"CF_DIB\") == 0 && clip.FormatExists(\"CF_HDROP\") == 0) { return true; }\nreturn false;";
    assert_eq!(copied_in("x", ignore_short, text_clip("ab")).verdict, Verdict::Cancel);
    assert_eq!(copied_in("x", ignore_short, text_clip("abc")).verdict, Verdict::Continue);
    assert_eq!(copied_in("x", ignore_short, ScriptClip::new(ClipContent::from_png(tiny_png()), 500)).verdict, Verdict::Continue);

    let sticky_from_app = "if (clip.GetActiveApp() == \"notepad.exe\") { clip.SetMakeTopSticky(); }\nreturn false;";
    assert_eq!(copied_in("Notepad.exe", sticky_from_app, text_clip("x")).clip.sticky(), Some(StickyRequest::Top));
    assert_eq!(copied_in("calc.exe", sticky_from_app, text_clip("x")).clip.sticky(), None);

    let lines_to_commas = "var text = clip.GetAsciiString()\nvar parts = []\nvar current = \"\"\nfor (c : text) {\n    if (c == '\\n') {\n        if (!current.trim().empty()) { parts.push_back(current.trim()) }\n        current = \"\"\n    } else {\n        current += c\n    }\n}\nif (!current.trim().empty()) { parts.push_back(current.trim()) }\nclip.SetAsciiString(join(parts, \", \"))\nreturn false";
    assert_eq!(copied_in("x", lines_to_commas, text_clip("one\r\n two \n\nthree")).clip.content().text(), Some("one, two, three"));

    let quote_on_paste = "clip.AsciiTextReplaceRegex(\"^\", \"> \")\nreturn false";
    assert_eq!(copied_in("", quote_on_paste, text_clip("first\nsecond")).clip.content().text(), Some("> first\n> second"));

    let count_words = "def words(text) {\n    var n = 0\n    var inside = false\n    for (c : text) {\n        if (c == ' ' || c == '\\n' || c == '\\t') { inside = false }\n        else if (!inside) { inside = true; ++n }\n    }\n    return n\n}\nvar text = clip.GetAsciiString()\nclip.SetAsciiString(\"${text} (${words(text)} words)\")\nreturn false";
    assert_eq!(copied_in("", count_words, text_clip("to be or not")).clip.content().text(), Some("to be or not (4 words)"));
}

// ---- the chain of copy scripts ----------------------------------------------------------

#[test]
fn without_scripts_a_copy_goes_through_as_it_is() {
    let content = rich().into_content();
    let run = run_chain(&Scripts::default(), content.clone());
    assert_eq!(run, CopyRun { copy: Some(ScriptedCopy::plain(content.clone())), reports: vec![] });
    // Scripts that are not ticked, or have no text, do not run.
    let mut scripts = copy_scripts(&["return true", "   \n\t", "return true"]);
    scripts.on_copy[0].active = false;
    scripts.on_copy[2].active = false;
    scripts.on_paste.push(script("paste", "return true"));
    let run = run_chain(&scripts, content.clone());
    assert_eq!(run, CopyRun { copy: Some(ScriptedCopy::plain(content)), reports: vec![] });
}

#[test]
fn copy_scripts_run_in_list_order_each_on_what_the_one_before_left() {
    let scripts = copy_scripts(&[
        "clip.SetAsciiString(clip.GetAsciiString() + \" one\")\nreturn false",
        "clip.SetAsciiString(clip.GetAsciiString() + \" two\")\nprint(\"second\")\nreturn false",
        "clip.SetAsciiString(clip.GetAsciiString() + \" three\")\nreturn false",
    ]);
    let run = run_chain(&scripts, ClipContent::from_text("zero"));
    assert_eq!(run.copy, Some(ScriptedCopy::plain(ClipContent::from_text("zero one two three"))));
    assert_eq!(verdicts(&run.reports), vec![("s1", &Verdict::Continue), ("s2", &Verdict::Continue), ("s3", &Verdict::Continue)]);
    assert_eq!(run.reports[1].guid, "guid-s2");
    assert_eq!(run.reports[1].run.output, "second\n");
    assert!(run.reports.iter().all(|report| report.run.steps > 0));
    // The other way round gives the other result.
    let mut reversed = scripts.clone();
    reversed.on_copy.reverse();
    assert_eq!(run_chain(&reversed, ClipContent::from_text("zero")).copy.map(|copy| copy.content), Some(ClipContent::from_text("zero three two one")));
}

#[test]
fn the_first_script_to_return_true_stops_the_copy_and_the_scripts_after_it() {
    let scripts = copy_scripts(&["clip.SetAsciiString(\"changed\")\nreturn false", "return clip.GetAsciiString() == \"changed\"", "print(\"never\")\nreturn false"]);
    let run = run_chain(&scripts, ClipContent::from_text("original"));
    assert_eq!(run.copy, None);
    assert_eq!(verdicts(&run.reports), vec![("s1", &Verdict::Continue), ("s2", &Verdict::Cancel)]);
    assert_eq!(run.reports[1].run.verdict.message(), "Script returned true, cancelling");
}

#[test]
fn a_script_that_fails_never_loses_the_copy() {
    let original = rich().into_content();
    for broken in [
        "this is not a script",
        "return (",
        "clip.SetAsciiString(\"half\")\nnothing_here()",
        "clip.RemoveFormat(\"CF_UNICODETEXT\")\nclip.RemoveFormat(\"CF_TEXT\")\nvar x = 1 / 0",
        "while (true) { clip.SetAsciiString(\"again\") }",
        "def f() { f() }\nf()",
        "var s = \"x\"\nwhile (true) { s += s }",
        "throw(\"on purpose\")",
        "clip.AsciiTextMatchesRegex(\"(\")",
        "\0\u{1}\u{2}",
    ] {
        let run = run_chain(&copy_scripts(&[broken]), original.clone());
        assert_eq!(run.copy, Some(ScriptedCopy::plain(original.clone())), "{broken}");
        assert_eq!(run.reports.len(), 1);
        let Verdict::Failed { error } = &run.reports[0].run.verdict else { panic!("{broken} did not fail: {:?}", run.reports[0].run.verdict) };
        assert!(error.line >= 1 && !error.message.is_empty(), "{broken}: {error:?}");
        assert_eq!(run.reports[0].run.verdict.message(), error.to_string());
    }
    // The scripts after a failed one still run, on the clip the failed one did not change.
    let scripts = copy_scripts(&["clip.SetAsciiString(\"lost\")\nnothing_here()", "clip.SetAsciiString(clip.GetAsciiString() + \"!\")\nreturn false"]);
    let run = run_chain(&scripts, ClipContent::from_text("kept"));
    assert_eq!(run.copy, Some(ScriptedCopy::plain(ClipContent::from_text("kept!"))));
    assert!(matches!(run.reports[0].run.verdict, Verdict::Failed { .. }));
    assert_eq!(run.reports[1].run.verdict, Verdict::Continue);
}

#[test]
fn a_script_without_true_or_false_keeps_its_changes_and_the_copy() {
    let scripts = copy_scripts(&["clip.RemoveFormat(\"HTML Format\")", "clip.SetParentId(3)\nclip.SetMakeLastSticky()"]);
    let run = run_chain(&scripts, rich().into_content());
    let copy = run.copy.expect("the copy is saved");
    assert!(!copy.content.has(formats::HTML) && copy.content.has(formats::RTF));
    assert_eq!((copy.group_id, copy.sticky), (Some(3), Some(StickyRequest::Last)));
    assert_eq!(run.reports[0].run.verdict, Verdict::NotBoolean { found: "the int 1".into() });
    assert_eq!(run.reports[1].run.verdict, Verdict::NotBoolean { found: "nothing (void)".into() });
    assert!(run.reports[0].run.verdict.message().contains("End it with return false or return true"));
}

#[test]
fn what_one_script_asks_for_the_next_can_see_or_change() {
    // A group and a sticky place chosen by one script stay unless a later one chooses again.
    let scripts = copy_scripts(&["clip.SetParentId(3)\nclip.SetMakeTopSticky()\nreturn false", "return false", "clip.SetParentId(7)\nreturn false"]);
    let copy = run_chain(&scripts, ClipContent::from_text("x")).copy.expect("saved");
    assert_eq!((copy.group_id, copy.sticky), (Some(7), Some(StickyRequest::Top)));
    // The description one script changes is the one the next one matches against.
    let scripts = copy_scripts(&["clip.DescriptionReplaceRegex(\".+\", \"secret\")\nreturn false", "return clip.DescriptionMatchesRegex(\"secret\") == 1"]);
    assert_eq!(run_chain(&scripts, ClipContent::from_text("x")).copy, None);
    // As in Ditto, the description is made afresh from the text only when the last script is
    // done: until then a script sees the one the copy came with, whatever became of the text.
    let scripts = copy_scripts(&["clip.SetAsciiString(\"new text\")\nreturn false", "return clip.DescriptionMatchesRegex(\"old\") == 1"]);
    assert_eq!(run_chain(&scripts, ClipContent::from_text("old")).copy, None);
    // The description is as long as the user's setting says.
    let scripts = copy_scripts(&["return clip.DescriptionMatchesRegex(\"01234\") == 1"]);
    assert_eq!(run_copy_scripts(&scripts, ClipContent::from_text("0123456789"), &env(), 5, &tight()).copy, None);
    assert!(run_copy_scripts(&scripts, ClipContent::from_text("0123456789"), &env(), 500, &tight()).copy.is_some());
}

#[test]
fn a_copy_the_scripts_left_nothing_of_is_not_saved() {
    let scripts = copy_scripts(&["clip.RemoveFormat(\"CF_UNICODETEXT\")\nclip.RemoveFormat(\"CF_TEXT\")\nreturn false"]);
    let run = run_chain(&scripts, ClipContent::from_text("only text"));
    assert_eq!(run.copy, None);
    assert_eq!(run.reports[0].run.verdict, Verdict::Continue);
    // With another format left, that is what is saved.
    let run = run_chain(&scripts, rich().into_content());
    let copy = run.copy.expect("saved");
    assert_eq!(copy.content.text(), None);
    assert!(copy.content.has(formats::HTML) && copy.content.has(formats::PNG));
}

#[test]
fn each_run_starts_afresh() {
    // Nothing a script declares lives on to the next script or the next copy.
    let scripts = copy_scripts(&["global seen = 1\nvar mine = 2\ndef helper() { 3 }\nreturn false", "return function_exists(\"helper\")"]);
    let run = run_chain(&scripts, ClipContent::from_text("x"));
    assert_eq!(verdicts(&run.reports), vec![("s1", &Verdict::Continue), ("s2", &Verdict::Continue)]);
    let scripts = copy_scripts(&["global seen = 1\nreturn false", "seen = 2\nreturn false"]);
    let run = run_chain(&scripts, ClipContent::from_text("x"));
    assert!(matches!(&run.reports[1].run.verdict, Verdict::Failed { error } if error.message.contains("Can not find object: seen")));
    for _ in 0..3 {
        assert_eq!(run_chain(&copy_scripts(&["global count = 0\n++count\nreturn count == 1"]), ClipContent::from_text("x")).copy, None);
    }
}

// ---- a paste script ---------------------------------------------------------------------

#[test]
fn a_paste_script_changes_what_is_pasted_or_cancels_the_paste() {
    let content = rich().into_content();
    let plain = run_paste_script(&script("plain", "clip.SetAsciiString(clip.GetAsciiString())\nreturn false"), content.clone(), &ScriptEnv::for_paste(), 500, &tight());
    assert_eq!(plain.content, Some(ClipContent::from_text("Hello, World")));
    let cancelled = run_paste_script(&script("no", "return true"), content.clone(), &ScriptEnv::for_paste(), 500, &tight());
    assert_eq!(cancelled.content, None);
    assert_eq!(cancelled.report.run.verdict, Verdict::Cancel);
    // A script that fails pastes the clip as it was.
    let failed = run_paste_script(&script("broken", "clip.SetAsciiString(\"half\")\nnothing()"), content.clone(), &ScriptEnv::for_paste(), 500, &tight());
    assert_eq!(failed.content, Some(content.clone()));
    assert!(matches!(failed.report.run.verdict, Verdict::Failed { .. }));
    let endless = run_paste_script(&script("endless", "while (true) { }"), content.clone(), &ScriptEnv::for_paste(), 500, &tight());
    assert_eq!(endless.content, Some(content.clone()));
    // As in Ditto, a paste script is told of no app and no window, and a group or a sticky
    // place it asks for means nothing on a paste.
    let asks = run_paste_script(&script("asks", "print(\"[\" + clip.GetActiveApp() + \"|\" + clip.GetActiveAppTitle() + \"]\")\nprint(clip.SetParentId(3))\nclip.SetMakeTopSticky()\nreturn false"), content.clone(), &ScriptEnv::for_paste(), 500, &tight());
    assert_eq!(asks.report.run.output, "[|]\n0\n");
    assert_eq!(asks.content, Some(content.clone()));
    // A script that removes everything leaves nothing to paste; that is for the caller to see.
    let nothing = run_paste_script(&script("empty", "clip.RemoveFormat(\"CF_TEXT\")\nclip.RemoveFormat(\"CF_UNICODETEXT\")\nreturn false"), ClipContent::from_text("x"), &ScriptEnv::for_paste(), 500, &tight());
    assert_eq!(nothing.content.map(|content| content.is_empty()), Some(true));
}

// ---- the lists of scripts ---------------------------------------------------------------

#[test]
fn the_special_paste_menu_lists_the_ticked_paste_scripts_in_order() {
    let mut scripts = Scripts { on_copy: vec![script("copy", "return false")], on_paste: vec![script("b", "return false"), script("a", "return false"), script("off", "return false")] };
    scripts.on_paste[0].description = "Second letter".into();
    scripts.on_paste[2].active = false;
    let labels: Vec<String> = scripts.paste_menu().map(ScriptItem::menu_label).collect();
    assert_eq!(labels, vec!["(b) - Second letter", "a"], "Ditto's wording: (name) - description or the name alone");
    assert_eq!(scripts.paste_script("guid-a").map(|item| item.name.as_str()), Some("a"));
    assert_eq!(scripts.paste_script("guid-off"), None, "a script that is not ticked is not run");
    assert_eq!(scripts.paste_script("guid-copy"), None, "a copy script is not a paste script");
    assert_eq!(scripts.paste_script(""), None);
    // A paste script may be empty text: it is still listed, and running it changes nothing.
    assert_eq!(script("only a name", "").menu_label(), "only a name");
    assert_eq!(ScriptItem { description: "   ".into(), ..script("n", "") }.menu_label(), "n");
    assert_eq!(script("  ", "").menu_label(), "Script without a name");
    assert_eq!(ScriptItem { description: "What it does".into(), ..script("", "") }.menu_label(), "(Script without a name) - What it does");
}

#[test]
fn the_lists_are_tidied_when_settings_are_loaded() {
    let mut scripts = Scripts::default();
    scripts.normalize();
    assert_eq!(scripts, Scripts::default());

    let mut scripts = Scripts { on_copy: vec![script("a", "1"), script("a", "2"), ScriptItem::default()], on_paste: vec![script("a", "3"), ScriptItem { guid: "  ".into(), version: String::new(), ..ScriptItem::default() }] };
    scripts.normalize();
    let guids: Vec<&str> = scripts.on_copy.iter().chain(&scripts.on_paste).map(|item| item.guid.as_str()).collect();
    assert_eq!(guids[0], "guid-a", "an identity that is fine is kept");
    let distinct: std::collections::HashSet<&str> = guids.iter().copied().collect();
    assert_eq!(distinct.len(), 5, "every script has an identity of its own: {guids:?}");
    assert!(guids.iter().all(|guid| !guid.trim().is_empty()));
    assert_eq!(scripts.on_paste[1].version, "1.0.0.0");
    // Tidying again changes nothing.
    let once = scripts.clone();
    scripts.normalize();
    assert_eq!(scripts, once);

    // No more scripts than Ditto's menu has room for.
    let mut many = Scripts { on_copy: (0..250).map(|index| script(&format!("c{index}"), "return false")).collect(), on_paste: (0..250).map(|index| script(&format!("p{index}"), "return false")).collect() };
    many.normalize();
    assert_eq!((many.on_copy.len(), many.on_paste.len()), (MAX_SCRIPTS, MAX_SCRIPTS));
    assert_eq!(many.on_copy[99].name, "c99");
}

#[test]
fn a_new_identity_looks_like_a_guid_and_is_new_every_time() {
    let guids: Vec<String> = (0..200).map(|_| new_guid()).collect();
    let distinct: std::collections::HashSet<&String> = guids.iter().collect();
    assert_eq!(distinct.len(), guids.len());
    for guid in &guids {
        let parts: Vec<&str> = guid.split('-').collect();
        assert_eq!(parts.iter().map(|part| part.len()).collect::<Vec<_>>(), vec![8, 4, 4, 4, 12], "{guid}");
        assert!(guid.chars().all(|c| c == '-' || c.is_ascii_hexdigit()), "{guid}");
    }
}

#[test]
fn scripts_are_kept_as_json_with_dittos_fields() {
    let scripts = Scripts { on_copy: vec![ScriptItem { description: "What it does".into(), ..script("One", "return false") }], on_paste: vec![] };
    let json = serde_json::to_value(&scripts).unwrap();
    assert_eq!(
        json,
        serde_json::json!({
            "on_copy": [{ "active": true, "name": "One", "description": "What it does", "script": "return false", "guid": "guid-One", "version": "1.0.0.0" }],
            "on_paste": [],
        })
    );
    assert_eq!(serde_json::from_value::<Scripts>(json).unwrap(), scripts);
    // Fields that are missing take Ditto's defaults: not active, version 1.0.0.0.
    let partial: Scripts = serde_json::from_str(r#"{ "on_paste": [{ "name": "Only a name" }] }"#).unwrap();
    assert_eq!(partial.on_copy, vec![]);
    assert_eq!(partial.on_paste, vec![ScriptItem { name: "Only a name".into(), ..ScriptItem::default() }]);
    assert!(!partial.on_paste[0].active);
    assert_eq!(partial.on_paste[0].version, "1.0.0.0");
    assert_eq!(serde_json::from_str::<Scripts>("{}").unwrap(), Scripts::default());
    // Fields of a later version are skipped over.
    let later: Scripts = serde_json::from_str(r#"{ "on_copy": [{ "name": "n", "colour": "red" }], "on_cut": [] }"#).unwrap();
    assert_eq!(later.on_copy[0].name, "n");
}

#[test]
fn the_settings_file_keeps_the_scripts() {
    use crate::settings::Settings;
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("settings.json");
    assert_eq!(Settings::default().scripts, Scripts::default());
    // A file written before there were scripts loads as it always did.
    std::fs::write(&path, r#"{"max_entries": 7, "theme": "dark"}"#).unwrap();
    let old = Settings::load(&path);
    assert_eq!((old.max_entries, &old.scripts), (7, &Scripts::default()));
    // Scripts are saved with the other settings and come back as they were.
    let mut settings = Settings::default();
    settings.scripts.on_copy.push(ScriptItem { description: "Tidy text".into(), ..script("Trim", "clip.SetAsciiString(clip.GetAsciiString().trim())\nreturn false") });
    settings.scripts.on_paste.push(ScriptItem { active: false, ..script("Stamp", "return false") });
    settings.save(&path).unwrap();
    assert_eq!(Settings::load(&path), settings);
    // A script that arrives without an identity is given one when the settings are tidied.
    settings.scripts.on_paste.push(ScriptItem { name: "No identity yet".into(), ..ScriptItem::default() });
    settings.normalize();
    assert_eq!(settings.scripts.on_paste[1].guid.len(), 36);
    settings.save(&path).unwrap();
    assert_eq!(Settings::load(&path).scripts, settings.scripts);
    // A file with scripts and nothing else is read too.
    std::fs::write(&path, r#"{"scripts": {"on_copy": [{"active": true, "name": "A", "script": "return false"}]}}"#).unwrap();
    let only = Settings::load(&path);
    assert_eq!(only.scripts.copy_scripts().map(|item| item.name.as_str()).collect::<Vec<_>>(), vec!["A"]);
    assert_eq!(only.max_entries, Settings::default().max_entries);
}

#[test]
fn what_a_run_reports_is_what_the_interface_is_sent() {
    let report = RunReport { guid: "g".into(), name: "n".into(), run: ScriptRun { verdict: Verdict::Continue, output: "out\n".into(), steps: 7, millis: 1 } };
    assert_eq!(serde_json::to_value(&report).unwrap(), serde_json::json!({ "guid": "g", "name": "n", "result": "continue", "output": "out\n", "steps": 7, "millis": 1 }));
    let cancel = ScriptRun { verdict: Verdict::Cancel, output: String::new(), steps: 1, millis: 0 };
    assert_eq!(serde_json::to_value(&cancel).unwrap()["result"], "cancel");
    let other = ScriptRun { verdict: Verdict::NotBoolean { found: "the int 1".into() }, output: String::new(), steps: 1, millis: 0 };
    assert_eq!(serde_json::to_value(&other).unwrap(), serde_json::json!({ "result": "not_boolean", "found": "the int 1", "output": "", "steps": 1, "millis": 0 }));
    let error = ScriptError { kind: ErrorKind::Syntax, message: "Expected a value".into(), line: 3, column: 9 };
    let failed = ScriptRun { verdict: Verdict::Failed { error }, output: String::new(), steps: 0, millis: 0 };
    assert_eq!(
        serde_json::to_value(&failed).unwrap(),
        serde_json::json!({ "result": "failed", "error": { "kind": "syntax", "message": "Expected a value", "line": 3, "column": 9 }, "output": "", "steps": 0, "millis": 0 })
    );
    assert_eq!(serde_json::to_value(StickyRequest::ReplaceTop).unwrap(), "replace_top");
    // The reference travels the same way.
    let reference = serde_json::to_value(reference()).unwrap();
    for part in ["clip", "formats", "language", "text", "containers", "regex", "examples"] {
        assert!(reference[part].as_array().is_some_and(|list| !list.is_empty()), "{part}");
    }
    assert_eq!(reference["clip"][0], serde_json::json!({ "call": "clip.GetAsciiString()", "does": "The text of the clip. It is \"\" when the clip has none." }));
    assert_eq!(reference["examples"][5]["paste"], true);
    assert_eq!(reference["limits"], serde_json::json!({ "max_steps": 5_000_000, "max_millis": 1000, "max_call_depth": 100, "max_memory_bytes": 67_108_864, "max_output_bytes": 65_536 }));
}

// ---- trying a script out ----------------------------------------------------------------

#[test]
fn the_test_area_runs_a_script_on_a_sample_clip() {
    let sample = TestSample { input: "  Hello  ".into(), app: "Chrome.exe".into(), title: "A Page".into(), ..TestSample::default() };
    let report = test_script("clip.SetAsciiString(clip.GetAsciiString().trim() + \" from \" + clip.GetActiveApp() + \" (\" + clip.GetActiveAppTitle() + \")\")\nprint(\"done\")\nreturn false", &sample, &tight());
    assert_eq!(report.run.verdict, Verdict::Continue);
    assert_eq!(report.text.as_deref(), Some("Hello from chrome.exe (A Page)"), "the app is in lower case, as on a real copy");
    assert_eq!(report.run.output, "done\n");
    assert_eq!(report.formats_before, vec!["CF_UNICODETEXT", "CF_TEXT"]);
    assert_eq!(report.formats, vec!["CF_TEXT"]);
    assert_eq!((report.group_id, report.sticky), (None, None));

    // The sample can have the other formats, and groups to file it in.
    let sample = TestSample { input: "<b>x</b> & y".into(), html: true, rtf: true, image: true, files: true, group_ids: vec![12], ..TestSample::default() };
    assert_eq!(sample.clip().format_names(), vec!["CF_UNICODETEXT", "CF_TEXT", "HTML Format", "Rich Text Format", "CF_DIB", "CF_HDROP"]);
    assert_eq!(sample.clip().content().html(), Some("<p>&lt;b&gt;x&lt;/b&gt; &amp; y</p>"));
    assert_eq!(sample.clip().content().files().len(), 2);
    let report = test_script("clip.RemoveFormat(\"HTML Format\")\nclip.SetParentId(12)\nclip.SetReplaceTopSticky()\nreturn clip.GetClipSize(\"CF_DIB\") == 40 + 4 * 64 * 48", &sample, &tight());
    assert_eq!(report.run.verdict, Verdict::Cancel);
    assert_eq!(report.formats, vec!["CF_UNICODETEXT", "CF_TEXT", "Rich Text Format", "CF_DIB", "CF_HDROP"]);
    assert_eq!((report.group_id, report.sticky), (Some(12), Some(StickyRequest::ReplaceTop)));
    assert_eq!(report.text.as_deref(), Some("<b>x</b> & y"));

    // As a paste script: no app, no title, no groups.
    let sample = TestSample { input: "x".into(), app: "chrome.exe".into(), title: "t".into(), paste: true, group_ids: vec![12], ..TestSample::default() };
    let report = test_script("print(\"[\" + clip.GetActiveApp() + clip.GetActiveAppTitle() + \"]\")\nprint(clip.SetParentId(12))\nreturn false", &sample, &tight());
    assert_eq!((report.run.output.as_str(), report.group_id), ("[]\n0\n", None));

    // An error comes back with its place, and the sample as it was.
    let report = test_script("clip.SetAsciiString(\"changed\")\nvar x = ", &TestSample { input: "kept".into(), ..TestSample::default() }, &tight());
    let Verdict::Failed { error } = &report.run.verdict else { panic!("it must fail") };
    assert_eq!((error.kind, error.line), (ErrorKind::Syntax, 2));
    assert_eq!(report.text.as_deref(), Some("kept"));
    let report = test_script("while (true) { }", &TestSample::default(), &tight());
    assert!(matches!(&report.run.verdict, Verdict::Failed { error } if error.kind == ErrorKind::Limit));

    // As in Ditto's dialog, the sample input is the description too.
    let report = test_script("return clip.DescriptionMatchesRegex(\"sample input\") == 1", &TestSample { input: "sample input".into(), ..TestSample::default() }, &tight());
    assert_eq!(report.run.verdict, Verdict::Cancel);
    // A sample without any text is a clip of the other formats alone.
    let sample = TestSample { image: true, ..TestSample::default() };
    let report = test_script("return clip.GetAsciiString().empty()", &sample, &tight());
    assert_eq!((report.run.verdict, report.text), (Verdict::Cancel, None));
    assert_eq!(report.formats, vec!["CF_DIB"]);
    // What the interface sends is read with every field optional.
    let sample: TestSample = serde_json::from_str(r#"{ "input": "x", "image": true }"#).unwrap();
    assert_eq!(sample, TestSample { input: "x".into(), image: true, ..TestSample::default() });
    let json = serde_json::to_value(test_script("return false", &sample, &tight())).unwrap();
    assert_eq!(json["result"], "continue");
    assert_eq!(json["text"], "x");
    assert_eq!(json["formats"], serde_json::json!(["CF_UNICODETEXT", "CF_TEXT", "CF_DIB"]));
    assert_eq!(json["sticky"], serde_json::Value::Null);
}

// ---- saving what the scripts made -------------------------------------------------------

#[cfg(feature = "store")]
mod saving {
    use super::*;
    use crate::store::{AddOptions, AddOutcome, DuplicatePolicy, ListQuery, ListScope, Store};

    fn store() -> Store {
        Store::open_in_memory().expect("an in-memory store")
    }

    /// What a list shows, top first.
    fn list(store: &Store, scope: ListScope) -> Vec<String> {
        store.list(&ListQuery { scope, include_grouped: false, search: None, offset: 0, limit: 100 }).expect("the list").items.into_iter().map(|item| item.description).collect()
    }

    /// The whole path of a copy: the scripts, then the store.
    fn copy(store: &mut Store, scripts: &Scripts, text: &str) -> (Option<AddOutcome>, Vec<RunReport>) {
        let groups: Vec<i64> = store.groups().expect("the groups").into_iter().map(|group| group.id).collect();
        let env = ScriptEnv::for_copy(Some("Chrome.exe"), Some("A Page"), groups);
        let run = run_copy_scripts(scripts, ClipContent::from_text(text).with(formats::HTML, format!("<p>{text}</p>").into_bytes()), &env, 500, &tight());
        let saved = run.copy.map(|copy| copy.save(store, &AddOptions { source_app: Some("Chrome.exe".into()), ..AddOptions::default() }).expect("the copy is saved"));
        (saved, run.reports)
    }

    #[test]
    fn a_copy_no_script_touches_is_saved_as_ever() {
        let mut store = store();
        let (saved, reports) = copy(&mut store, &Scripts::default(), "first");
        assert!(matches!(saved, Some(AddOutcome::Inserted(_))) && reports.is_empty());
        let (again, _) = copy(&mut store, &Scripts::default(), "first");
        assert_eq!(again.map(AddOutcome::id), saved.map(AddOutcome::id), "the same copy again is the same clip");
        assert!(matches!(again, Some(AddOutcome::Duplicate(_))));
        assert_eq!(list(&store, ListScope::Main), vec!["first"]);
        let clip = store.content(saved.unwrap().id()).unwrap();
        assert_eq!((clip.text(), clip.html()), (Some("first"), Some("<p>first</p>")));
        assert_eq!(store.summary(saved.unwrap().id()).unwrap().source_app.as_deref(), Some("Chrome.exe"));
    }

    #[test]
    fn a_copy_a_script_cancels_never_reaches_the_store() {
        let mut store = store();
        let scripts = copy_scripts(&["return clip.GetActiveApp() == \"chrome.exe\""]);
        let (saved, reports) = copy(&mut store, &scripts, "secret");
        assert_eq!(saved, None);
        assert_eq!(reports[0].run.verdict, Verdict::Cancel);
        assert_eq!(store.count().unwrap(), 0);
    }

    #[test]
    fn what_the_scripts_changed_is_what_is_saved() {
        let mut store = store();
        let scripts = copy_scripts(&[example("Keep only the plain text of copies from a browser"), "clip.SetAsciiString(clip.GetAsciiString().trim())\nreturn false"]);
        let (saved, reports) = copy(&mut store, &scripts, "  spaced out  ");
        assert_eq!(reports.len(), 2);
        let clip = store.content(saved.unwrap().id()).unwrap();
        assert_eq!(clip, ClipContent::from_text("spaced out"));
        assert_eq!(list(&store, ListScope::Main), vec!["spaced out"], "the description is made from the text the scripts left");
    }

    #[test]
    fn a_script_that_fails_or_never_ends_still_lets_the_copy_be_saved() {
        let mut store = store();
        let scripts = copy_scripts(&["clip.SetAsciiString(\"half\")\nnothing()", "while (true) { }", "var x = "]);
        let (saved, reports) = copy(&mut store, &scripts, "kept whole");
        assert_eq!(reports.len(), 3);
        assert!(reports.iter().all(|report| matches!(report.run.verdict, Verdict::Failed { .. })));
        let clip = store.content(saved.expect("saved").id()).unwrap();
        assert_eq!((clip.text(), clip.html()), (Some("kept whole"), Some("<p>kept whole</p>")));
    }

    #[test]
    fn set_parent_id_saves_the_copy_in_that_group() {
        let mut store = store();
        let links = store.create_group("Links", None).unwrap();
        let scripts = copy_scripts(&[&format!("if (clip.AsciiTextMatchesRegex(\"https?://.*\") == 1) {{ clip.SetParentId({links}) }}\nreturn false")]);
        copy(&mut store, &scripts, "plain words");
        let (saved, _) = copy(&mut store, &scripts, "https://example.com");
        assert_eq!(list(&store, ListScope::Group(links)), vec!["https://example.com"]);
        assert_eq!(list(&store, ListScope::Main), vec!["plain words"], "a clip in a group is not in the main list");
        assert_eq!(store.summary(saved.unwrap().id()).unwrap().group_id, Some(links));
        // A group that is not there: SetParentId answers 0 and the copy goes to the main list.
        let nowhere = copy_scripts(&["print(clip.SetParentId(424242))\nreturn false"]);
        let (saved, reports) = copy(&mut store, &nowhere, "nowhere to go");
        assert_eq!(reports[0].run.output, "0\n");
        assert_eq!(store.summary(saved.unwrap().id()).unwrap().group_id, None);
        // As in Ditto, a copy that goes into a group is saved again, not looked up.
        copy(&mut store, &scripts, "https://other.example");
        copy(&mut store, &scripts, "https://example.com");
        assert_eq!(list(&store, ListScope::Group(links)), vec!["https://example.com", "https://other.example", "https://example.com"]);
    }

    #[test]
    fn a_group_that_went_away_does_not_take_the_copy_with_it() {
        let mut store = store();
        // The script saw the group; it was deleted before the copy was saved.
        let copy = ScriptedCopy { content: ClipContent::from_text("orphan"), group_id: Some(999), sticky: Some(StickyRequest::Top) };
        let saved = copy.save(&mut store, &AddOptions::default()).expect("saved all the same");
        let summary = store.summary(saved.id()).unwrap();
        assert_eq!((summary.group_id, summary.sticky), (None, true));
        assert_eq!(list(&store, ListScope::Main), vec!["orphan"]);
        assert_eq!(store.stats().unwrap().total_copies, 1, "the copy is counted once");
    }

    #[test]
    fn the_sticky_requests_place_the_new_clip() {
        let mut store = store();
        for text in ["one", "two"] {
            copy(&mut store, &Scripts::default(), text);
        }
        let top = copy_scripts(&["if (clip.GetAsciiString() == \"top\") { clip.SetMakeTopSticky() }\nreturn false"]);
        let (saved, _) = copy(&mut store, &top, "top");
        assert!(store.summary(saved.unwrap().id()).unwrap().sticky);
        copy(&mut store, &top, "three");
        assert_eq!(list(&store, ListScope::Main), vec!["top", "three", "two", "one"], "a sticky clip stays above later copies");

        let last = copy_scripts(&["clip.SetMakeLastSticky()\nreturn false"]);
        copy(&mut store, &last, "last");
        copy(&mut store, &Scripts::default(), "four");
        assert_eq!(list(&store, ListScope::Main), vec!["top", "last", "four", "three", "two", "one"], "the last sticky clip is below the other sticky ones");

        let replace = copy_scripts(&["clip.SetReplaceTopSticky()\nreturn false"]);
        let (replaced, _) = copy(&mut store, &replace, "new top");
        let names = list(&store, ListScope::Main);
        assert_eq!(names[0], "new top");
        assert!(store.summary(replaced.unwrap().id()).unwrap().sticky);
        let old_top = store.list(&ListQuery { scope: ListScope::Main, include_grouped: false, search: None, offset: 0, limit: 100 }).unwrap().items.into_iter().find(|item| item.description == "top").unwrap();
        assert!(!old_top.sticky, "the clip that was on top is no longer sticky");

        // As in Ditto, a copy that is found among the saved clips is not made sticky.
        let (again, _) = copy(&mut store, &top, "one");
        assert!(matches!(again, Some(AddOutcome::Duplicate(_))));
        assert!(!store.summary(again.unwrap().id()).unwrap().sticky);
    }

    #[test]
    fn sticky_in_a_group_is_sticky_in_that_groups_list() {
        let mut store = store();
        let group = store.create_group("Notes", None).unwrap();
        let filed = copy_scripts(&[&format!("clip.SetParentId({group})\nif (clip.GetAsciiString() == \"pinned\") {{ clip.SetMakeTopSticky() }}\nreturn false")]);
        copy(&mut store, &filed, "a");
        let (pinned, _) = copy(&mut store, &filed, "pinned");
        copy(&mut store, &filed, "b");
        assert_eq!(list(&store, ListScope::Group(group)), vec!["pinned", "b", "a"]);
        let summary = store.summary(pinned.unwrap().id()).unwrap();
        assert!(summary.group_sticky && !summary.sticky);
    }

    #[test]
    fn the_users_choice_about_duplicates_still_holds_for_the_main_list() {
        let mut store = store();
        let allow = AddOptions { duplicates: DuplicatePolicy::Allow, ..AddOptions::default() };
        for text in ["a", "b", "a"] {
            ScriptedCopy::plain(ClipContent::from_text(text)).save(&mut store, &allow).unwrap();
        }
        assert_eq!(list(&store, ListScope::Main), vec!["a", "b", "a"]);
        let mut store = self::store();
        for text in ["a", "b", "a"] {
            ScriptedCopy::plain(ClipContent::from_text(text)).save(&mut store, &AddOptions::default()).unwrap();
        }
        assert_eq!(list(&store, ListScope::Main), vec!["a", "b"]);
    }
}
