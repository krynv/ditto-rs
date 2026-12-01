//! Scripts: Ditto's "On Copy Scripts" and "On Paste Scripts".
//!
//! Ditto lets its user write small programs in ChaiScript that look at a clip, change it,
//! or cancel the copy or the paste by returning `true` (ChaiScriptOnCopy.cpp,
//! DittoChaiScript.cpp, ChaiScriptXml.cpp). There is no ChaiScript for Rust, so this module
//! is an interpreter for the part of the language such scripts use, written so that a
//! script made for Ditto runs unchanged:
//!
//! * `parser` and `interp` follow ChaiScript 6.0's own parser and evaluator, the version
//!   Ditto ships: its operator precedence, its typed variables, its scoping.
//! * `builtins` is ChaiScript's standard library as far as a clipboard script needs it,
//!   and `clip` is Ditto's `clip` object, function for function.
//!
//! # When scripts run (as in Ditto)
//!
//! * Every active **copy** script runs on each copy, in list order ([`run_copy_scripts`]).
//!   The first one to return `true` stops the copy from being saved.
//! * A **paste** script runs only on the paste it is chosen for, from the Special Paste
//!   menu ([`run_paste_script`]). Returning `true` cancels that paste.
//!
//! # A script is untrusted text
//!
//! A script cannot reach a file, the network, another process or the environment: the
//! interpreter simply has no function that does. It cannot hang or exhaust the machine
//! either ([`Limits`]): steps, time, memory and nesting are all bounded, and it runs on a
//! thread of its own with a stack that is watched as well as sized for those bounds. The
//! one thing that cannot be interrupted, a regular expression at work on a long text, is
//! waited for only until the time is up (`regex`). Whatever goes wrong comes back
//! as a [`ScriptError`] with a line and a column. A script that fails changes nothing: its
//! work on the clip is applied only when it runs to its end (Ditto changes the clip as it
//! goes, so there a failed script leaves its changes half done).

mod ast;
mod builtins;
mod clip;
mod interp;
mod lexer;
pub(crate) mod md5;
mod parser;
mod reference;
pub(crate) mod regex;
mod strftime;
#[cfg(test)]
mod tests;
mod value;

use std::time::Instant;

use serde::{Deserialize, Serialize};

use crate::model::{ClipContent, formats};
use ast::Pos;
pub use clip::{FORMAT_NAMES, ScriptClip, StickyRequest};
pub use reference::{Entry, Example, Reference, reference};

/// Ditto's Special Paste menu has room for 100 scripts (`MaxChaiScripts`); so has each list.
pub const MAX_SCRIPTS: usize = 100;

/// The stack a script runs on. Evaluation nests at most `interp::MAX_EVAL_DEPTH` deep,
/// which takes about a third of this in an unoptimised build and far less in a release.
const STACK_BYTES: usize = 64 * 1024 * 1024;
/// How much of that stack evaluation may use. The rest is for what goes on below a single
/// step: comparing or printing a nested value, a regular expression.
const STACK_ROOM: usize = STACK_BYTES / 4 * 3;

/// The most an error message says.
const MAX_MESSAGE_CHARS: usize = 600;

// ---- settings -------------------------------------------------------------------------

/// One script, with the fields Ditto keeps for it (`CDittoChaiScriptXmlItem`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ScriptItem {
    pub active: bool,
    pub name: String,
    pub description: String,
    pub script: String,
    /// Identifies the script when its name changes.
    pub guid: String,
    pub version: String,
}

impl Default for ScriptItem {
    fn default() -> Self {
        Self { active: false, name: String::new(), description: String::new(), script: String::new(), guid: String::new(), version: "1.0.0.0".into() }
    }
}

impl ScriptItem {
    /// How Ditto lists a paste script in its Special Paste menu.
    pub fn menu_label(&self) -> String {
        // A menu cannot show an entry without any text.
        let name = if self.name.trim().is_empty() { "Script without a name" } else { self.name.trim() };
        if self.description.trim().is_empty() { name.to_string() } else { format!("({name}) - {}", self.description) }
    }
}

