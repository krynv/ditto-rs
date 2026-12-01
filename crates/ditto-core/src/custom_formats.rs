//! Custom clipboard formats: what a copy is saved with besides the text, HTML, RTF, pictures
//! and file lists of the tick boxes (Ditto: Options → Supported Types, `COptionsTypes` and
//! `CAddType`).
//!
//! Ditto keeps one list of the formats it saves, in its table `Types`. The list starts with
//! seven (`CCP_MainApp::LoadTypesFromDB`), which the tick boxes stand for here, and the user
//! can add any other: one that is on the clipboard now, one of the usual ones, or one by its
//! name. What is added is this module's: [`CustomFormats`], a part of the settings.
//!
//! A custom format is kept the way Ditto keeps it: in the table of the clips' data under its
//! name (`clip_data.format`, Ditto's `Data.strClipBoardFormat`), with the bytes the clipboard
//! had for it, untouched. From then on it is a format of the clip like any other. As in Ditto
//! the list decides only what is saved: what a clip has is pasted and sent whatever the list
//! says by then, and what comes with a clip from another computer or from a Ditto database is
//! kept although the list does not name it.
//!
//! # Names
//!
//! | System  | A format is named by                                                 |
//! |---------|----------------------------------------------------------------------|
//! | Windows | the name it was registered with, or `CF_...` for one of Windows' own |
//! | macOS   | its uniform type identifier (`com.adobe.pdf`)                        |
//! | Linux   | its MIME type (`image/svg+xml`), under X11 and Wayland alike         |
//!
//! Some names are refused whatever the system: the marks that keep a copy out of clipboard
//! programs ([`Refusal::Mark`]), because a copy that carries one is not saved at all, and
//! what cannot mean anything once the copy is gone ([`Refusal::Handle`]).
//!
//! Nothing here touches a clipboard: that is `ditto_platform::custom_formats`.

use std::fmt;

use serde::{Deserialize, Serialize};

use crate::i18n::{Translator, mark};
use crate::model::{ClipContent, ClipFormat, formats};
use crate::net::wire;

/// The most formats the list can hold and a clip can have of them. A clip may travel with 32
/// formats in all (`net::session::Limits`, also in the versions before this one), and the tick
/// boxes account for up to six of those.
pub const MAX_FORMATS: usize = 24;
/// The longest name, in bytes of UTF-8: what fits into Ditto's network record. (Windows allows
/// 255 characters. Ditto's own field for a name takes 50, too few for many a MIME type.)
pub const MAX_NAME_BYTES: usize = wire::layout::DESCRIPTION_LEN - 1;
/// The most one format of a clip can hold.
pub const MAX_FORMAT_BYTES: usize = 64 << 20;
/// The most all custom formats of a clip can hold together.
pub const MAX_TOTAL_BYTES: usize = 128 << 20;
/// Under X11 the clipboard library hands a format over in a single request, and the X server
/// takes none larger than 16 MiB.
pub const MAX_LINUX_FORMAT_BYTES: usize = 15 << 20;
/// How many formats a list to choose from can show. No program offers nearly as many.
pub const MAX_CHOICES: usize = 200;

// ---- the systems ------------------------------------------------------------------------------

/// Which system's clipboard a name is meant for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum System {
    Windows,
    MacOs,
    Linux,
}

/// The formats Windows defines itself, by the names Ditto stores for them, with their numbers
/// (Ditto: `GetFormatID` and `GetFormatName`, "Do not change these these are stored in the
/// database").
pub const WINDOWS_FORMATS: [(&str, u32); 22] = [
    ("CF_TEXT", 1),
    ("CF_BITMAP", 2),
    ("CF_METAFILEPICT", 3),
    ("CF_SYLK", 4),
    ("CF_DIF", 5),
    ("CF_TIFF", 6),
    ("CF_OEMTEXT", 7),
    ("CF_DIB", 8),
    ("CF_PALETTE", 9),
    ("CF_PENDATA", 10),
    ("CF_RIFF", 11),
    ("CF_WAVE", 12),
    ("CF_UNICODETEXT", 13),
    ("CF_ENHMETAFILE", 14),
    ("CF_HDROP", 15),
    ("CF_LOCALE", 16),
    ("CF_DIBV5", 17),
    ("CF_OWNERDISPLAY", 0x80),
    ("CF_DSPTEXT", 0x81),
    ("CF_DSPBITMAP", 0x82),
    ("CF_DSPMETAFILEPICT", 0x83),
    ("CF_DSPENHMETAFILE", 0x8e),
];

/// The number of one of Windows' own formats (Ditto: `GetFormatID`, which compares exactly).
pub fn windows_format_id(name: &str) -> Option<u32> {
    WINDOWS_FORMATS.iter().find(|(known, _)| *known == name).map(|(_, id)| *id)
}

/// The name of one of Windows' own formats (Ditto: `GetFormatName`).
pub fn windows_format_name(id: u32) -> Option<&'static str> {
    WINDOWS_FORMATS.iter().find(|(_, known)| *known == id).map(|(name, _)| *name)
}

// The labels of the tick boxes of Options → General (ui/settings.js).
const PLAIN_TEXT: &str = mark("Plain text");
const HTML: &str = "HTML";
const RICH_TEXT: &str = mark("Rich text (RTF)");
const IMAGES: &str = mark("Images");
const FILE_LISTS: &str = mark("File lists");

/// The tick boxes that save what Ditto-RS has names of its own for ([`formats::ALL`]): no other
/// format can be stored under them.
const CANONICAL: [(&str, &str); 5] = [(formats::TEXT, PLAIN_TEXT), (formats::HTML, HTML), (formats::RTF, RICH_TEXT), (formats::PNG, IMAGES), (formats::FILES, FILE_LISTS)];

/// What the tick boxes save under Windows, with the forms Windows makes of it by itself.
const WINDOWS_BUILT_IN: [(&str, &str); 10] = [
    ("CF_TEXT", PLAIN_TEXT),
    ("CF_UNICODETEXT", PLAIN_TEXT),
    ("CF_OEMTEXT", PLAIN_TEXT),
    ("HTML Format", HTML),
    ("Rich Text Format", RICH_TEXT),
    ("CF_DIB", IMAGES),
    ("CF_DIBV5", IMAGES),
    ("CF_BITMAP", IMAGES),
    ("PNG", IMAGES),
    ("CF_HDROP", FILE_LISTS),
];

/// The same for macOS, with the encodings it offers every text in.
const MACOS_BUILT_IN: [(&str, &str); 12] = [
    ("public.utf8-plain-text", PLAIN_TEXT),
    ("public.utf16-plain-text", PLAIN_TEXT),
    ("public.utf16-external-plain-text", PLAIN_TEXT),
    ("public.plain-text", PLAIN_TEXT),
    ("public.text", PLAIN_TEXT),
    ("com.apple.traditional-mac-plain-text", PLAIN_TEXT),
    ("public.html", HTML),
    ("public.rtf", RICH_TEXT),
    ("public.png", IMAGES),
    ("public.tiff", IMAGES),
    ("public.file-url", FILE_LISTS),
    // "NSFilenamesPboardType" as a uniform type identifier.
    ("dyn.ah62d4rv4gu8y6y4grf0gn5xbrzw1gydcr7u1e3cytf2gn", FILE_LISTS),
];

