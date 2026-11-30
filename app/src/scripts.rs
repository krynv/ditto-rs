//! Scripts (Ditto: "On Copy Scripts" and "On Paste Scripts"): run the user's scripts on a
//! copy before it is saved and on a paste before it reaches the clipboard, remember how the
//! last run of each went, and serve the script editor of the options window.
//!
//! The scripts themselves, their language and what they may do to a clip are in
//! `ditto_core::script`. Whatever a script does, the copy or the paste it runs for goes
//! ahead: a script that fails or is stopped changes nothing, and the failure is kept here
//! for the options window to show.

use std::collections::HashMap;
use std::sync::Mutex;

use ditto_core::i18n::Translator;
use ditto_core::model::ClipContent;
use ditto_core::script::{self, Limits, PasteRun, RunReport, ScriptEnv, ScriptError, ScriptedCopy, Scripts, TestReport, TestSample, Verdict};
use ditto_core::settings::Settings;
use ditto_platform::window_title;
use serde::Serialize;
use tauri::{AppHandle, Emitter, Manager};

use crate::state::state;

/// Sent to the windows when a script has run for a copy or a paste.
pub const EVENT_SCRIPTS_RAN: &str = "scripts-ran";

/// The most of a script's `print` output that is kept with its last run.
const KEPT_OUTPUT_CHARS: usize = 4000;

/// What set a script off.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Trigger {
    Copy,
    Paste,
}

/// How the last run of a script went.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct LastRun {
    /// When, in milliseconds since the Unix epoch.
    pub at: i64,
    pub on: Trigger,
    /// What Ditto keeps as the script's last error: empty when it simply returned `false`.
    pub message: String,
    #[serde(flatten)]
    pub report: RunReport,
}

/// The last run of every script that has run since Ditto-RS started, by the script's identity.
#[derive(Default)]
pub struct ScriptState {
    last: Mutex<HashMap<String, LastRun>>,
}

impl ScriptState {
    fn record(&self, on: Trigger, at: i64, reports: Vec<RunReport>) {
        let mut last = self.last.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        for mut report in reports {
            if report.run.output.chars().count() > KEPT_OUTPUT_CHARS {
                report.run.output = report.run.output.chars().take(KEPT_OUTPUT_CHARS).chain("\n[more output is not shown]\n".chars()).collect();
            }
            let message = report.run.verdict.message();
            last.insert(report.guid.clone(), LastRun { at, on, message, report });
        }
    }

    /// The last runs of the scripts that still exist; those of deleted scripts are dropped.
    fn status(&self, scripts: &Scripts) -> HashMap<String, LastRun> {
        let mut last = self.last.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        last.retain(|guid, _| scripts.on_copy.iter().chain(&scripts.on_paste).any(|item| item.guid == *guid));
        last.clone()
    }
}

pub fn init(app: &AppHandle) {
    app.manage(ScriptState::default());
}

/// Write the runs to the log as Ditto does, keep them for the options window and tell it.
fn record(app: &AppHandle, on: Trigger, reports: Vec<RunReport>) {
    if reports.is_empty() {
        return;
    }
    let what = if on == Trigger::Copy { "copy" } else { "paste" };
    for report in &reports {
        match &report.run.verdict {
            Verdict::Continue => log::debug!("{what} script \"{}\" returned false ({} steps, {} ms)", report.name, report.run.steps, report.run.millis),
            Verdict::Cancel => log::info!("{what} script \"{}\" returned true: the {what} is cancelled", report.name),
            other => log::warn!("{what} script \"{}\": {}", report.name, other.message()),
        }
    }
    if let Some(scripts) = app.try_state::<ScriptState>() {
        scripts.record(on, chrono::Utc::now().timestamp_millis(), reports);
    }
    let _ = app.emit(EVENT_SCRIPTS_RAN, ());
}

/// Whether a copy script that will run asks for the title of the window in front. It is only
/// read then: on macOS the answer comes from the app in front itself.
fn wants_title(scripts: &Scripts) -> bool {
    scripts.copy_scripts().any(|item| item.script.contains("GetActiveAppTitle"))
}

fn group_ids(app: &AppHandle) -> Vec<i64> {
    match state(app).store().groups() {
        Ok(groups) => groups.into_iter().map(|group| group.id).collect(),
        Err(e) => {
            log::warn!("could not list the groups for the scripts: {e}");
            Vec::new()
        }
    }
}