/// The user's scripts (Ditto: `CopyScriptsXml` and `PasteScriptsXml`).
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Scripts {
    /// Run on every copy, in this order.
    pub on_copy: Vec<ScriptItem>,
    /// Offered in the Special Paste menu, in this order.
    pub on_paste: Vec<ScriptItem>,
}

impl Scripts {
    /// Give every script an identity of its own and keep the lists to what the menu holds.
    pub fn normalize(&mut self) {
        let mut seen = std::collections::HashSet::new();
        for list in [&mut self.on_copy, &mut self.on_paste] {
            list.truncate(MAX_SCRIPTS);
            for item in list.iter_mut() {
                // Ditto too hands out an identity when it loads a script that has none.
                if item.guid.trim().is_empty() || !seen.insert(item.guid.clone()) {
                    item.guid = new_guid();
                    seen.insert(item.guid.clone());
                }
                if item.version.is_empty() {
                    item.version = "1.0.0.0".into();
                }
            }
        }
    }

    /// The copy scripts that run: the active ones that have any text.
    pub fn copy_scripts(&self) -> impl Iterator<Item = &ScriptItem> {
        self.on_copy.iter().filter(|item| item.active && !item.script.trim().is_empty())
    }

    /// The paste scripts the Special Paste menu offers. (Ditto lists the inactive ones too;
    /// its paste path never looks at the tick, which leaves the tick without any effect.)
    pub fn paste_menu(&self) -> impl Iterator<Item = &ScriptItem> {
        self.on_paste.iter().filter(|item| item.active)
    }

    pub fn paste_script(&self, guid: &str) -> Option<&ScriptItem> {
        self.paste_menu().find(|item| item.guid == guid)
    }
}

/// A new identity in the usual 8-4-4-4-12 form.
pub fn new_guid() -> String {
    use std::hash::{BuildHasher, Hasher};
    let mut bytes = [0u8; 16];
    for (index, half) in bytes.chunks_mut(8).enumerate() {
        // Every `RandomState` is keyed differently by the system; the time adds to that.
        let mut hasher = std::collections::hash_map::RandomState::new().build_hasher();
        hasher.write_u128(std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |since| since.as_nanos()));
        hasher.write_usize(index);
        half.copy_from_slice(&hasher.finish().to_le_bytes());
    }
    bytes[6] = (bytes[6] & 0x0f) | 0x40;
    bytes[8] = (bytes[8] & 0x3f) | 0x80;
    let hex: String = bytes.iter().map(|byte| format!("{byte:02x}")).collect();
    format!("{}-{}-{}-{}-{}", &hex[0..8], &hex[8..12], &hex[12..16], &hex[16..20], &hex[20..32])
}

// ---- running --------------------------------------------------------------------------

/// What stops a script that runs away. Ditto has no such limits: there a script that never
/// ends stops Ditto from saving copies until it is restarted.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Limits {
    /// Steps of evaluation (one for every expression and statement, more for work on long text).
    pub max_steps: u64,
    /// Time on the clock, in milliseconds.
    pub max_millis: u64,
    /// How deep functions may call each other.
    pub max_call_depth: u32,
    /// Memory for the script's own values: text, Vectors, Maps.
    pub max_memory_bytes: usize,
    /// How much `print` and `puts` may write before the rest is dropped.
    pub max_output_bytes: usize,
}

impl Default for Limits {
    fn default() -> Self {
        Self { max_steps: 5_000_000, max_millis: 1_000, max_call_depth: 100, max_memory_bytes: 64 * 1024 * 1024, max_output_bytes: 64 * 1024 }
    }
}

/// What a script can find out about the world.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ScriptEnv {
    /// `clip.GetActiveApp()`.
    pub active_app: String,
    /// `clip.GetActiveAppTitle()`.
    pub active_app_title: String,
    /// The groups that exist, for `clip.SetParentId`.
    pub group_ids: Vec<i64>,
    /// The local time and its offset from UTC in seconds, for `FormatCurrentTime`; `None`
    /// is the system's clock.
    pub now: Option<(chrono::NaiveDateTime, i32)>,
}