/// The same for Linux. Plain text goes by many names there: see [`System::built_in`].
const LINUX_BUILT_IN: [(&str, &str); 7] = [
    ("text/html", HTML),
    ("text/rtf", RICH_TEXT),
    ("text/richtext", RICH_TEXT),
    ("image/png", IMAGES),
    ("text/uri-list", FILE_LISTS),
    ("x-special/gnome-copied-files", FILE_LISTS),
    ("x-special/nautilus-clipboard", FILE_LISTS),
];

/// Ditto's "Primary Clipboard Types" (`CAddType::AddCommonTypes`): Windows' own formats, then
/// the four registered ones.
const WINDOWS_PRIMARY: [&str; 25] = [
    "CF_TEXT",
    "CF_BITMAP",
    "CF_METAFILEPICT",
    "CF_SYLK",
    "CF_DIF",
    "CF_TIFF",
    "CF_OEMTEXT",
    "CF_DIB",
    "CF_PALETTE",
    "CF_PENDATA",
    "CF_RIFF",
    "CF_WAVE",
    "CF_UNICODETEXT",
    "CF_ENHMETAFILE",
    "CF_HDROP",
    "CF_LOCALE",
    "CF_OWNERDISPLAY",
    "CF_DSPTEXT",
    "CF_DSPBITMAP",
    "CF_DSPMETAFILEPICT",
    "CF_DSPENHMETAFILE",
    "Rich Text Format",
    "Rich Text Format Without Objects",
    "RichEdit Text and Objects",
    "HTML Format",
];

/// The types macOS itself defines for the pasteboard (`NSPasteboardType...`).
const MACOS_PRIMARY: [&str; 16] = [
    "public.utf8-plain-text",
    "public.rtf",
    "public.html",
    "public.png",
    "public.tiff",
    "public.file-url",
    "public.url",
    "public.utf8-tab-separated-values-text",
    "com.adobe.pdf",
    "com.apple.flat-rtfd",
    "com.apple.cocoa.pasteboard.character-formatting",
    "com.apple.cocoa.pasteboard.color",
    "com.apple.cocoa.pasteboard.find-panel-search-options",
    "com.apple.cocoa.pasteboard.multiple-text-selection",
    "com.apple.cocoa.pasteboard.paragraph-formatting",
    "com.apple.cocoa.pasteboard.sound",
];

/// MIME types many programs put on the clipboard. (Linux has no list of its own.)
const LINUX_PRIMARY: [&str; 16] = [
    "text/plain",
    "text/html",
    "text/rtf",
    "image/png",
    "text/uri-list",
    "application/pdf",
    "application/rtf",
    "application/x-color",
    "image/bmp",
    "image/jpeg",
    "image/svg+xml",
    "image/tiff",
    "text/calendar",
    "text/csv",
    "text/vcard",
    "text/x-moz-url",
];

impl System {
    pub const ALL: [System; 3] = [System::Windows, System::MacOs, System::Linux];

    /// The system this program was made for.
    pub const CURRENT: System = if cfg!(target_os = "windows") {
        System::Windows
    } else if cfg!(target_os = "macos") {
        System::MacOs
    } else {
        System::Linux
    };

    /// Whether two names are those of one format here. Windows does not tell capitals from
    /// small letters in the names it registers.
    pub fn same(self, a: &str, b: &str) -> bool {
        if self == System::Windows { a.eq_ignore_ascii_case(b) } else { a == b }
    }

    /// Ditto's "Primary Clipboard Types".
    pub fn primary(self) -> &'static [&'static str] {
        match self {
            System::Windows => &WINDOWS_PRIMARY,
            System::MacOs => &MACOS_PRIMARY,
            System::Linux => &LINUX_PRIMARY,
        }
    }

    /// The tick box that saves this format already, if one does.
    fn built_in(self, name: &str) -> Option<&'static str> {
        let table: &[(&str, &'static str)] = match self {
            System::Windows => &WINDOWS_BUILT_IN,
            System::MacOs => &MACOS_BUILT_IN,
            System::Linux => &LINUX_BUILT_IN,
        };
        let found = table.iter().chain(&CANONICAL).find(|(known, _)| known.eq_ignore_ascii_case(name)).map(|(_, tick_box)| *tick_box);
        // "text/plain;charset=utf-8" and its like: the same text in one encoding or another.
        let plain_text = self == System::Linux && name.split(';').next().is_some_and(|kind| kind.trim_end().eq_ignore_ascii_case("text/plain"));
        found.or(plain_text.then_some(PLAIN_TEXT))
    }

    /// The most a format can hold to be put on the clipboard here.
    pub fn max_format_bytes(self) -> usize {
        if self == System::Linux { MAX_LINUX_FORMAT_BYTES } else { MAX_FORMAT_BYTES }
    }
}

// ---- names that cannot be added ---------------------------------------------------------------

/// The marks that keep a copy out of clipboard programs: those `ditto_platform::clipboard`
/// honours, by their presence or by their value. (A test there compares the lists.)
const MARKS: [&str; 11] = [
    "org.nspasteboard.ConcealedType",
    "org.nspasteboard.TransientType",
    "org.nspasteboard.AutoGeneratedType",
    "com.agilebits.onepassword",
    "de.petermaurer.TransientPasteboardType",
    "Pasteboard generator type",
    "Clipboard Viewer Ignore",
    "ExcludeClipboardContentFromMonitorProcessing",
    "CanIncludeInClipboardHistory",
    "CanUploadToCloudClipboard",
    "x-kde-passwordManagerHint",
];

/// What clipboard programs use among themselves: Ditto's private formats (CP_Main.cpp), the
/// mark on everything Ditto-RS writes and its list of files on another computer.
const INTERNAL: [&str; 6] =
    ["Ditto Ping Format", "Ditto Delay Saving Data", crate::net::remote::REMOTE_CF_HDROP, "Ditto File Data", "org.dittors.self", crate::net::remote::FORMAT];

/// Formats that hold a handle or a pointer instead of data. Ditto lets the first eight be
/// added, but never gets any data for them; the last two belong to the program that made the
/// copy and would mislead the one that pastes it.
const HANDLES: [&str; 10] = [
    "CF_BITMAP",
    "CF_METAFILEPICT",
    "CF_PALETTE",
    "CF_ENHMETAFILE",
    "CF_OWNERDISPLAY",
    "CF_DSPBITMAP",
    "CF_DSPMETAFILEPICT",
    "CF_DSPENHMETAFILE",
    "DataObject",
    "Ole Private Data",
];

fn listed_in(list: &[&str], name: &str) -> bool {
    list.iter().any(|known| known.eq_ignore_ascii_case(name))
}

