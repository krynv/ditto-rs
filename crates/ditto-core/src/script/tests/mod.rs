//! Tests of the language, of Ditto's functions and of whole scripts, all through the same
//! door the app uses: a script's text goes in, a verdict and a clip come out.

mod custom_formats;
mod ditto_api;
mod flows;
mod language;
mod library;
mod limits;

use chrono::NaiveDate;

use super::*;
use crate::model::tests::tiny_png;

/// A Wednesday afternoon, an hour east of Greenwich, in a browser.
fn env() -> ScriptEnv {
    let now = NaiveDate::from_ymd_opt(2024, 3, 6).unwrap().and_hms_opt(14, 5, 9).unwrap();
    ScriptEnv { active_app: "chrome.exe".into(), active_app_title: "Inbox - Mail".into(), group_ids: vec![3, 7], now: Some((now, 3600)) }
}

/// Limits small enough for the test of a runaway script to be quick.
fn tight() -> Limits {
    Limits { max_steps: 200_000, max_millis: 10_000, max_call_depth: 50, max_memory_bytes: 4 * 1024 * 1024, max_output_bytes: 4096 }
}

struct Ran {
    verdict: Verdict,
    clip: ScriptClip,
    output: String,
}

fn run_with(source: &str, clip: ScriptClip, limits: &Limits) -> Ran {
    let mut clip = clip;
    let run = run(source, &mut clip, &env(), limits);
    if let Verdict::Failed { error } = &run.verdict {
        assert_ne!(error.kind, ErrorKind::Internal, "{source}\n=> {error}");
    }
    Ran { verdict: run.verdict, clip, output: run.output }
}

fn run_clip(source: &str, clip: ScriptClip) -> Ran {
    run_with(source, clip, &Limits::default())
}

fn text_clip(text: &str) -> ScriptClip {
    ScriptClip::new(ClipContent::from_text(text), 500)
}

fn run_text(source: &str, text: &str) -> Ran {
    run_clip(source, text_clip(text))
}

/// A clip with every format Ditto-RS keeps.
fn rich() -> ScriptClip {
    let content = ClipContent::from_text("Hello, World")
        .with(formats::HTML, b"<b>Hello</b>, World".to_vec())
        .with(formats::RTF, b"{\\rtf1 Hello, World}".to_vec())
        .with(formats::PNG, tiny_png())
        .with(formats::FILES, b"/tmp/a.txt\n/tmp/b.txt".to_vec());
    ScriptClip::new(content, 500)
}

/// What a script prints. It must run to its end.
fn out(source: &str) -> String {
    let ran = run_text(source, "sample");
    if let Verdict::Failed { error } = &ran.verdict {
        panic!("{source}\n=> {error}");
    }
    ran.output.trim_end_matches('\n').to_string()
}

/// The text `to_string` gives for an expression.
fn show(expression: &str) -> String {
    out(&format!("print({expression})"))
}

/// The error a script stops with.
fn fails(source: &str) -> ScriptError {
    match run_text(source, "sample").verdict {
        Verdict::Failed { error } => error,
        other => panic!("{source}\n=> did not fail: {other:?}"),
    }
}

fn fails_with(source: &str, part: &str) -> ScriptError {
    let error = fails(source);
    assert!(error.message.contains(part), "{source}\n=> {error}\n   (expected: {part})");
    error
}

fn verdict(source: &str) -> Verdict {
    run_text(source, "sample").verdict
}