impl ScriptEnv {
    /// For a copy made in `app`, in a window called `title`. Ditto hands its scripts the
    /// name of the app in lower case (`chrome.exe`), so scripts compare with that.
    pub fn for_copy(app: Option<&str>, title: Option<&str>, group_ids: Vec<i64>) -> Self {
        Self { active_app: app.unwrap_or_default().to_lowercase(), active_app_title: title.unwrap_or_default().to_string(), group_ids, now: None }
    }

    /// For a paste: Ditto gives a paste script neither an app nor a title.
    pub fn for_paste() -> Self {
        Self::default()
    }

    pub(crate) fn local_now(&self) -> (chrono::NaiveDateTime, i32) {
        self.now.unwrap_or_else(|| {
            let now = chrono::Local::now();
            (now.naive_local(), now.offset().local_minus_utc())
        })
    }
}

/// What kind of problem stopped a script.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ErrorKind {
    /// The script could not be read: a missing bracket, a word out of place.
    Syntax,
    /// The script stopped while running: no such function, the wrong kind of value.
    Runtime,
    /// The script was stopped because it ran too long, too deep or used too much memory.
    Limit,
    /// A fault in Ditto-RS itself.
    Internal,
}

/// Why a script did not run to its end, and where in its text.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ScriptError {
    pub kind: ErrorKind,
    pub message: String,
    /// Counted from 1; 0 when the problem has no place in the text.
    pub line: u32,
    /// Counted from 1, in characters.
    pub column: u32,
}

impl ScriptError {
    pub(crate) fn new(kind: ErrorKind, pos: Pos, message: impl Into<String>) -> Self {
        let mut message = message.into();
        // A message may quote what the script made; it is kept to a few lines all the same.
        if message.chars().count() > MAX_MESSAGE_CHARS {
            message = message.chars().take(MAX_MESSAGE_CHARS).chain("...".chars()).collect();
        }
        Self { kind, message, line: pos.line, column: pos.col }
    }

    pub(crate) fn syntax(pos: Pos, message: impl Into<String>) -> Self {
        Self::new(ErrorKind::Syntax, pos, message)
    }

    fn internal(message: impl Into<String>) -> Self {
        Self::new(ErrorKind::Internal, Pos::default(), message)
    }
}

impl std::fmt::Display for ScriptError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        if self.line > 0 { write!(f, "Line {}, column {}: {}", self.line, self.column, self.message) } else { f.write_str(&self.message) }
    }
}

impl std::error::Error for ScriptError {}

/// How a script ended.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "result", rename_all = "snake_case")]
pub enum Verdict {
    /// It returned `false`: the copy or paste goes ahead.
    Continue,
    /// It returned `true`: the copy is not saved, the paste does not happen.
    Cancel,
    /// It ran to its end without `true` or `false`. Ditto notes an error and carries on
    /// with the clip as the script left it; so does Ditto-RS.
    NotBoolean {
        /// What the script ended with instead.
        found: String,
    },
    /// It failed. The clip is as it was before the script.
    Failed { error: ScriptError },
}

impl Verdict {
    /// What Ditto would keep as the script's last error: empty when it simply returned `false`.
    pub fn message(&self) -> String {
        match self {
            Verdict::Continue => String::new(),
            Verdict::Cancel => "Script returned true, cancelling".into(),
            Verdict::NotBoolean { found } => format!("The script ended with {found}, not with true or false, so nothing was cancelled. End it with return false or return true"),
            Verdict::Failed { error } => error.to_string(),
        }
    }
}

/// One run of one script.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ScriptRun {
    #[serde(flatten)]
    pub verdict: Verdict,
    /// What `print` and `puts` wrote.
    pub output: String,
    pub steps: u64,
    pub millis: u64,
}