/// Run the copy scripts on a copy that is about to be saved (Ditto: `CClip::LoadFromClipboard`).
/// `None`: a script returned `true`, or the scripts left nothing of the copy; it is not saved.
pub fn on_copy(app: &AppHandle, settings: &Settings, content: ClipContent, source_app: Option<&str>) -> Option<ScriptedCopy> {
    if settings.scripts.copy_scripts().next().is_none() {
        return Some(ScriptedCopy::plain(content));
    }
    let title = if wants_title(&settings.scripts) { window_title::foreground_window_title() } else { None };
    // The history is not locked while the scripts run.
    let env = ScriptEnv::for_copy(source_app, title.as_deref(), group_ids(app));
    let run = script::run_copy_scripts(&settings.scripts, content, &env, settings.description_chars as usize, &Limits::default());
    record(app, Trigger::Copy, run.reports);
    if run.copy.is_none() {
        log::info!("not saving a copy made in {source_app:?} (a copy script)");
    }
    run.copy
}

/// What the run of a paste script means for the paste: what to paste, or why nothing is.
fn paste_outcome(tr: &Translator, run: &PasteRun) -> Result<ClipContent, String> {
    match &run.content {
        // Ditto's wording for a paste that did not happen, with the reason it keeps for a
        // script that returned true. The reason is the script engine's own and stays as it is.
        None => Err(tr.t_with("Paste Error - {reason}", &[("reason", &run.report.run.verdict.message())])),
        Some(content) if content.is_empty() => Err(tr.t_with("Paste Error - the script \"{name}\" left nothing to paste", &[("name", &run.report.name)])),
        Some(content) => Ok(content.clone()),
    }
}

/// Run the paste script chosen from the Special Paste menu on what is about to be pasted
/// (Ditto: `COleClipSource::DoImmediateRender`). Without a script, or with one that is no
/// longer there, the content is pasted as it is.
pub fn on_paste(app: &AppHandle, settings: &Settings, guid: Option<&str>, content: ClipContent) -> Result<ClipContent, String> {
    let Some(item) = guid.and_then(|guid| settings.scripts.paste_script(guid)) else {
        return Ok(content);
    };
    let run = script::run_paste_script(item, content, &ScriptEnv::for_paste(), settings.description_chars as usize, &Limits::default());
    let outcome = paste_outcome(&Translator::new(&settings.language), &run);
    record(app, Trigger::Paste, vec![run.report]);
    outcome
}

// ---- commands of the options window -----------------------------------------------------

/// Try a script on a sample clip (the "Run" button of Ditto's script editor). Async so that a
/// script that runs to its time limit does not hold up the window.
#[tauri::command(rename_all = "snake_case")]
pub async fn test_script(app: AppHandle, source: String, sample: TestSample) -> TestReport {
    // The groups that exist, so that clip.SetParentId answers as it would on a real copy.
    let sample = TestSample { group_ids: group_ids(&app), ..sample };
    script::test_script(&source, &sample, &Limits::default())
}

/// Whether a script can be read, without running it: `null`, or the error and its place.
#[tauri::command(rename_all = "snake_case")]
pub async fn check_script(source: String) -> Option<ScriptError> {
    script::check(&source).err()
}

/// How the last run of each script went, by the script's `guid`.
#[tauri::command(rename_all = "snake_case")]
pub fn script_status(app: AppHandle) -> HashMap<String, LastRun> {
    let scripts = state(&app).settings().scripts;
    app.try_state::<ScriptState>().map(|kept| kept.status(&scripts)).unwrap_or_default()
}

/// The short reference shown beside the script editor.
#[tauri::command(rename_all = "snake_case")]
pub fn script_reference() -> script::Reference {
    script::reference()
}

#[cfg(test)]
mod tests {
    use ditto_core::formats;
    use ditto_core::script::{ScriptItem, ScriptRun};
    use ditto_core::store::{AddOptions, ListQuery, ListScope, Store};

    use super::*;

    fn item(name: &str, source: &str) -> ScriptItem {
        ScriptItem { active: true, name: name.into(), script: source.into(), guid: format!("guid-{name}"), ..ScriptItem::default() }
    }