/// Whether `name` is one of the marks that keep a copy out of clipboard programs, in any
/// spelling: neither Windows nor the registries of UTIs and MIME types look at capitals.
pub fn is_mark(name: &str) -> bool {
    listed_in(&MARKS, name)
}

/// Why a name cannot be added to the list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Refusal {
    Empty,
    TooLong,
    /// A comma (the history lists a clip's formats separated by commas), a line break or
    /// another character that cannot be seen.
    Characters,
    /// It keeps copies out of clipboard programs: a password manager's mark, say.
    Mark(String),
    /// It is used by clipboard programs among themselves.
    Internal(String),
    /// It holds nothing that outlives the copy.
    Handle(String),
    /// One of the tick boxes saves it.
    BuiltIn { name: String, tick_box: &'static str },
    /// macOS names formats by uniform type identifiers.
    NotAnIdentifier(String),
    /// Linux names formats by MIME types.
    NotAMimeType(String),
    /// The list has it.
    Listed(String),
    /// The list holds [`MAX_FORMATS`].
    Full,
}

impl Refusal {
    /// What to tell the user.
    pub fn translated(&self, tr: &Translator) -> String {
        match self {
            Refusal::Empty => tr.t("Enter the name of a clipboard format.").into(),
            Refusal::TooLong => tr.t_with("The name is too long. It can be up to {max} bytes long.", &[("max", &MAX_NAME_BYTES)]),
            Refusal::Characters => tr.t("The name of a format cannot contain commas, line breaks or characters that cannot be seen.").into(),
            Refusal::Mark(name) => tr.t_with("“{name}” marks copies that are not to be saved, such as passwords. It can never be added.", &[("name", name)]),
            Refusal::Internal(name) => tr.t_with("“{name}” is used by clipboard programs among themselves. It cannot be added.", &[("name", name)]),
            Refusal::Handle(name) => tr.t_with("“{name}” only means something to the program that made the copy, so it cannot be saved.", &[("name", name)]),
            Refusal::BuiltIn { name, tick_box } => tr.t_with("“{name}” is saved by the tick box “{box}”.", &[("name", name), ("box", &tr.t(tick_box))]),
            Refusal::NotAnIdentifier(name) => {
                tr.t_with("“{name}” is not a uniform type identifier, which is what macOS names formats by. One looks like com.adobe.pdf.", &[("name", name)])
            }
            Refusal::NotAMimeType(name) => tr.t_with("“{name}” is not a MIME type, which is what Linux names formats by. One looks like image/svg+xml.", &[("name", name)]),
            Refusal::Listed(name) => tr.t_with("“{name}” is already in the list.", &[("name", name)]),
            Refusal::Full => tr.t_with("The list is full. It can hold {max} formats.", &[("max", &MAX_FORMATS)]),
        }
    }
}

impl fmt::Display for Refusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.translated(&Translator::new(crate::i18n::SOURCE_LANGUAGE)))
    }
}

/// Characters a name must not have: it is shown to people, and stored and sent as text.
fn unfit(c: char) -> bool {
    c.is_control()
        || matches!(
            c,
            // The history lists the formats of a clip separated by commas.
            ','
            // Not seen, or able to change the order in which the text around them is shown.
            | '\u{ad}' | '\u{61c}' | '\u{180e}' | '\u{200b}'..='\u{200f}' | '\u{2028}'..='\u{202e}' | '\u{2060}'..='\u{206f}' | '\u{feff}' | '\u{fff9}'..='\u{fffb}'
            // What became of bytes that were not text: no such format can be asked for.
            | char::REPLACEMENT_CHARACTER
        )
}

/// The name as it is kept, if it looks like a name at all.
fn shaped(name: &str) -> Result<&str, Refusal> {
    let name = name.trim();
    if name.is_empty() {
        Err(Refusal::Empty)
    } else if name.len() > MAX_NAME_BYTES {
        Err(Refusal::TooLong)
    } else if name.chars().any(unfit) {
        Err(Refusal::Characters)
    } else {
        Ok(name)
    }
}

/// A name that can be kept, whichever system it is from: the list may have been made on
/// another one, and a clip may come from there.
pub fn clean(name: &str) -> Result<&str, Refusal> {
    let name = shaped(name)?;
    if is_mark(name) {
        Err(Refusal::Mark(name.into()))
    } else if listed_in(&HANDLES, name) {
        Err(Refusal::Handle(name.into()))
    } else if let Some((_, tick_box)) = CANONICAL.iter().find(|(known, _)| known.eq_ignore_ascii_case(name)) {
        Err(Refusal::BuiltIn { name: name.into(), tick_box })
    } else if listed_in(&INTERNAL, name) || listed_in(&formats::ALL, name) {
        Err(Refusal::Internal(name.into()))
    } else {
        Ok(name)
    }
}

/// `com.adobe.pdf`: two parts or more with dots between them, each of letters, digits and
/// hyphens with no hyphen at either end. That is what macOS takes: anything else is turned
/// away when it is put on the pasteboard.
fn is_type_identifier(name: &str) -> bool {
    let part = |part: &str| !part.is_empty() && part.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-') && !part.starts_with('-') && !part.ends_with('-');
    name.contains('.') && name.split('.').all(part)
}

/// `image/svg+xml`: a type and a subtype, with or without parameters after a semicolon. The
/// other names X11 has (`TARGETS`, `TIMESTAMP`, `DELETE`) are not formats but requests, some of
/// which change what is asked.
fn is_mime_type(name: &str) -> bool {
    let token = |part: &str| !part.is_empty() && part.bytes().all(|b| b.is_ascii_alphanumeric() || b"!#$&-^_.+".contains(&b));
    let essence = name.split(';').next().unwrap_or_default().trim_end();
    name.is_ascii() && essence.split_once('/').is_some_and(|(kind, subtype)| token(kind) && token(subtype))
}

/// The name under which a format can be added to the list on `system`, or why it cannot.
pub fn check(system: System, name: &str) -> Result<String, Refusal> {
    let name = shaped(name)?;
    if let Some(tick_box) = system.built_in(name) {
        return Err(Refusal::BuiltIn { name: name.into(), tick_box });
    }
    let name = clean(name)?;
    match system {
        // Windows' own formats are known by one spelling only (Ditto: `GetFormatID`).
        System::Windows => Ok(WINDOWS_FORMATS.iter().find(|(known, _)| known.eq_ignore_ascii_case(name)).map_or(name, |(known, _)| known).to_string()),
        System::MacOs if !is_type_identifier(name) => Err(Refusal::NotAnIdentifier(name.into())),
        System::Linux if !is_mime_type(name) => Err(Refusal::NotAMimeType(name.into())),
        System::MacOs | System::Linux => Ok(name.to_string()),
    }
}

/// The order of Ditto's list box (`LBS_SORT`): by the alphabet, whatever the capitals.
fn sort(names: &mut [String]) {
    names.sort_by_cached_key(|name| (name.to_lowercase(), name.clone()));
}

// ---- the list -----------------------------------------------------------------------------------

