//! The short reference the Options page shows beside the script editor. It is kept here,
//! next to what it describes, and its examples are run by the tests.

use serde::Serialize;

use crate::i18n::mark;

/// How something is written, and what it does.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct Entry {
    pub call: &'static str,
    pub does: &'static str,
}

/// A script to start from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct Example {
    pub title: &'static str,
    /// Whether it is meant as a paste script.
    pub paste: bool,
    pub script: &'static str,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Reference {
    /// Ditto's functions.
    pub clip: Vec<Entry>,
    /// The names `FormatExists`, `RemoveFormat`, `GetClipSize` and `GetClipMD5` take.
    pub formats: Vec<Entry>,
    pub language: Vec<Entry>,
    pub text: Vec<Entry>,
    pub containers: Vec<Entry>,
    /// What the patterns of the regular expression functions may hold.
    pub regex: Vec<Entry>,
    /// What stops a script that runs away.
    pub limits: super::Limits,
    pub examples: Vec<Example>,
}

const fn entry(call: &'static str, does: &'static str) -> Entry {
    Entry { call, does }
}

const CLIP: [Entry; 17] = [
    entry("clip.GetAsciiString()", mark("The text of the clip. It is \"\" when the clip has none.")),
    entry("clip.SetAsciiString(\"text\")", mark("Makes the clip this text and nothing else: every other format is removed.")),
    entry("clip.AsciiTextMatchesRegex(\"regex\")", mark("1 when the whole text matches the regular expression, otherwise 0. Use .* at either end to look for a part.")),
    entry(
        "clip.AsciiTextReplaceRegex(\"regex\", \"with\")",
        mark("Replaces every match in the text. $1 to $99 stand for the groups in brackets, $& for the whole match. If anything changed, the clip becomes the new text alone."),
    ),
    entry("clip.GetActiveApp()", mark("The app the copy was made in, in lower case: chrome.exe, safari, firefox. Empty in a paste script.")),
    entry("clip.GetActiveAppTitle()", mark("The title of that app's window, where the system lets Ditto-RS read it. Empty in a paste script.")),
    entry("clip.FormatExists(\"format\")", mark("1 when the clip has the format, otherwise 0.")),
    entry("clip.RemoveFormat(\"format\")", mark("Removes the format from the clip. 1 when it was there.")),
    entry("clip.GetClipSize(\"format\")", mark("The size of the format in bytes, 0 when the clip does not have it.")),
    entry("clip.GetClipMD5(\"format\")", mark("The MD5 of the format's bytes as 32 capital hexadecimal digits, \"\" when the clip does not have it.")),
    entry("clip.SetParentId(number)", mark("In a copy script: files the clip in the group with this number. 1 when there is such a group.")),
    entry("clip.SetMakeTopSticky()", mark("In a copy script: saves the clip as the top sticky clip.")),
    entry("clip.SetMakeLastSticky()", mark("In a copy script: saves the clip as the last sticky clip.")),
    entry("clip.SetReplaceTopSticky()", mark("In a copy script: saves the clip in place of the top sticky clip.")),
    entry("clip.DescriptionMatchesRegex(\"regex\")", mark("1 when the whole description (the text shown in the list) matches, otherwise 0.")),
    entry(
        "clip.DescriptionReplaceRegex(\"regex\", \"with\")",
        mark("Changes the description for the scripts that follow. As in Ditto it is not saved: the description is made afresh from the clip."),
    ),
    entry(
        "FormatCurrentTime(\"%Y-%m-%d %H:%M\")",
        mark("The time now. %Y year, %m month, %d day, %H hour, %M minute, %S second, %A weekday, %B month name (both in English), %p AM or PM; %#d drops the leading zero."),
    ),
];

const FORMATS: [Entry; 7] = [
    entry("\"CF_UNICODETEXT\"", mark("The text.")),
    entry("\"CF_TEXT\"", mark("The text again, as Windows also keeps it. The text goes when both are removed.")),
    entry("\"HTML Format\"", mark("The text with its web formatting.")),
    entry("\"Rich Text Format\"", mark("The text with its word processor formatting.")),
    entry("\"CF_DIB\"", mark("A picture. Its size is that of the uncompressed picture, as in Ditto.")),
    entry("\"PNG\"", mark("The same picture, as the PNG file Ditto-RS keeps.")),
    entry("\"CF_HDROP\"", mark("A list of copied files.")),
];

const LANGUAGE: [Entry; 14] = [
    entry("return true", mark("Cancels the copy or the paste. A script must end with return true or return false.")),
    entry("var x = 5", mark("A variable (auto means the same). It keeps the type of its first value: x = 2.7 leaves 2, x = \"a\" is an error.")),
    entry("if (a == b) { } else if (c) { } else { }", mark("The braces are needed and the condition must be true or false, not a number.")),
    entry("clip.FormatExists(\"PNG\") == 1", mark("Ditto's functions answer 1 or 0, so compare them with a number.")),
    entry("&&  ||  !  ==  !=  <  <=  >  >=", mark("Logic and comparison.")),
    entry("+  -  *  /  %", mark("Arithmetic. Whole numbers stay whole: 7 / 2 is 3, 7 / 2.0 is 3.5.")),
    entry("\"text\" + \"more\"", mark("Joins text. A number is joined with to_string(n).")),
    entry("\"Size: ${n * 2}\"", mark("Text with a value in it. Write \\$ for a dollar, \\\\ for a backslash.")),
    entry("while (x < 10) { ++x }", mark("A loop. There is ++x and --x, but no x++.")),
    entry("for (var i = 0; i < 10; ++i) { }", mark("A counting loop; break leaves it, continue goes to the next round.")),
    entry("for (item : list) { }", mark("Goes through a Vector, the characters of a string or the entries of a Map.")),
    entry("def name(a, b) { return a + b }", mark("A function. It does not see clip or the variables outside it: hand them over as parameters.")),
    entry("var double_it = fun(x) { x * 2 }", mark("A function as a value.")),
    entry("// comment    /* comment */", mark("Notes for the reader.")),
];