    fn report(guid: &str, verdict: Verdict, output: &str) -> RunReport {
        RunReport { guid: guid.into(), name: guid.to_uppercase(), run: ScriptRun { verdict, output: output.into(), steps: 3, millis: 1 } }
    }

    fn paste_with(source: &str, content: ClipContent) -> Result<ClipContent, String> {
        let run = script::run_paste_script(&item("p", source), content, &ScriptEnv::for_paste(), 500, &Limits::default());
        paste_outcome(&Translator::new("en"), &run)
    }

    #[test]
    fn the_last_run_of_each_script_is_kept() {
        let kept = ScriptState::default();
        let scripts = Scripts { on_copy: vec![item("a", "return false"), item("b", "return true")], on_paste: vec![item("c", "x")] };
        assert!(kept.status(&scripts).is_empty());
        kept.record(Trigger::Copy, 1000, vec![report("guid-a", Verdict::Continue, "printed\n"), report("guid-b", Verdict::Cancel, "")]);
        kept.record(Trigger::Paste, 2000, vec![report("guid-c", Verdict::NotBoolean { found: "the int 1".into() }, "")]);
        let status = kept.status(&scripts);
        assert_eq!(status.len(), 3);
        assert_eq!((status["guid-a"].at, status["guid-a"].on, status["guid-a"].message.as_str()), (1000, Trigger::Copy, ""));
        assert_eq!(status["guid-a"].report.run.output, "printed\n");
        assert_eq!(status["guid-b"].message, "Script returned true, cancelling");
        assert_eq!(status["guid-c"].on, Trigger::Paste);
        assert!(status["guid-c"].message.contains("not with true or false"));
        // A later run takes the place of the earlier one.
        let error = ScriptError { kind: script::ErrorKind::Runtime, message: "Can not find object: x".into(), line: 2, column: 5 };
        kept.record(Trigger::Copy, 3000, vec![report("guid-a", Verdict::Failed { error }, "")]);
        let status = kept.status(&scripts);
        assert_eq!((status["guid-a"].at, status["guid-a"].message.as_str()), (3000, "Line 2, column 5: Can not find object: x"));
        // What the interface is sent.
        let json = serde_json::to_value(&status["guid-a"]).unwrap();
        assert_eq!(json["on"], "copy");
        assert_eq!(json["result"], "failed");
        assert_eq!(json["error"]["line"], 2);
        assert_eq!(json["name"], "GUID-A");
        // The runs of scripts that were deleted are forgotten.
        let fewer = Scripts { on_copy: vec![item("b", "return true")], on_paste: vec![] };
        assert_eq!(kept.status(&fewer).keys().collect::<Vec<_>>(), vec!["guid-b"]);
        assert_eq!(kept.status(&scripts).len(), 1);
    }

    #[test]
    fn a_long_output_is_not_kept_whole() {
        let kept = ScriptState::default();
        let scripts = Scripts { on_copy: vec![item("a", "return false")], on_paste: vec![] };
        kept.record(Trigger::Copy, 1, vec![report("guid-a", Verdict::Continue, &"é".repeat(50_000))]);
        let output = &kept.status(&scripts)["guid-a"].report.run.output;
        assert!(output.chars().count() < KEPT_OUTPUT_CHARS + 40 && output.ends_with("[more output is not shown]\n"), "{} characters", output.chars().count());
    }

    #[test]
    fn the_window_title_is_asked_for_only_when_a_script_that_runs_wants_it() {
        let mut scripts = Scripts { on_copy: vec![item("a", "return clip.GetActiveApp() == \"x\"")], on_paste: vec![item("p", "clip.GetActiveAppTitle()")] };
        assert!(!wants_title(&scripts));
        scripts.on_copy.push(item("b", "return clip.GetActiveAppTitle().find(\"Private\") != -1"));
        assert!(wants_title(&scripts));
        scripts.on_copy[1].active = false;
        assert!(!wants_title(&scripts));
        assert!(!wants_title(&Scripts::default()));
    }