/// The formats added to those of the tick boxes: the `custom_formats` field of
/// [`crate::Settings`] (Ditto: the rows its user adds to the table `Types`).
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct CustomFormats {
    /// Sorted as in Ditto's list. A name another system knows formats by stays in the list, in
    /// case the settings are shared with it: it is not found on this one's clipboard.
    pub names: Vec<String>,
}

impl CustomFormats {
    /// Bring a list that was loaded or edited into shape: no name twice, none that cannot be
    /// kept, and no more than [`MAX_FORMATS`].
    pub fn normalize(&mut self) {
        let mut kept: Vec<String> = Vec::new();
        for name in std::mem::take(&mut self.names) {
            if kept.len() == MAX_FORMATS {
                break;
            }
            match clean(&name) {
                Ok(name) if !kept.iter().any(|known| System::CURRENT.same(known, name)) => kept.push(name.to_string()),
                _ => {}
            }
        }
        sort(&mut kept);
        self.names = kept;
    }

    pub fn is_empty(&self) -> bool {
        self.names.is_empty()
    }

    /// Whether a name can be added to the list, and under which spelling.
    pub fn check(&self, system: System, name: &str) -> Result<String, Refusal> {
        let name = check(system, name)?;
        if self.names.iter().any(|known| system.same(known, &name)) {
            Err(Refusal::Listed(name))
        } else if self.names.len() >= MAX_FORMATS {
            Err(Refusal::Full)
        } else {
            Ok(name)
        }
    }

    /// Which of the formats on the clipboard are saved, in the order of the list and by the
    /// names the clipboard has for them. (Ditto goes through its list, too: the first format
    /// it finds gives its name to a clip without text.)
    pub fn wanted(&self, system: System, on_clipboard: &[String]) -> Vec<String> {
        let mut wanted: Vec<String> = Vec::new();
        for listed in &self.names {
            let Some(name) = on_clipboard.iter().find(|name| system.same(name, listed)) else { continue };
            // Checked once more: the list may have been written by hand or on another system.
            if check(system, name).is_ok() && !wanted.contains(name) && wanted.len() < MAX_FORMATS {
                wanted.push(name.clone());
            }
        }
        wanted
    }
}

/// One of the formats to choose from in "Add Supported Type".
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Choice {
    pub name: String,
    /// Why it cannot be added, if it cannot.
    pub refusal: Option<Refusal>,
}

/// The formats to choose from, out of those on the clipboard or of the primary ones, sorted as
/// in Ditto's dialog. Left out are names that no format of the system has: under X11 the
/// requests that are no formats, on macOS the old names that each come with an identifier.
pub fn choices(system: System, names: impl IntoIterator<Item = impl AsRef<str>>, listed: &CustomFormats) -> Vec<Choice> {
    let mut sorted: Vec<String> = Vec::new();
    for name in names {
        let Ok(name) = shaped(name.as_ref()) else { continue };
        if !sorted.iter().any(|known| system.same(known, name)) {
            sorted.push(name.to_string());
        }
        if sorted.len() == MAX_CHOICES {
            break;
        }
    }
    sort(&mut sorted);
    sorted
        .into_iter()
        .filter_map(|name| match listed.check(system, &name) {
            Ok(name) => Some(Choice { name, refusal: None }),
            Err(Refusal::NotAnIdentifier(_) | Refusal::NotAMimeType(_)) => None,
            Err(refusal) => Some(Choice { name, refusal: Some(refusal) }),
        })
        .collect()
}

// ---- the custom formats of a clip -----------------------------------------------------------------

/// Whether a format of a clip is a custom one. (Those Ditto-RS has names of its own for are
/// not, and neither are the few that are never kept.)
pub fn is_custom(name: &str) -> bool {
    clean(name).is_ok_and(|cleaned| cleaned == name)
}

/// The custom formats of a clip.
pub fn of(content: &ClipContent) -> impl Iterator<Item = &ClipFormat> {
    content.formats().iter().filter(|format| is_custom(&format.name))
}

/// Keep a format that came with a clip from elsewhere: from another computer (`CServer` adds
/// whatever it is sent) or from a Ditto database. Returns whether it was kept: not when it has
/// no data or not such a name, and not beyond the limits of a clip.
pub fn keep(content: &mut ClipContent, name: &str, data: &[u8]) -> bool {
    let (count, bytes) = of(content).filter(|format| format.name != name).fold((0, 0), |(count, bytes), format| (count + 1, bytes + format.data.len()));
    let fits = count < MAX_FORMATS && data.len() <= MAX_FORMAT_BYTES && bytes + data.len() <= MAX_TOTAL_BYTES;
    if data.is_empty() || !fits || !is_custom(name) {
        log::debug!("the format {name:?} ({} bytes) is not kept", data.len());
        return false;
    }
    content.set(name, data.to_vec());
    true
}

/// Take the custom formats out of a clip: its text was edited and they no longer match it
/// (Ditto's editor replaces every format by what was edited, `CClip::SaveFromEditWnd`).
pub fn remove_all(content: &mut ClipContent) {
    let names: Vec<String> = of(content).map(|format| format.name.clone()).collect();
    for name in names {
        content.remove(&name);
    }
}

/// What a clip without text, files or a picture is called in the list: the name of its first
/// format (Ditto: `CClip::SetDescFromType`), first in the order of [`CustomFormats::names`].
pub fn description(content: &ClipContent) -> String {
    let mut names: Vec<String> = of(content).map(|format| format.name.clone()).collect();
    sort(&mut names);
    names.into_iter().next().unwrap_or_else(|| content.format_names().join(", "))
}

/// The custom format of a clip that a script asks for by `name`. As in Ditto, Windows' own
/// `CF_...` names are compared exactly and all others without regard to capitals.
pub fn find<'a>(content: &'a ClipContent, name: &str) -> Option<&'a ClipFormat> {
    of(content).find(|format| format.name == name).or_else(|| {
        let exact = windows_format_id(name).is_some();
        of(content).find(|format| !exact && windows_format_id(&format.name).is_none() && format.name.eq_ignore_ascii_case(name))
    })
}

/// The custom formats of a clip as they travel ("Send To"): by their names and with their
/// bytes, as Ditto sends every format (`CClient::SendClipFormat`).
pub fn outgoing(content: &ClipContent) -> Vec<(String, Vec<u8>)> {
    of(content).filter(|format| !format.data.is_empty()).take(MAX_FORMATS).map(|format| (format.name.clone(), format.data.clone())).collect()
}

/// A number by which the custom formats of a clip are known again, if it has any.
pub fn fingerprint(content: &ClipContent) -> Option<u64> {
    let mut hash = crate::hash::Fnv64::new();
    let mut any = false;
    for format in of(content) {
        any = true;
        hash.write(format.name.as_bytes());
        hash.write(&[0]);
        hash.write(&(format.data.len() as u64).to_le_bytes());
        hash.write(&format.data);
    }
    any.then(|| hash.finish())
}