const TEXT: [Entry; 10] = [
    entry("s.size()", mark("The number of characters. s.empty() is true for \"\".")),
    entry("s.find(\"x\")", mark("Where x first is, counted from 0. It is -1 when x is not there. s.rfind(\"x\") finds the last one.")),
    entry("s.substr(start, length)", mark("A part of the text.")),
    entry("s.replace(\"from\", \"to\")", mark("The text with every from replaced. It does not change s.")),
    entry("s.trim()", mark("The text without spaces, tabs and line breaks at its ends; ltrim() and rtrim() do one end.")),
    entry("s[0]", mark("One character, written 'a' on its own.")),
    entry("to_string(n)", mark("A number as text.")),
    entry("to_int(s)   to_double(s)", mark("Text as a number; 0 when it does not start with one.")),
    entry("int(x)   double(x)", mark("A number as a whole number or as one with decimals.")),
    entry("print(x)", mark("Writes x to the output shown under Test. It goes nowhere else.")),
];

const CONTAINERS: [Entry; 7] = [
    entry("var v = [1, 2, 3]", mark("A Vector. v[0] is its first element, v.size() its length.")),
    entry("v.push_back(x)", mark("Adds to the end; v.pop_back() removes the last.")),
    entry("var m = [\"key\": 1]", mark("A Map from text to values. m[\"key\"] reads or adds an entry, m.count(\"key\") is 1 when it is there.")),
    entry("for_each(v, fun(x) { })", mark("Calls the function with each element.")),
    entry("map(v, f)   filter(v, f)", mark("A new Vector of every f(x). A new Vector of the elements f says true for.")),
    entry("join(v, \", \")", mark("The elements as one text.")),
    entry("[1..5]", mark("The Vector 1, 2, 3, 4, 5.")),
];

const REGEX: [Entry; 7] = [
    entry(".", mark("Any character but a line break. [\\s\\S] is any character at all.")),
    entry("^  $", mark("The start and the end of the text and of every line in it.")),
    entry("\\d  \\w  \\s", mark("A digit, a letter or digit or _, a space or line break. In a script the backslash is written twice: \"\\\\d+\".")),
    entry("[abc]  [^abc]  [a-z]", mark("One of these characters, none of them, one from a to z.")),
    entry("*  +  ?  {2,5}", mark("None or more, one or more, one or none, two to five of what stands before.")),
    entry("(a|b)", mark("a or b. The brackets also make a group: $1 in the replacement is what the first group matched.")),
    entry("\\1  (?=  (?!", mark("Not available: a pattern cannot refer back to a group or look ahead.")),
];

const EXAMPLES: [Example; 6] = [
    Example {
        title: mark("Do not save copies made in one app"),
        paste: false,
        script: "// Scripts are given the name of the app in lower case.\nif (clip.GetActiveApp() == \"keepassxc\") {\n    return true\n}\nreturn false",
    },
    Example {
        title: mark("Strip tracking parameters from a link"),
        paste: false,
        script: "// utm_source, utm_medium and the like, wherever they stand in the address.\nif (clip.AsciiTextMatchesRegex(\"https?://\\\\S+\") == 1) {\n    clip.AsciiTextReplaceRegex(\"([?&])(utm_[^&#]*&?)+\", \"$1\")\n    clip.AsciiTextReplaceRegex(\"[?&]+(#|\\$)\", \"$1\")\n}\nreturn false",
    },
    Example {
        title: mark("Trim spaces and line breaks from text"),
        paste: false,
        script: "var text = clip.GetAsciiString()\nvar trimmed = text.trim()\nif (trimmed != text) {\n    clip.SetAsciiString(trimmed)\n}\nreturn false",
    },
    Example {
        title: mark("Keep only the plain text of copies from a browser"),
        paste: false,
        script: "// find gives -1 when the name does not contain the word.\nvar app = clip.GetActiveApp()\nif (app.find(\"chrome\") != -1 || app.find(\"firefox\") != -1 || app.find(\"safari\") != -1) {\n    clip.RemoveFormat(\"HTML Format\")\n    clip.RemoveFormat(\"Rich Text Format\")\n}\nreturn false",
    },
    Example {
        title: mark("Do not save very large pictures"),
        paste: false,
        script: "// More than 20 million bytes as an uncompressed picture.\nreturn clip.GetClipSize(\"CF_DIB\") > 20000000",
    },
    Example {
        title: mark("Paste with the time added"),
        paste: true,
        script: "clip.SetAsciiString(clip.GetAsciiString() + \" \" + FormatCurrentTime(\"%Y-%m-%d %H:%M\"))\nreturn false",
    },
];

/// What the script editor's reference shows.
pub fn reference() -> Reference {
    Reference {
        clip: CLIP.to_vec(),
        formats: FORMATS.to_vec(),
        language: LANGUAGE.to_vec(),
        text: TEXT.to_vec(),
        containers: CONTAINERS.to_vec(),
        regex: REGEX.to_vec(),
        limits: super::Limits::default(),
        examples: EXAMPLES.to_vec(),
    }
}