/// What the script thread hands back.
struct Executed {
    /// `true` or `false` when the script ended with one of them.
    outcome: Result<Option<bool>, ScriptError>,
    /// What the script ended with when that was not `true` or `false`.
    found: String,
    changes: Option<clip::Changes>,
    output: String,
    steps: u64,
}

/// Run `job` on a thread with room for the deepest script, and turn a crash of the
/// interpreter into an error instead of taking the caller down with it.
fn on_script_thread<T: Send>(job: impl FnOnce() -> T + Send) -> Result<T, ScriptError> {
    std::thread::scope(|scope| {
        let thread = std::thread::Builder::new().name("script".into()).stack_size(STACK_BYTES).spawn_scoped(scope, job);
        match thread {
            Ok(thread) => thread.join().map_err(|_| ScriptError::internal("The script engine stopped unexpectedly. That is a fault in Ditto-RS, not in the script")),
            Err(e) => Err(ScriptError::internal(format!("The script could not be started: {e}"))),
        }
    })
}

/// Parse and run on the current thread (the script thread), which has `stack_room` bytes
/// of stack for the evaluation.
fn execute(source: &str, base: &ScriptClip, env: &ScriptEnv, limits: &Limits, stack_room: usize) -> Executed {
    let program = match parser::parse(source) {
        Ok(program) => program,
        Err(error) => return Executed { outcome: Err(error), found: String::new(), changes: None, output: String::new(), steps: 0 },
    };
    let mut interp = interp::Interp::new(&program, clip::Work::new(base), env, limits, stack_room);
    let result = interp.run();
    let steps = interp.steps();
    let mut found = String::new();
    let outcome = match result {
        Ok(last) => match &*last.get() {
            value::Value::Bool(answer) => Ok(Some(*answer)),
            other => {
                found = other.describe();
                Ok(None)
            }
        },
        Err(fault) => {
            let kind = match fault.kind {
                interp::FaultKind::Limit => ErrorKind::Limit,
                interp::FaultKind::Error(_) => ErrorKind::Runtime,
            };
            Err(ScriptError::new(kind, fault.pos, fault.message))
        }
    };
    let (work, output) = interp.into_parts();
    let changes = outcome.is_ok().then(|| work.finish());
    drop(program);
    // Whatever the script tied into a ring is taken apart; nothing of it may outlive the run.
    value::sweep();
    value::set_limit(usize::MAX);
    debug_assert_eq!(value::live_bytes(), 0, "a value of the script outlived its run");
    Executed { outcome, found, changes, output, steps }
}

/// Check that `source` can be read as a script, without running it.
pub fn check(source: &str) -> Result<(), ScriptError> {
    on_script_thread(|| parser::parse(source).map(|_| ()))?
}

/// Run `source` for `clip`. What the script did to the clip is applied when it ran to its
/// end, whatever it returned; a script that failed leaves the clip untouched.
pub fn run(source: &str, clip: &mut ScriptClip, env: &ScriptEnv, limits: &Limits) -> ScriptRun {
    let started = Instant::now();
    let base: &ScriptClip = clip;
    let executed = on_script_thread(|| execute(source, base, env, limits, STACK_ROOM));
    let millis = u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX);
    let executed = match executed {
        Ok(executed) => executed,
        Err(error) => return ScriptRun { verdict: Verdict::Failed { error }, output: String::new(), steps: 0, millis },
    };
    if let Some(changes) = executed.changes {
        clip.apply(changes);
    }
    let verdict = match executed.outcome {
        Ok(Some(true)) => Verdict::Cancel,
        Ok(Some(false)) => Verdict::Continue,
        Ok(None) => Verdict::NotBoolean { found: executed.found },
        Err(error) => Verdict::Failed { error },
    };
    ScriptRun { verdict, output: executed.output, steps: executed.steps, millis }
}

// ---- copy and paste -------------------------------------------------------------------

/// The run of one of the user's scripts.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct RunReport {
    pub guid: String,
    pub name: String,
    #[serde(flatten)]
    pub run: ScriptRun,
}