/// The custom formats of a clip that the clipboard of `system` can hold.
pub fn writable(system: System, content: &ClipContent) -> impl Iterator<Item = &ClipFormat> {
    of(content).filter(move |format| {
        let fits = !format.data.is_empty() && format.data.len() <= system.max_format_bytes();
        if !fits {
            log::warn!("the format {:?} ({} bytes) cannot be put on the clipboard", format.name, format.data.len());
        }
        fits && check(system, &format.name).is_ok()
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn list(names: &[&str]) -> CustomFormats {
        CustomFormats { names: names.iter().map(|name| name.to_string()).collect() }
    }

    fn strings(names: &[&str]) -> Vec<String> {
        names.iter().map(|name| name.to_string()).collect()
    }

    /// A name each system could really have.
    const SAMPLE: [(System, &str); 3] = [(System::Windows, "XML Spreadsheet"), (System::MacOs, "com.adobe.pdf"), (System::Linux, "image/svg+xml")];

    // ---- names ----------------------------------------------------------------------------

    #[test]
    fn each_system_names_formats_its_own_way() {
        for (system, name) in SAMPLE {
            assert_eq!(check(system, name), Ok(name.to_string()), "{system:?}");
            // Spaces around a name that was typed do not belong to it.
            assert_eq!(check(system, &format!("  {name}\t")), Ok(name.to_string()), "{system:?}");
        }
        // Windows takes any name a program registers.
        for name in ["Biff12", "Csv", "Link Source Descriptor", "application/x-qt-image", "com.adobe.pdf", "Формат", "a"] {
            assert_eq!(check(System::Windows, name), Ok(name.to_string()));
        }
        for name in ["com.example.with-hyphen", "com.1example", "a.b", "A.B", "dyn.ah62d4rv4gu8zq4prnbvg82pwqvnhw6df"] {
            assert_eq!(check(System::MacOs, name), Ok(name.to_string()));
        }
        // What macOS turns away when it is put on the pasteboard.
        for name in ["Csv", "XML Spreadsheet", "CF_LOCALE", "image/svg+xml", "com.example.é", "com.example.under_score", "..", "-", "com..example", ".com.example", "com.example.", "-a.b", "a-.b", "a.-b", "com.example x"] {
            assert_eq!(check(System::MacOs, name), Err(Refusal::NotAnIdentifier(name.into())), "{name}");
        }
        let object = "application/x-openoffice-embed-source-xml;windows_formatname=\"Star Embed Source (XML)\"";
        for name in ["x-special/mate-copied-files", "application/vnd.oasis.opendocument.text", "text/x-moz-url", object, "image/bmp ; version=3"] {
            assert_eq!(check(System::Linux, name), Ok(name.to_string()));
        }
        // X11 also lists what can be asked of a selection. "DELETE" would delete it.
        for name in ["TARGETS", "TIMESTAMP", "MULTIPLE", "SAVE_TARGETS", "DELETE", "INSERT_SELECTION", "INSERT_PROPERTY", "INCR", "COMPOUND_TEXT", "PIXMAP", "/", "image/", "/png", "a b/c", "image/ö", "JAVA_DATAFLAVOR:application/x-java-jvm-local-objectref; class=a.B"] {
            assert_eq!(check(System::Linux, name), Err(Refusal::NotAMimeType(name.into())), "{name}");
        }
    }

    #[test]
    fn a_name_is_text_of_a_sensible_length_without_commas_or_hidden_characters() {
        for system in System::ALL {
            for name in ["", "   ", "\t\r\n"] {
                assert_eq!(check(system, name), Err(Refusal::Empty), "{name:?}");
            }
            for name in ["a,b", "a\nb", "a\0b", "a\u{7}b", "a\u{200b}b", "a\u{202e}b", "a\u{2066}b", "a\u{feff}b", "a\u{fffd}b", "a\u{85}b", "\u{feff}a"] {
                assert_eq!(check(system, name), Err(Refusal::Characters), "{name:?}");
            }
            assert_eq!(check(system, &"x".repeat(MAX_NAME_BYTES + 1)), Err(Refusal::TooLong));
            assert_eq!(check(system, &"é".repeat(200)), Err(Refusal::TooLong), "bytes are counted");
            assert_eq!(check(system, &"x".repeat(1 << 20)), Err(Refusal::TooLong));
        }
        let longest = "x".repeat(MAX_NAME_BYTES);
        assert_eq!(check(System::Windows, &longest), Ok(longest));
        // What fits into Ditto's network record: its 250 characters, less the closing NUL.
        assert_eq!(MAX_NAME_BYTES, 249);
    }

    #[test]
    fn marks_that_keep_copies_private_can_never_be_added() {
        for system in System::ALL {
            for name in MARKS {
                for spelling in [name.to_string(), name.to_uppercase(), name.to_lowercase(), format!("  {name} ")] {
                    assert!(matches!(check(system, &spelling), Err(Refusal::Mark(_))), "{system:?}: {spelling}");
                    assert!(matches!(clean(&spelling), Err(Refusal::Mark(_))), "{spelling}");
                    assert!(!is_custom(&spelling), "{spelling}");
                }
                assert!(is_mark(name) && is_mark(&name.to_uppercase()));
            }
            for name in INTERNAL {
                assert_eq!(check(system, name), Err(Refusal::Internal(name.into())), "{system:?}");
            }
            for name in ["DataObject", "Ole Private Data", "ole private data", "CF_ENHMETAFILE", "CF_METAFILEPICT", "CF_PALETTE", "CF_OWNERDISPLAY"] {
                assert!(matches!(check(system, name), Err(Refusal::Handle(_))), "{system:?}: {name}");
            }
        }
        for name in ["", "org.nspasteboard", "org.nspasteboard.ConcealedType2", "Clipboard Viewer", "public.utf8-plain-text"] {
            assert!(!is_mark(name), "{name}");
        }
    }

    #[test]
    fn what_a_tick_box_saves_is_not_added_a_second_time() {
        let tick_box = |system, name: &str| match check(system, name) {
            Err(Refusal::BuiltIn { tick_box, .. }) => tick_box,
            other => panic!("{system:?} {name}: {other:?}"),
        };
        for (name, expected) in [("CF_UNICODETEXT", "Plain text"), ("cf_text", "Plain text"), ("HTML Format", "HTML"), ("html format", "HTML"), ("Rich Text Format", "Rich text (RTF)"), ("PNG", "Images"), ("CF_DIBV5", "Images"), ("CF_BITMAP", "Images"), ("CF_HDROP", "File lists")] {
            assert_eq!(tick_box(System::Windows, name), expected, "{name}");
        }
        for (name, expected) in [("public.utf8-plain-text", "Plain text"), ("public.utf16-external-plain-text", "Plain text"), ("public.html", "HTML"), ("public.rtf", "Rich text (RTF)"), ("public.tiff", "Images"), ("public.file-url", "File lists")] {
            assert_eq!(tick_box(System::MacOs, name), expected, "{name}");
        }
        for (name, expected) in [("text/plain", "Plain text"), ("text/plain;charset=utf-8", "Plain text"), ("TEXT/PLAIN; charset=x", "Plain text"), ("text/html", "HTML"), ("text/rtf", "Rich text (RTF)"), ("image/png", "Images"), ("text/uri-list", "File lists")] {
            assert_eq!(tick_box(System::Linux, name), expected, "{name}");
        }
        // Ditto-RS's own names for them can be nobody else's, in any spelling.
        for system in System::ALL {
            for (name, expected) in CANONICAL {
                assert_eq!(tick_box(system, name), expected);
                assert_eq!(tick_box(system, &name.to_uppercase()), expected);
            }
        }
        for name in formats::ALL {
            assert!(clean(name).is_err() && clean(&name.to_uppercase()).is_err() && !is_custom(name), "{name}");
        }
        // A near miss is a format of its own.
        assert!(check(System::Windows, "text/html").is_ok(), "Firefox registers a format of this name");
        assert!(check(System::Windows, "Rich Text Format Without Objects").is_ok());
        assert!(check(System::MacOs, "com.apple.flat-rtfd").is_ok());
        assert!(check(System::Linux, "text/html;charset=utf-16").is_ok());
        assert!(check(System::Linux, "text/plainer").is_ok());
    }

    #[test]
    fn windows_own_formats_are_named_as_ditto_names_them() {
        assert_eq!(windows_format_id("CF_DIF"), Some(5));
        assert_eq!(windows_format_id("CF_DSPENHMETAFILE"), Some(0x8e));
        assert_eq!(windows_format_id("cf_dif"), None, "GetFormatID compares exactly");
        assert_eq!(windows_format_id("Biff12"), None);
        assert_eq!(windows_format_name(16), Some("CF_LOCALE"));
        assert_eq!(windows_format_name(0), None);
        assert_eq!(windows_format_name(0xc0ff), None, "a registered format");
        for (name, id) in WINDOWS_FORMATS {
            assert_eq!((windows_format_id(name), windows_format_name(id)), (Some(id), Some(name)));
        }
        // Those that hold data can be added. However they are typed, they are known by one spelling.
        for name in ["CF_SYLK", "CF_DIF", "CF_TIFF", "CF_PENDATA", "CF_RIFF", "CF_WAVE", "CF_LOCALE", "CF_DSPTEXT"] {
            assert_eq!(check(System::Windows, name), Ok(name.to_string()));
            assert_eq!(check(System::Windows, &name.to_lowercase()), Ok(name.to_string()));
        }
    }

    #[test]
    fn every_refusal_says_why() {
        let english = |refusal: Refusal| refusal.to_string();
        assert_eq!(english(Refusal::Empty), "Enter the name of a clipboard format.");
        assert_eq!(english(Refusal::TooLong), "The name is too long. It can be up to 249 bytes long.");
        assert_eq!(english(Refusal::Full), "The list is full. It can hold 24 formats.");
        assert_eq!(english(Refusal::BuiltIn { name: "PNG".into(), tick_box: IMAGES }), "“PNG” is saved by the tick box “Images”.");
        let named = [
            Refusal::Mark("N".into()),
            Refusal::Internal("N".into()),
            Refusal::Handle("N".into()),
            Refusal::NotAnIdentifier("N".into()),
            Refusal::NotAMimeType("N".into()),
            Refusal::Listed("N".into()),
        ];
        for refusal in named {
            let text = english(refusal);
            assert!(text.starts_with("“N” ") && text.ends_with('.') && !text.contains('{'), "{text}");
        }
        // The label of the tick box is in the user's language, as it is on the page.
        crate::i18n::use_the_source_tree();
        let german = Refusal::BuiltIn { name: "PNG".into(), tick_box: IMAGES }.translated(&Translator::new("de"));
        assert!(german.contains("PNG") && !german.contains('{'), "{german}");
    }

    // ---- the list -------------------------------------------------------------------------

    #[test]
    fn a_list_is_tidied_when_it_is_loaded() {
        let mut formats = list(&["zeta", "  Biff12 ", "", "alpha", "alpha", "a,b", "Clipboard Viewer Ignore", "CLIPBOARD VIEWER IGNORE", "org.nspasteboard.ConcealedType", "org.dittors.self", "DataObject", "text", "PNG", "Beta"]);
        formats.normalize();
        assert_eq!(formats.names, ["alpha", "Beta", "Biff12", "zeta"], "sorted by the alphabet whatever the capitals");
        let before = formats.clone();
        formats.normalize();
        assert_eq!(formats, before);

        // No more than the list can hold, and no more work than that for a list without end.
        let mut long = CustomFormats { names: (0..100_000).map(|n| format!("format {n:06}")).collect() };
        long.normalize();
        assert_eq!(long.names.len(), MAX_FORMATS);
        assert_eq!(long.names[0], "format 000000");

        // What another system names its formats by is left in the list.
        let mut mixed = list(&["com.adobe.pdf", "image/svg+xml", "XML Spreadsheet"]);
        mixed.normalize();
        assert_eq!(mixed.names.len(), 3);
        assert!(CustomFormats::default().is_empty() && !mixed.is_empty());
    }

    #[test]
    fn settings_files_hold_the_names_and_old_ones_have_none() {
        let formats = list(&["com.adobe.pdf"]);
        assert_eq!(serde_json::to_string(&formats).unwrap(), r#"{"names":["com.adobe.pdf"]}"#);
        assert_eq!(serde_json::from_str::<CustomFormats>(r#"{"names":["com.adobe.pdf"],"later":1}"#).unwrap(), formats);
        assert_eq!(serde_json::from_str::<CustomFormats>("{}").unwrap(), CustomFormats::default());
        let settings: crate::Settings = serde_json::from_str(r#"{"max_entries": 7}"#).unwrap();
        assert!(settings.custom_formats.is_empty());
        let mut settings: crate::Settings = serde_json::from_str(r#"{"custom_formats": {"names": ["b", "Clipboard Viewer Ignore", "a", "b"]}}"#).unwrap();
        settings.normalize();
        assert_eq!(settings.custom_formats.names, ["a", "b"]);
    }

    #[test]
    fn a_name_is_added_once_and_only_while_there_is_room() {
        for (system, name) in SAMPLE {
            let mut formats = list(&[]);
            assert_eq!(formats.check(system, name), Ok(name.to_string()));
            formats.names.push(name.into());
            assert_eq!(formats.check(system, name), Err(Refusal::Listed(name.into())));
            // Windows does not look at capitals; macOS and Linux do.
            let other_case = formats.check(system, &name.to_uppercase());
            assert_eq!(other_case.is_err(), system == System::Windows, "{system:?}: {other_case:?}");
        }
        let full = CustomFormats { names: (0..MAX_FORMATS).map(|n| format!("com.example.n{n}")).collect() };
        assert_eq!(full.check(System::MacOs, "com.example.more"), Err(Refusal::Full));
        assert_eq!(full.check(System::MacOs, "com.example.n3"), Err(Refusal::Listed("com.example.n3".into())));
        assert!(matches!(full.check(System::MacOs, "org.nspasteboard.ConcealedType"), Err(Refusal::Mark(_))));
    }

    #[test]
    fn what_is_saved_of_a_copy_is_what_the_list_names_and_the_clipboard_has() {
        let formats = list(&["com.example.a", "com.example.b", "image/svg+xml"]);
        let on_clipboard = strings(&["public.utf8-plain-text", "com.example.b", "com.example.c", "com.example.a"]);
        assert_eq!(formats.wanted(System::MacOs, &on_clipboard), ["com.example.a", "com.example.b"], "in the order of the list");
        assert!(formats.wanted(System::MacOs, &[]).is_empty());
        assert!(CustomFormats::default().wanted(System::MacOs, &on_clipboard).is_empty());
        // Capitals count on macOS and Linux, and not on Windows, where the clipboard's spelling is kept.
        assert!(formats.wanted(System::MacOs, &strings(&["COM.EXAMPLE.A"])).is_empty());
        assert_eq!(list(&["biff12"]).wanted(System::Windows, &strings(&["Biff12", "BIFF12"])), ["Biff12"]);
        assert_eq!(list(&["Biff12", "biff12"]).wanted(System::Windows, &strings(&["Biff12"])), ["Biff12"], "read once");
    }

    #[test]
    fn a_list_written_by_hand_saves_nothing_it_must_not() {
        // As it would be without `normalize`: every name is looked at again before it is read.
        let forged = list(&["DELETE", "TARGETS", "org.nspasteboard.ConcealedType", "x-kde-passwordManagerHint", "Clipboard Viewer Ignore", "org.dittors.self", "text/plain", "text/html", "DataObject", "a,b/c"]);
        let on_clipboard = forged.names.clone();
        for system in [System::MacOs, System::Linux] {
            assert!(forged.wanted(system, &on_clipboard).is_empty(), "{system:?}: {:?}", forged.wanted(system, &on_clipboard));
        }
        assert_eq!(forged.wanted(System::Windows, &on_clipboard), ["DELETE", "TARGETS", "text/plain", "text/html"], "names like any other there");
        let many = CustomFormats { names: (0..500).map(|n| format!("com.example.n{n}")).collect() };
        assert_eq!(many.wanted(System::MacOs, &many.names.clone()).len(), MAX_FORMATS);
    }

    // ---- choosing -------------------------------------------------------------------------

    #[test]
    fn the_formats_to_choose_from_say_which_can_be_added() {
        let on_clipboard = ["public.utf8-plain-text", "NSStringPboardType", "com.example.b", "org.nspasteboard.ConcealedType", "com.example.A", "com.example.b", "CorePasteboardFlavorType 0x75743136", "com.example.listed", "bad\u{202e}name", ""];
        let offered = choices(System::MacOs, on_clipboard, &list(&["com.example.listed"]));
        let names: Vec<&str> = offered.iter().map(|choice| choice.name.as_str()).collect();
        assert_eq!(names, ["com.example.A", "com.example.b", "com.example.listed", "org.nspasteboard.ConcealedType", "public.utf8-plain-text"], "sorted, each once, without the old names");
        let free: Vec<&str> = offered.iter().filter(|choice| choice.refusal.is_none()).map(|choice| choice.name.as_str()).collect();
        assert_eq!(free, ["com.example.A", "com.example.b"]);
        assert_eq!(offered[2].refusal, Some(Refusal::Listed("com.example.listed".into())));
        assert_eq!(offered[3].refusal, Some(Refusal::Mark("org.nspasteboard.ConcealedType".into())));
        assert!(matches!(&offered[4].refusal, Some(Refusal::BuiltIn { tick_box: "Plain text", .. })));

        // X11 lists its requests beside the formats.
        let x11 = choices(System::Linux, ["TARGETS", "TIMESTAMP", "UTF8_STRING", "image/svg+xml", "DELETE", "text/plain;charset=utf-8"], &list(&[]));
        assert_eq!(x11.iter().map(|choice| choice.name.as_str()).collect::<Vec<_>>(), ["image/svg+xml", "text/plain;charset=utf-8"]);
        // A hostile clipboard cannot make the list endless.
        assert_eq!(choices(System::MacOs, (0..1_000_000).map(|n| format!("com.example.n{n}")), &list(&[])).len(), MAX_CHOICES);
        assert!(choices(System::Windows, Vec::<String>::new(), &list(&[])).is_empty());
        // When the list is full, every name says so.
        let full = CustomFormats { names: (0..MAX_FORMATS).map(|n| format!("com.example.n{n}")).collect() };
        assert_eq!(choices(System::MacOs, ["com.example.more"], &full)[0].refusal, Some(Refusal::Full));
    }

    #[test]
    fn the_primary_types_are_dittos_on_windows_and_the_systems_own_elsewhere() {
        for system in System::ALL {
            let offered = choices(system, system.primary(), &list(&[]));
            assert_eq!(offered.len(), system.primary().len(), "{system:?}: every one of them is a format");
            assert!(offered.iter().filter(|choice| choice.refusal.is_none()).count() >= 8, "{system:?}");
            for choice in &offered {
                assert!(!matches!(choice.refusal, Some(Refusal::Mark(_) | Refusal::Internal(_))), "{system:?}: {}", choice.name);
            }
        }
        // `AddCommonTypes`: the 21 formats of `GetSystemClipFormats` and four registered ones.
        assert_eq!(WINDOWS_PRIMARY.iter().filter(|name| windows_format_id(name).is_some()).count(), 21);
        assert_eq!(&WINDOWS_PRIMARY[21..], ["Rich Text Format", "Rich Text Format Without Objects", "RichEdit Text and Objects", "HTML Format"]);
    }

    // ---- clips ----------------------------------------------------------------------------

    fn cells() -> ClipContent {
        ClipContent::from_text("1\t2").with(formats::HTML, b"<table>".to_vec()).with("XML Spreadsheet", b"<xml>".to_vec()).with("Biff12", vec![1, 2, 3])
    }

    #[test]
    fn a_clips_custom_formats_are_told_from_the_others() {
        let names: Vec<String> = of(&cells()).map(|format| format.name.clone()).collect();
        assert_eq!(names, ["Biff12", "XML Spreadsheet"]);
        assert!(is_custom("Biff12") && is_custom("com.adobe.pdf") && is_custom("image/svg+xml"));
        for name in ["text", "html", "rtf", "png", "files", "", " Biff12", "a,b", "Clipboard Viewer Ignore", "Ditto Remote CF_HDROP", "Ditto File Data"] {
            assert!(!is_custom(name), "{name:?}");
        }
        assert_eq!(of(&ClipContent::from_text("x")).count(), 0);
        assert_eq!(cells().total_size(), 3 + 7 + 5 + 3, "they count in the size of the clip");
        assert_eq!(cells().kind(), crate::ClipKind::Text, "and do not change what it is");
    }

    #[test]
    fn a_clip_of_custom_formats_alone_is_called_by_the_first_as_in_ditto() {
        let alone = ClipContent::new().with("zeta", vec![1]).with("Biff12", vec![2]).with("alpha", vec![3]);
        assert_eq!(alone.kind(), crate::ClipKind::Other);
        assert_eq!(alone.description(500), "alpha", "first in the order of Ditto's list");
        assert_eq!(ClipContent::new().with("com.adobe.pdf", vec![1]).description(500), "com.adobe.pdf");
        assert!(!alone.is_empty());
        assert_eq!(alone.plain_text(), None);
        // With text, files or a picture, that is what the clip is called by.
        assert_eq!(cells().description(500), "1\t2");
        let files = ClipContent::from_files(&["/tmp/a".into()]).with("Biff12", vec![1]);
        assert_eq!(files.description(500), "/tmp/a");
    }

    #[test]
    fn formats_that_come_with_a_clip_are_kept_within_the_limits() {
        let mut content = ClipContent::from_text("x");
        assert!(keep(&mut content, "Biff12", &[1, 2, 3]));
        assert_eq!(content.get("Biff12"), Some([1, 2, 3].as_slice()));
        assert!(keep(&mut content, "Biff12", &[4]), "a second one of the name takes its place");
        assert_eq!(content.get("Biff12"), Some([4].as_slice()));
        for name in ["", "  ", "text", "html", "a,b", "a\nb", "Clipboard Viewer Ignore", "ORG.NSPASTEBOARD.CONCEALEDTYPE", "org.dittors.self", "Ditto Ping Format", "Ditto Remote CF_HDROP", "DataObject", "CF_ENHMETAFILE", " padded ", "a\u{202e}b"] {
            assert!(!keep(&mut content, name, &[1]), "{name:?}");
        }
        assert!(!keep(&mut content, &"x".repeat(MAX_NAME_BYTES + 1), &[1]));
        assert!(!keep(&mut content, "Empty", &[]));
        assert!(!keep(&mut content, "Large", &vec![0; MAX_FORMAT_BYTES + 1]));
        assert_eq!(content.format_names(), ["Biff12", "text"]);

        for n in 0..100 {
            keep(&mut content, &format!("format {n}"), &[1]);
        }
        assert_eq!(of(&content).count(), MAX_FORMATS);
        assert!(keep(&mut content, "Biff12", &[5]), "one it has can still be replaced");

        // Two of the largest fit; a third would be more than a clip may have of them.
        let mut heavy = ClipContent::new();
        let largest = vec![0; MAX_FORMAT_BYTES];
        assert!(keep(&mut heavy, "one", &largest) && keep(&mut heavy, "two", &largest));
        assert!(!keep(&mut heavy, "three", &[1]));
        assert!(keep(&mut heavy, "two", &[1]) && keep(&mut heavy, "three", &[1]));
    }

    #[test]
    fn scripts_find_a_format_as_ditto_does() {
        let content = cells().with("CF_DIF", vec![9]);
        let found = |name: &str| find(&content, name).map(|format| format.name.as_str());
        assert_eq!(found("Biff12"), Some("Biff12"));
        assert_eq!(found("BIFF12"), Some("Biff12"), "registered names ignore capitals");
        assert_eq!(found("xml spreadsheet"), Some("XML Spreadsheet"));
        assert_eq!(found("CF_DIF"), Some("CF_DIF"));
        assert_eq!(found("cf_dif"), None, "Windows' own names do not");
        for name in ["", "Biff", "text", "html", "CF_SYLK", "CF_TEXT"] {
            assert_eq!(found(name), None, "{name:?}");
        }
        // The exact name goes first where a clip has both.
        let both = ClipContent::new().with("Data", vec![1]).with("data", vec![2]);
        assert_eq!(find(&both, "data").map(|f| f.data.clone()), Some(vec![2]));
        assert_eq!(find(&both, "Data").map(|f| f.data.clone()), Some(vec![1]));
    }

    #[test]
    fn editing_takes_them_out_and_sending_takes_them_along() {
        let mut edited = cells();
        remove_all(&mut edited);
        assert_eq!(edited.format_names(), ["html", "text"]);
        remove_all(&mut edited);
        assert_eq!(edited.format_names(), ["html", "text"]);

        let sent = outgoing(&cells().with("Empty", Vec::new()));
        assert_eq!(sent, [("Biff12".to_string(), vec![1, 2, 3]), ("XML Spreadsheet".to_string(), b"<xml>".to_vec())]);
        let mut many = ClipContent::new();
        for n in 0..60 {
            many.set(&format!("format {n}"), vec![1]);
        }
        assert_eq!(outgoing(&many).len(), MAX_FORMATS, "never so many that the other computer would turn the clip away");
        assert!(MAX_FORMATS + 6 <= crate::net::session::Limits::default().max_formats_per_clip);
        assert!(MAX_FORMAT_BYTES + 4096 <= crate::net::session::Limits::default().max_format_bytes);
        assert!(outgoing(&ClipContent::from_text("x")).is_empty());
    }

    #[test]
    fn custom_formats_are_known_again_by_their_names_and_bytes() {
        let known = fingerprint(&cells()).unwrap();
        // Whatever else the clip has by then.
        assert_eq!(fingerprint(&cells().with(formats::TEXT, b"3".to_vec()).with("Clipboard Viewer Ignore", vec![1])), Some(known));
        for other in [cells().with("Biff12", vec![1, 2, 4]), cells().with("Biff8", vec![1]), ClipContent::new().with("Biff12", vec![1, 2, 3]), ClipContent::new().with("Biff1", b"2".to_vec())] {
            assert_ne!(fingerprint(&other), Some(known));
        }
        assert_eq!(fingerprint(&ClipContent::from_text("x")), None);
        assert_eq!(fingerprint(&ClipContent::new()), None);
    }

    #[test]
    fn only_what_the_system_can_hold_goes_on_its_clipboard() {
        let content = ClipContent::from_text("x")
            .with("Biff12", vec![1])
            .with("com.adobe.pdf", vec![2])
            .with("image/svg+xml", vec![3])
            .with("DELETE", vec![4])
            .with("text/plain;charset=utf-8", vec![5])
            .with("public.html", vec![6])
            .with("HTML Format", vec![7])
            .with("Clipboard Viewer Ignore", vec![8])
            .with("Empty", Vec::new());
        let names = |system| writable(system, &content).map(|format| format.name.as_str()).collect::<Vec<_>>();
        assert_eq!(names(System::MacOs), ["com.adobe.pdf"]);
        assert_eq!(names(System::Linux), ["image/svg+xml"]);
        assert_eq!(names(System::Windows), ["Biff12", "DELETE", "com.adobe.pdf", "image/svg+xml", "public.html", "text/plain;charset=utf-8"]);
        // Under X11 a format goes over in one request, which can only be so large.
        let large = ClipContent::new().with("image/tiff", vec![0; MAX_LINUX_FORMAT_BYTES + 1]);
        assert_eq!(writable(System::Linux, &large).count(), 0);
        let fits = ClipContent::new().with("image/tiff", vec![0; MAX_LINUX_FORMAT_BYTES]);
        assert_eq!(writable(System::Linux, &fits).count(), 1);
        assert_eq!(writable(System::Windows, &large).count(), 1);
    }
}