    #[test]
    fn a_paste_script_changes_cancels_or_leaves_the_paste() {
        let rich = ClipContent::from_text("hi").with(formats::HTML, b"<b>hi</b>".to_vec());
        assert_eq!(paste_with("clip.SetAsciiString(clip.GetAsciiString() + \"!\")\nreturn false", rich.clone()), Ok(ClipContent::from_text("hi!")));
        assert_eq!(paste_with("return true", rich.clone()), Err("Paste Error - Script returned true, cancelling".into()));
        // A script that fails or never ends pastes the clip as it was.
        assert_eq!(paste_with("clip.SetAsciiString(\"half\")\nnothing()", rich.clone()), Ok(rich.clone()));
        assert_eq!(paste_with("while (true) { }", rich.clone()), Ok(rich.clone()));
        assert_eq!(paste_with("clip.RemoveFormat(\"HTML Format\")", rich.clone()), Ok(ClipContent::from_text("hi")));
        let nothing = paste_with("clip.RemoveFormat(\"HTML Format\")\nclip.RemoveFormat(\"CF_TEXT\")\nclip.RemoveFormat(\"CF_UNICODETEXT\")\nreturn false", rich);
        assert_eq!(nothing, Err("Paste Error - the script \"p\" left nothing to paste".into()));
    }

    /// The copy path as `capture.rs` runs it, with the history in memory.
    fn copy(store: &mut Store, settings: &Settings, content: ClipContent, app_name: Option<&str>) -> (Option<i64>, Vec<RunReport>) {
        let groups = store.groups().unwrap().into_iter().map(|group| group.id).collect();
        let env = ScriptEnv::for_copy(app_name, Some("A Window"), groups);
        let run = script::run_copy_scripts(&settings.scripts, content, &env, settings.description_chars as usize, &Limits::default());
        let options = AddOptions { description_chars: settings.description_chars as usize, source_app: app_name.map(String::from), ..AddOptions::default() };
        (run.copy.map(|copy| copy.save(store, &options).unwrap().id()), run.reports)
    }

    fn descriptions(store: &Store, scope: ListScope) -> Vec<String> {
        store.list(&ListQuery { scope, include_grouped: false, search: None, offset: 0, limit: 50 }).unwrap().items.into_iter().map(|clip| clip.description).collect()
    }

    #[test]
    fn copies_go_through_the_scripts_of_the_settings_on_their_way_into_the_history() {
        let mut store = Store::open_in_memory().unwrap();
        let links = store.create_group("Links", None).unwrap();
        let mut settings = Settings::default();
        settings.scripts.on_copy = vec![
            item("no passwords", "return clip.GetActiveApp() == \"keepassxc\""),
            item("broken", "this is not a script"),
            item("trim", "var text = clip.GetAsciiString()\nif (text.trim() != text) { clip.SetAsciiString(text.trim()) }\nreturn false"),
            item("links", &format!("if (clip.AsciiTextMatchesRegex(\"https?://\\\\S+\") == 1) {{ clip.SetParentId({links}) }}\nreturn false")),
            ScriptItem { active: false, ..item("off", "return true") },
        ];
        settings.normalize();

        let (saved, reports) = copy(&mut store, &settings, ClipContent::from_text("hunter2"), Some("KeePassXC"));
        assert_eq!((saved, reports.len()), (None, 1), "the first script cancels the copy and the others do not run");

        let rich = ClipContent::from_text("  some words \n").with(formats::HTML, b"<p>some words</p>".to_vec());
        let (saved, reports) = copy(&mut store, &settings, rich, Some("Safari"));
        assert_eq!(reports.len(), 4, "every active script ran: {reports:?}");
        assert!(matches!(reports[1].run.verdict, Verdict::Failed { .. }), "the broken script failed and nothing was lost");
        assert_eq!(store.content(saved.unwrap()).unwrap(), ClipContent::from_text("some words"));

        let (saved, _) = copy(&mut store, &settings, ClipContent::from_text("https://example.com/page"), Some("Safari"));
        assert_eq!(store.summary(saved.unwrap()).unwrap().group_id, Some(links));
        assert_eq!(descriptions(&store, ListScope::Group(links)), vec!["https://example.com/page"]);
        assert_eq!(descriptions(&store, ListScope::Main), vec!["some words"]);

        // Without scripts the history is filled exactly as before.
        let (saved, reports) = copy(&mut store, &Settings::default(), ClipContent::from_text("  untouched  "), Some("KeePassXC"));
        assert!(reports.is_empty());
        assert_eq!(store.content(saved.unwrap()).unwrap().text(), Some("  untouched  "));
    }
}