/// A copy as its scripts left it, ready to be saved.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScriptedCopy {
    pub content: ClipContent,
    /// The group a script filed it in (`clip.SetParentId`).
    pub group_id: Option<i64>,
    pub sticky: Option<StickyRequest>,
}

impl ScriptedCopy {
    /// A copy no script touched.
    pub fn plain(content: ClipContent) -> Self {
        Self { content, group_id: None, sticky: None }
    }
}

#[cfg(feature = "store")]
impl From<StickyRequest> for crate::store::StickyOp {
    fn from(request: StickyRequest) -> Self {
        match request {
            StickyRequest::Top => crate::store::StickyOp::Top,
            StickyRequest::Last => crate::store::StickyOp::Last,
            StickyRequest::ReplaceTop => crate::store::StickyOp::ReplaceTop,
        }
    }
}

#[cfg(feature = "store")]
impl ScriptedCopy {
    /// Save the copy the way Ditto's `CClip::AddToDB` does after its scripts: into the group
    /// a script chose, and sticky if one asked for that. As in Ditto, a clip that goes into
    /// a group is not looked up among the clips already saved, and a copy that turns out
    /// to be saved already is not made sticky.
    pub fn save(&self, store: &mut crate::store::Store, options: &crate::store::AddOptions) -> crate::Result<crate::store::AddOutcome> {
        use crate::store::{AddOutcome, DuplicatePolicy, ListScope};
        let mut options = options.clone();
        let mut group = self.group_id;
        let saved = match group {
            None => store.add_clip(&self.content, &options)?,
            Some(id) => {
                let grouped = crate::store::AddOptions { group_id: Some(id), duplicates: DuplicatePolicy::Allow, ..options.clone() };
                match store.add_clip(&self.content, &grouped) {
                    Ok(saved) => saved,
                    // The group went away since the script looked: the copy must not be lost with it.
                    Err(e) => {
                        log::warn!("could not save the copy in group {id} ({e}); saving it in the main list");
                        group = None;
                        options.group_id = None;
                        // The first attempt has counted the copy already.
                        options.count_as_copy = false;
                        store.add_clip(&self.content, &options)?
                    }
                }
            }
        };
        if let (AddOutcome::Inserted(id), Some(sticky)) = (saved, self.sticky) {
            let scope = group.map_or(ListScope::Main, ListScope::Group);
            if let Err(e) = store.set_sticky(id, sticky.into(), scope) {
                log::warn!("could not make clip {id} sticky: {e}");
            }
        }
        Ok(saved)
    }
}

/// What the copy scripts made of one copy.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CopyRun {
    /// `None`: the copy is not saved, because a script returned `true` or because the
    /// scripts left nothing of it.
    pub copy: Option<ScriptedCopy>,
    /// One for every script that ran, in order.
    pub reports: Vec<RunReport>,
}

/// Run the active copy scripts on a copy, in list order (Ditto: `CClip::LoadFromClipboard`).
/// `description_chars` is the user's "characters shown in the list".
pub fn run_copy_scripts(scripts: &Scripts, content: ClipContent, env: &ScriptEnv, description_chars: usize, limits: &Limits) -> CopyRun {
    let mut clip = ScriptClip::new(content, description_chars);
    let mut reports = Vec::new();
    for item in scripts.copy_scripts() {
        let run = run(&item.script, &mut clip, env, limits);
        let cancelled = run.verdict == Verdict::Cancel;
        reports.push(RunReport { guid: item.guid.clone(), name: item.name.clone(), run });
        if cancelled {
            return CopyRun { copy: None, reports };
        }
    }
    let (group_id, sticky) = (clip.group_id(), clip.sticky());
    let content = clip.into_content();
    // Ditto would save an entry without any data; there is nothing to show or paste of it.
    let copy = (!content.is_empty()).then_some(ScriptedCopy { content, group_id, sticky });
    CopyRun { copy, reports }
}

/// What a paste script made of what was about to be pasted.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PasteRun {
    /// `None`: the script returned `true`, so nothing is pasted.
    pub content: Option<ClipContent>,
    pub report: RunReport,
}

/// Run the paste script the user chose on what is about to go to the clipboard
/// (Ditto: `COleClipSource::DoImmediateRender`).
pub fn run_paste_script(script: &ScriptItem, content: ClipContent, env: &ScriptEnv, description_chars: usize, limits: &Limits) -> PasteRun {
    let mut clip = ScriptClip::new(content, description_chars);
    let run = run(&script.script, &mut clip, env, limits);
    let cancelled = run.verdict == Verdict::Cancel;
    let report = RunReport { guid: script.guid.clone(), name: script.name.clone(), run };
    PasteRun { content: (!cancelled).then(|| clip.into_content()), report }
}

// ---- trying a script out --------------------------------------------------------------

/// The sample clip of the editor's Test area (Ditto: the "Sample Input" of its script dialog).
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(default)]
pub struct TestSample {
    /// The text of the sample clip.
    pub input: String,
    /// The app and window title the copy is pretended to come from.
    pub app: String,
    pub title: String,
    /// Try it as a paste script: no app, no title, and groups and sticky requests do nothing.
    pub paste: bool,
    /// Formats the sample clip has besides its text.
    pub html: bool,
    pub rtf: bool,
    pub image: bool,
    pub files: bool,
    /// The groups `clip.SetParentId` may choose.
    pub group_ids: Vec<i64>,
}

/// What trying a script out gave.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct TestReport {
    #[serde(flatten)]
    pub run: ScriptRun,
    /// The text of the clip after the script; `None` when it has no text left.
    pub text: Option<String>,
    /// The formats the clip has after the script, by their Windows names.
    pub formats: Vec<String>,
    pub formats_before: Vec<String>,
    pub group_id: Option<i64>,
    pub sticky: Option<StickyRequest>,
}

impl TestSample {
    /// The clip the sample describes. The formats besides the text are small stand-ins.
    pub fn clip(&self) -> ScriptClip {
        // Without any text the sample is a clip of the other formats alone; with nothing
        // at all it is the empty text, as in Ditto's dialog.
        let others = self.html || self.rtf || self.image || self.files;
        let mut content = if self.input.is_empty() && others { ClipContent::new() } else { ClipContent::from_text(self.input.as_str()) };
        if self.html {
            let escaped = self.input.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;");
            content.set(formats::HTML, format!("<p>{escaped}</p>").into_bytes());
        }
        if self.rtf {
            content.set(formats::RTF, b"{\\rtf1\\ansi sample}".to_vec());
        }
        if self.image {
            let picture = image::DynamicImage::ImageRgba8(image::RgbaImage::from_pixel(64, 48, image::Rgba([90, 87, 214, 255])));
            if let Ok(png) = crate::imaging::encode_png(&picture) {
                content.set(formats::PNG, png);
            }
        }
        if self.files {
            content.set_files(&["/home/sample/report.txt".to_string(), "/home/sample/photo.png".to_string()]);
        }
        let mut clip = ScriptClip::new(content, 500);
        // Ditto's dialog makes the sample input the description as well.
        clip.set_description(crate::text::truncate_chars(&self.input, 500));
        clip
    }
}

/// Run a script against a sample clip, for the editor's Test area.
pub fn test_script(source: &str, sample: &TestSample, limits: &Limits) -> TestReport {
    let mut clip = sample.clip();
    let formats_before = clip.format_names().into_iter().map(String::from).collect();
    let env = if sample.paste { ScriptEnv::for_paste() } else { ScriptEnv::for_copy(Some(&sample.app), Some(&sample.title), sample.group_ids.clone()) };
    let run = run(source, &mut clip, &env, limits);
    TestReport {
        run,
        text: clip.content().text().map(String::from),
        formats: clip.format_names().into_iter().map(String::from).collect(),
        formats_before,
        group_id: clip.group_id(),
        sticky: clip.sticky(),
    }
}
