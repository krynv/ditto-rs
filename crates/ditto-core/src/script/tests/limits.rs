//! A script is untrusted text. Whatever it does, it ends, in bounded time and memory, with
//! an error that says where; and it reaches nothing outside its clip.

use std::time::{Duration, Instant};

use super::*;

/// The error of a script that must be stopped by one of the limits.
fn stopped(source: &str, limits: &Limits) -> ScriptError {
    let ran = run_with(source, text_clip("sample"), limits);
    match ran.verdict {
        Verdict::Failed { error } => {
            assert_eq!(error.kind, ErrorKind::Limit, "{source}\n=> {error}");
            assert!(error.message.starts_with("The script was stopped"), "{source}\n=> {error}");
            assert!(error.line >= 1 && error.column >= 1, "{source}\n=> {error}");
            error
        }
        other => panic!("{source}\n=> was not stopped: {other:?}"),
    }
}

/// Plenty of steps and time, little memory.
fn little_memory() -> Limits {
    Limits { max_steps: 50_000_000, max_millis: 60_000, max_memory_bytes: 1024 * 1024, ..Limits::default() }
}

#[test]
fn a_script_that_never_ends_is_stopped_by_its_step_budget() {
    for source in [
        "while (true) { }",
        "for (;;) { }",
        "var i = 0\nwhile (i >= 0) { i = 1 }",
        "def f() { while (true) { } }\nf()",
        "var s = \"\"\nwhile (true) { s = \"x\" }",
        "while (true) { try { throw(1) } catch (e) { } }",
        "while (true) { clip.GetAsciiString() }",
        "var f = fun() { for (;;) { } }\nf()",
        "for (var i = 0; i < 10; --i) { }",
        "while (true) { for (x : [1, 2, 3]) { continue } }",
        "for_each([1, 2, 3], fun(x) { while (true) { } })",
    ] {
        let error = stopped(source, &tight());
        assert!(error.message.contains("stopped after 200,000 steps: it may be going round in circles"), "{source}\n=> {error}");
    }
    for (steps, written) in [(1, "1 step"), (999, "999 steps"), (1000, "1,000 steps"), (12_345, "12,345 steps")] {
        let error = stopped("while (true) { }", &Limits { max_steps: steps, ..tight() });
        assert!(error.message.contains(&format!("stopped after {written}:")), "{error}");
    }
    // The steps are counted, and a script that ends in time is told how many it took.
    let mut clip = text_clip("x");
    let counted = run("var n = 0\nfor (var i = 0; i < 100; ++i) { n += i }\nreturn false", &mut clip, &env(), &tight());
    assert_eq!(counted.verdict, Verdict::Continue);
    assert!(counted.steps > 300 && counted.steps < 5000, "{} steps", counted.steps);
    // Work inside one built-in function is counted too, by the length of what it works on.
    let long = "var s = \"0123456789abcdef\"\nfor (var i = 0; i < 12; ++i) { s += s }\nvar n = 0\nwhile (true) { n += s.find(\"nowhere\").to_string().size() }";
    let mut clip = text_clip("x");
    let searched = run(long, &mut clip, &env(), &tight());
    assert!(matches!(&searched.verdict, Verdict::Failed { error } if error.kind == ErrorKind::Limit), "{:?}", searched.verdict);
}

#[test]
fn a_script_that_takes_too_long_is_stopped_by_the_clock() {
    let limits = Limits { max_steps: u64::MAX, max_millis: 40, ..Limits::default() };
    let started = Instant::now();
    let error = stopped("var n = 0\nwhile (true) { ++n }", &limits);
    assert!(error.message.contains("stopped after 40 ms: it took too long"), "{error}");
    assert!(started.elapsed() < Duration::from_secs(10), "it took {:?}", started.elapsed());
    // No time at all: stopped before much is done, and still without a crash.
    let limits = Limits { max_steps: u64::MAX, max_millis: 0, ..Limits::default() };
    stopped("var n = 0\nwhile (true) { ++n }", &limits);
    // The defaults stop a runaway script in about a second.
    let started = Instant::now();
    let mut clip = text_clip("x");
    let run = run("while (true) { }", &mut clip, &env(), &Limits::default());
    assert!(matches!(&run.verdict, Verdict::Failed { error } if error.kind == ErrorKind::Limit), "{:?}", run.verdict);
    assert!(started.elapsed() < Duration::from_secs(20), "it took {:?}", started.elapsed());
    assert_eq!(clip, text_clip("x"));
    // A limit too large for the clock means no limit, not a crash.
    let limits = Limits { max_millis: u64::MAX, ..tight() };
    assert_eq!(run_with("return true", text_clip("x"), &limits).verdict, Verdict::Cancel);
    // The clock is looked at however the steps are counted: here they come many at a time.
    let limits = Limits { max_steps: u64::MAX, max_millis: 40, ..Limits::default() };
    let jumps = "var s = \"0123456789abcdef\"\nfor (var i = 0; i < 8; ++i) { s += s }\nvar n = 0\nwhile (true) { n += s.find(\"nowhere\").to_string().size() }";
    let error = stopped(jumps, &limits);
    assert!(error.message.contains("stopped after 40 ms"), "{error}");
    // So it is before every regular expression is made ready, which takes a while for a
    // large one: here each is new, and too large in the end, so none is ever kept.
    let patterns = "var i = 0\nwhile (true) {\n    ++i\n    try { clip.AsciiTextMatchesRegex(\"[ab]{\" + to_string(20000 + i) + \"}[cd]{30000}\") } catch (e) { }\n}";
    let started = Instant::now();
    let error = stopped(patterns, &limits);
    assert!(error.message.contains("stopped after 40 ms"), "{error}");
    assert!(started.elapsed() < Duration::from_secs(10), "it took {:?}", started.elapsed());
}

#[test]
fn a_regular_expression_that_takes_too_long_is_given_up_on() {
    // Sixteen characters of pattern that keep a thousand possibilities open at every
    // character of the text: seconds of work over a text of this length. A search cannot
    // be interrupted, so it is left to finish by itself while the script is stopped in time.
    let mut state = 12345u32;
    let mut text: String = (0..300_000)
        .map(|_| {
            state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            if state >> 31 == 0 { 'a' } else { 'b' }
        })
        .collect();
    text.push_str(&"b".repeat(2000));
    let long = ScriptClip::new(ClipContent::from_text(text.as_str()).with(formats::HTML, b"<p>a and b</p>".to_vec()), 500);
    let limits = Limits { max_millis: 80, ..Limits::default() };
    let started = Instant::now();
    let ran = run_with("clip.RemoveFormat(\"HTML Format\")\nreturn clip.AsciiTextMatchesRegex(\"[ab]*a[ab]{1000}\") == 1", long.clone(), &limits);
    let Verdict::Failed { error } = &ran.verdict else { panic!("it was not stopped: {:?}", ran.verdict) };
    assert_eq!((error.kind, error.line), (ErrorKind::Limit, 2));
    assert_eq!(error.message, "The script was stopped after 80 ms: the regular expression took too long over this text");
    assert!(started.elapsed() < Duration::from_secs(5), "it took {:?}", started.elapsed());
    assert_eq!(ran.clip, long, "and the clip is as it was");
    // The same pattern over a short text is no trouble, and neither is an ordinary pattern
    // over a long one.
    assert_eq!(run_text("print(clip.AsciiTextMatchesRegex(\"[ab]*a[ab]{1000}\"))", "abba").output, "0\n");
    let words = format!("{} needle {}", "hay ".repeat(60_000), "hay ".repeat(60_000));
    let stack = ScriptClip::new(ClipContent::from_text(words.as_str()), 500);
    let ran = run_clip("print(clip.AsciiTextMatchesRegex(\"[\\\\s\\\\S]*needle[\\\\s\\\\S]*\"))\nprint(clip.AsciiTextMatchesRegex(\"(hay )+\"))\nclip.AsciiTextReplaceRegex(\"hay \", \"\")\nprint(clip.DescriptionMatchesRegex(\"(hay )+\"))\nreturn false", stack);
    assert_eq!((ran.verdict, ran.output.as_str()), (Verdict::Continue, "1\n0\n1\n"));
    assert_eq!(ran.clip.content().text(), Some(" needle "));
}

#[test]
fn functions_that_call_themselves_without_end_are_stopped() {
    for source in [
        "def f(n) { return f(n + 1) }\nf(0)",
        "def a(n) { return b(n) }\ndef b(n) { return a(n) }\na(1)",
        "def f(n) { return 1 + f(n) }\nf(0)",
        "var f\nf = fun[f](n) { return f(n) }\nf(1)",
        "def f(v) { for_each(v, fun(x) { f([x]) }) }\nf([1])",
        "def f(n) : f(n) { true }\nf(1)",
        "def f(s) { return \"${f(s)}\" }\nf(\"x\")",
        "def f(n) { return n.f() }\n1.f()",
        "def f(n) { try { f(n) } catch (e) { f(n) } }\nf(1)",
        "def f(n) { try { return f(n) } finally { f(n) } }\nf(1)",
    ] {
        let error = stopped(source, &Limits::default());
        assert!(error.message.contains("functions call each other more than 100 deep. Does one call itself without end?"), "{source}\n=> {error}");
    }
    // What is allowed is exactly what the limit says.
    let count = "def count(n) { if (n == 0) { return 0 } return 1 + count(n - 1) }\n";
    assert_eq!(out(&format!("{count}print(count(99))")), "99");
    stopped(&format!("{count}print(count(100))"), &Limits::default());
    let limits = Limits { max_call_depth: 3, ..Limits::default() };
    assert_eq!(run_with(&format!("{count}return count(2) == 2"), text_clip("x"), &limits).verdict, Verdict::Cancel);
    stopped(&format!("{count}count(3)"), &limits);
}

#[test]
fn the_deepest_evaluation_fits_the_stack() {
    // With calls as deep as they like, it is the nesting of evaluation that ends these;
    // none may come anywhere near the end of the stack the script runs on.
    let limits = Limits { max_call_depth: 1_000_000, max_steps: 50_000_000, max_millis: 60_000, ..Limits::default() };
    for source in [
        "def f(n) { return f(n + 1) }\nf(0)",
        "def f(n) { if (n >= 0) { for (x : [1]) { switch (n) { default { try { while (true) { return 1 + (f(n + 1)) } } catch (e) { } } } } } }\nf(0)",
        "def f(v) { for_each(v, fun(x) { f([x]) }) }\nf([1])",
        "def f(v) { return map(v, fun(x) { return filter(f([x]), fun(y) { true }) }) }\nf([1])",
        "def f(s) { return \"${f(s)}\" }\nf(\"x\")",
        "def f(n) : f(n) { true }\nf(1)",
        "def f(a) { return foldl([1], fun(x, y) { f(x) }, 0) }\nf(1)",
        "def f(a) { return [\"k\": [f(a)]] }\nf(1)",
        "def f(a) { return a.f() }\n1.f()",
        "def f(a) { return `+`(1, f(a)) }\nf(1)",
        "def f(a) { var g = f\n return g(a) }\nf(1)",
        "def f(a) { return f(a) ? 1 : 2 }\nf(1)",
        "def f(a) { return !f(a) && true }\nf(1)",
        "def f(c) { return c.SetParentId(f(c)) }\nf(clip)",
        "def f(a) { return contains([1], 1, fun(x, y) { f(x) }) }\nf(1)",
        "def f(a) { return zip_with(fun(x, y) { f(x) }, [1], [2]) }\nf(1)",
        "def f(a) { return any_of([1], fun(x) { f(x) }) }\nf(1)",
        "def f(a) { return take_while([1], fun(x) { f(x) }) }\nf(1)",
        "def f(a) { return reduce([1, 2], fun(x, y) { f(x) }) }\nf(1)",
        "def f(a) { return [1..f(a)] }\nf(1)",
        "def f(a) { var x = [1, 2]\n x[f(a)] = 1 }\nf(1)",
        "def f(a) { var x = 1\n x += f(a) }\nf(1)",
        "var f\nf = fun[f](n) { return f(n) }\nf(1)",
    ] {
        let error = stopped(source, &limits);
        assert!(error.message.contains("its blocks, expressions and function calls are nested too deeply"), "{source}\n=> {error}");
    }
}

#[test]
fn the_stack_itself_is_watched_as_well_as_the_depth() {
    let clip = text_clip("x");
    let env = env();
    let limits = Limits { max_call_depth: 1_000_000, ..Limits::default() };
    let with_room = |source: &str, room: usize| on_script_thread(|| execute(source, &clip, &env, &limits, room)).expect("the engine must not crash");
    let stopped_for_depth = |executed: &Executed| matches!(&executed.outcome, Err(error) if error.kind == ErrorKind::Limit && error.message.contains("nested too deeply"));
    // Without any room nothing runs at all.
    assert!(stopped_for_depth(&with_room("return false", 0)));
    // With little room a function that calls itself is stopped long before the count of
    // levels would stop it: the engine never trusts its own frames to be small.
    let endless = "def f(n) { return f(n + 1) }\nf(0)";
    let (counted, little) = (with_room(endless, STACK_ROOM), with_room(endless, 24 * 1024));
    assert!(stopped_for_depth(&counted) && stopped_for_depth(&little));
    assert!(little.steps < counted.steps / 2, "{} and {} steps", little.steps, counted.steps);
    assert!(counted.changes.is_none() && little.changes.is_none());
}

#[test]
fn deep_nesting_in_the_text_of_a_script_is_an_error_not_a_crash() {
    let nested = |open: &str, middle: &str, close: &str, times: usize| format!("{}{middle}{}", open.repeat(times), close.repeat(times));
    for source in [
        nested("(", "1", ")", 5000),
        nested("[", "1", "]", 5000),
        nested("{ ", "1", " }", 5000),
        nested("if (true) { ", "1", " }", 3000),
        nested("while (true) { ", "break", " }", 3000),
        nested("f(", "1", ")", 5000),
        nested("fun() { ", "1", " }", 3000),
        nested("try { ", "1", " } catch (e) { }", 3000),
        nested("\"${", "1", "}\"", 2000),
        format!("{}true", "!".repeat(20_000)),
        format!("{}1", "- ".repeat(20_000)),
        format!("{}1", "1 + ".repeat(20_000)),
        format!("{}1", "1 ? 2 : ".repeat(5000)),
        format!("\"x\"{}", ".trim()".repeat(10_000)),
        format!("v{}", "[0]".repeat(10_000)),
        format!("x{} 1", " = x =".repeat(5000)),
        "(".repeat(50_000),
        "[".repeat(50_000),
        "{".repeat(50_000),
        ")".repeat(50_000),
        "}".repeat(50_000),
        "def f(".repeat(10_000),
        "\"${".repeat(10_000),
    ] {
        let shown: String = source.chars().take(40).collect();
        let error = check(&source).expect_err(&shown);
        assert_eq!(error.kind, ErrorKind::Syntax, "{shown}\n=> {error}");
        assert!(error.line >= 1, "{shown}\n=> {error}");
        // And running it gives the same answer as checking it.
        let ran = run_with(&source, text_clip("kept"), &tight());
        assert_eq!(ran.verdict, Verdict::Failed { error }, "{shown}");
        assert_eq!(ran.clip, text_clip("kept"));
    }
    // What a person would write is far inside the limits.
    let chain = format!("var total = {}0\nprint(total)", "1 + ".repeat(300));
    assert_eq!(out(&chain), "300");
    let ifs = format!("{}print(\"deep\"){}", "if (true) { ".repeat(60), " }".repeat(60));
    assert_eq!(out(&ifs), "deep");
    // A script may be long, but not without end.
    let long = format!("{}return false", "var x = 1; ".repeat(10)).repeat(1) + &"\n// padding".repeat(40_000);
    let error = check(&long).unwrap_err();
    assert!(error.message.contains("The script is too long"), "{error}");
    let lines = format!("{}return true", "print(\"line\")\n".repeat(5000));
    assert_eq!(run_with(&lines, text_clip("x"), &Limits::default()).verdict, Verdict::Cancel);
}

#[test]
fn deep_values_are_handled_without_a_crash() {
    // A Vector in a Vector in a Vector, five thousand deep: made, copied and thrown away.
    let deep = "var v = []\nfor (var i = 0; i < 5000; ++i) { var w = []\n w.push_back(v)\n v = w }\n";
    assert_eq!(run_with(&format!("{deep}return false"), text_clip("x"), &Limits::default()).verdict, Verdict::Continue);
    let error = stopped(&format!("{deep}print(v)"), &Limits::default());
    assert!(error.message.contains("the value to turn into text is nested too deeply"), "{error}");
    // A copy shares its elements with the original, so the two are seen to be equal at once.
    assert_eq!(run_with(&format!("{deep}var u = v\nreturn u == v"), text_clip("x"), &Limits::default()).verdict, Verdict::Cancel);
    let two = "var v = []\nvar u = []\nfor (var i = 0; i < 5000; ++i) { var w = []\n w.push_back(v)\n v = w\n var x = []\n x.push_back(u)\n u = x }\n";
    let error = stopped(&format!("{two}return u == v"), &Limits::default());
    assert!(error.message.contains("the values to compare are nested too deeply"), "{error}");
    stopped(&format!("{deep}to_string(v)"), &Limits::default());
    stopped(&format!("{deep}\"${{v}}\""), &Limits::default());
    // The same with Maps and with a long chain of functions that hold each other.
    let maps = "var m = Map()\nfor (var i = 0; i < 3000; ++i) { var outer = Map()\n outer[\"in\"] = m\n m = outer }\nreturn false";
    assert_eq!(run_with(maps, text_clip("x"), &Limits::default()).verdict, Verdict::Continue);
    let lambdas = "var f = fun() { 0 }\nfor (var i = 0; i < 3000; ++i) { var g = f\n var h = fun[g]() { g() }\n f = h }\nreturn false";
    assert_eq!(run_with(lambdas, text_clip("x"), &Limits::default()).verdict, Verdict::Continue);
}

#[test]
fn values_that_hold_themselves_are_taken_apart_when_the_script_ends() {
    // Each of these ties a ring that plain counting of references would never free; a value
    // left over after a run stops the script engine in a test build.
    for source in [
        "var v = []\nv.push_back_ref(v)\nreturn false",
        "var v = [1]\nvar w = [v]\nv.push_back_ref(w)\nw.push_back_ref(v)\nreturn false",
        "var m = Map()\nm.insert_ref(Pair(\"self\", m))\nreturn false",
        "var f\nf = fun[f]() { 1 }\nreturn false",
        "var v = []\nvar f = fun[v]() { v.size() }\nv.push_back_ref(f)\nreturn false",
        "var v = []\nv.push_back_ref(v)\nnothing_here()",
        "var v = []\nv.push_back_ref(v)\nwhile (true) { }",
        "global g = []\ng.push_back_ref(g)\nreturn false",
        "def f(v) { v.push_back_ref(v) }\nvar v = []\nf(v)\nreturn true",
        "var r = range([1, 2, 3])\nvar v = [r]\nreturn false",
        "var e\ntry { throw([1, 2]) } catch (x) { e = x }\nreturn false",
    ] {
        let ran = run_with(source, text_clip("x"), &tight());
        if let Verdict::Failed { error } = &ran.verdict {
            assert_ne!(error.kind, ErrorKind::Internal, "{source}\n=> {error}");
        }
    }
    // A ring cannot be printed or compared, and says so instead of going round for ever.
    stopped("var v = []\nv.push_back_ref(v)\nprint(v)", &tight());
    stopped("var v = []\nv.push_back_ref(v)\nvar w = []\nw.push_back_ref(w)\nreturn v == w", &tight());
}

#[test]
fn a_script_cannot_use_memory_without_end() {
    for source in [
        "var s = \"x\"\nwhile (true) { s += s }",
        "var s = \"x\"\nwhile (true) { s = s + s }",
        "var v = []\nwhile (true) { v.push_back(\"some text\") }",
        "var v = [1]\nwhile (true) { v = concat(v, v) }",
        "var m = Map()\nvar i = 0\nwhile (true) { m[to_string(i)] = i\n ++i }",
        "var s = \"aaaaaaaaaa\"\nwhile (true) { s = s.replace(\"a\", \"aaaaaaaaaa\") }",
        "var v = [0]\nv.resize(100000000, 0)",
        "var v = [1..2000000000]",
        "var v = generate_range(0, 100000000)",
        "var s = \"0123456789\"\nwhile (true) { s = \"${s}${s}\" }",
        "var s = \"x\"\nwhile (true) { s += s\n clip.SetAsciiString(s) }",
        "var v = [\"x\"]\nwhile (true) { v = map(concat(v, v), fun(x) { x + x }) }",
        "var s = \"x\"\nwhile (true) { s = join([s, s, s, s], s) }",
        "var s = \"x\"\nwhile (true) { s = to_string([s, s, s]) }",
        "var v = [[]]\nwhile (true) { v = zip(concat(v, v), concat(v, v)) }",
        "def grow(s) { return grow(s + s) }\ngrow(\"0123456789012345678901234567890123456789\")",
        "var s = \"x\"\nwhile (true) { s = s + s\n print(s.size()) }",
    ] {
        let started = Instant::now();
        let error = stopped(source, &little_memory());
        let about_memory = error.message.contains("it needs more memory than the 1 MB a script may use") || error.message.contains("would be larger than a script may make it");
        // A function that calls itself may run out of depth before it runs out of memory.
        assert!(about_memory || source.starts_with("def grow"), "{source}\n=> {error}");
        assert!(started.elapsed() < Duration::from_secs(30), "{source} took {:?}", started.elapsed());
    }
    // Regular expressions cannot blow the text up either.
    let error = stopped("while (true) { clip.AsciiTextReplaceRegex(\".\", \"$&$&$&$&$&$&$&$&\") }", &little_memory());
    assert!(error.message.contains("the text after AsciiTextReplaceRegex would be larger than a script may make it") || error.message.contains("more memory"), "{error}");
    let error = stopped("while (true) { clip.DescriptionReplaceRegex(\".\", \"$&$&$&$&$&$&$&$&\") }", &little_memory());
    assert!(error.message.contains("the description after DescriptionReplaceRegex would be larger than a script may make it") || error.message.contains("more memory"), "{error}");
    // Memory that is given back can be used again: this never holds much at one time.
    let reuse = "for (var i = 0; i < 300; ++i) { var s = \"0123456789\"\n for (var j = 0; j < 10; ++j) { s += s } }\nreturn false";
    assert_eq!(run_with(reuse, text_clip("x"), &little_memory()).verdict, Verdict::Continue);
    // With the usual limits a script has room for real work on a large clip.
    let big = "x".repeat(300_000);
    let ran = run_clip("var t = clip.GetAsciiString()\nvar u = t + t\nclip.SetAsciiString(u.replace(\"x\", \"yz\"))\nreturn false", ScriptClip::new(ClipContent::from_text(big.as_str()), 500));
    assert_eq!(ran.verdict, Verdict::Continue);
    assert_eq!(ran.clip.content().text().map(str::len), Some(1_200_000));
}

#[test]
fn what_an_error_says_is_never_longer_than_a_few_lines() {
    let long = "var s = \"0123456789\"\nfor (var i = 0; i < 14; ++i) { s += s }\n";
    for tail in ["throw(s)", "throw(runtime_error(s))", "s + 5", "s.nothing()", "[s, s][5]", "var m = [s: 1]\nm.at(s + s)", "clip.SetParentId(s)", "clip.AsciiTextMatchesRegex(\"(\" + s)", "to_int(5, s)", "s()"] {
        let error = fails(&format!("{long}{tail}"));
        assert!(error.message.chars().count() <= 700, "{tail}: {} characters", error.message.chars().count());
        assert!(error.line >= 3, "{tail}: {error}");
    }
    // Text from the clip itself ends up in a message no more than any other.
    let ran = run_clip("throw(clip.GetAsciiString())", ScriptClip::new(ClipContent::from_text("secret ".repeat(5000).as_str()), 500));
    assert!(matches!(&ran.verdict, Verdict::Failed { error } if error.message.len() < 300), "{:?}", ran.verdict);
}

#[test]
fn print_keeps_only_so_much() {
    let ran = run_with("for (var i = 0; i < 2000; ++i) { print(\"0123456789\") }\nreturn false", text_clip("x"), &tight());
    assert_eq!(ran.verdict, Verdict::Continue);
    assert!(ran.output.starts_with("0123456789\n0123456789\n"));
    assert!(ran.output.ends_with("\n[more output is not shown]\n"), "{}", &ran.output[ran.output.len() - 60..]);
    assert!(ran.output.len() <= 4096 + 40, "{} bytes", ran.output.len());
    // One very long line is cut as well, between two characters.
    let ran = run_with("var s = \"äöü\"\nfor (var i = 0; i < 12; ++i) { s += s }\nputs(s)\nreturn false", text_clip("x"), &tight());
    assert_eq!(ran.verdict, Verdict::Continue);
    assert!(ran.output.len() <= 4096 + 40 && ran.output.starts_with("äöüäöü"), "{} bytes", ran.output.len());
    // What was printed before a script failed is kept: it is how a script is debugged.
    let ran = run_text("print(\"so far\")\nnothing()", "x");
    assert_eq!(ran.output, "so far\n");
    assert!(matches!(ran.verdict, Verdict::Failed { .. }));
}

#[test]
fn a_script_cannot_catch_its_way_out_of_a_limit() {
    for source in [
        "try { while (true) { } } catch (e) { print(\"caught\") }\nreturn false",
        "try { while (true) { } } catch { }\nreturn false",
        "while (true) { try { while (true) { } } catch (e) { } finally { } }",
        "try { while (true) { } } finally { print(\"finally\") }",
        "def f() { try { while (true) { } } catch (e) { return false } }\nreturn f()",
        "try { var s = \"x\"\n while (true) { s += s } } catch (e) { print(\"caught\") }\nreturn false",
    ] {
        let ran = run_with(source, text_clip("x"), &tight());
        assert!(matches!(&ran.verdict, Verdict::Failed { error } if error.kind == ErrorKind::Limit), "{source}\n=> {:?}", ran.verdict);
        assert_eq!(ran.output, "", "{source}");
    }
    let error = stopped("def f(n) { try { return f(n + 1) } catch (e) { return 0 } }\nreturn f(0) == 0", &Limits::default());
    assert!(error.message.contains("functions call each other"), "{error}");
}

#[test]
fn there_is_nothing_to_reach_the_machine_with() {
    // The names a script might try for files, programs, the network and the environment.
    for name in [
        "system", "exec", "shell", "popen", "spawn", "run", "open", "fopen", "File", "ifstream", "ofstream", "read_file", "write_file", "load_file", "save_file", "getenv", "env", "setenv", "environment", "import",
        "require", "include", "socket", "connect", "http", "http_get", "download", "fetch", "sleep", "exit", "quit", "abort", "clipboard", "get_clipboard", "set_clipboard", "registry", "thread", "now", "time", "clock",
        "rand", "random", "input", "readline", "getline", "args", "argv", "cwd", "chdir", "listdir", "remove", "unlink", "mkdir", "rename", "copy_file", "exists", "is_file", "home", "user", "hostname", "pid", "kill",
    ] {
        for call in [format!("{name}(\"x\")"), format!("{name}()"), format!("\"x\".{name}()"), format!("clip.{name}(\"x\")"), format!("var f = {name}\nf(\"x\")")] {
            let error = fails(&call);
            assert_eq!(error.kind, ErrorKind::Runtime, "{call}\n=> {error}");
        }
        assert_eq!(show(&format!("function_exists(\"{name}\")")), "false", "{name}");
    }
    // ChaiScript's own doors to other code and to the engine are closed, and say so.
    for name in ["eval", "eval_file", "use", "load_module", "dump_system", "dump_object", "get_functions", "get_objects", "call_exists", "set_state", "get_state", "set_locals", "get_locals", "set_global"] {
        let error = fails(&format!("{name}(\"x\")"));
        assert!(error.message.contains("part of ChaiScript but not of Ditto-RS scripts"), "{name}\n=> {error}");
        assert_eq!(show(&format!("function_exists(\"{name}\")")), "false", "{name}");
    }
    // Every function there is, by name: none of them is about anything but values and the clip.
    let suspicious = ["file", "path", "dir", "env", "exec", "system", "load", "module", "sock", "http", "url", "net", "proc", "thread", "sleep", "exit", "shell", "spawn", "import", "write", "open", "read"];
    for name in crate::script::builtins::NAMES.iter().chain(crate::script::clip::FUNCTIONS.iter()) {
        let lower = name.to_lowercase();
        assert!(!suspicious.iter().any(|word| lower.contains(word)), "the function {name} needs a look");
    }
}

/// A small generator of numbers that gives the same ones on every run.
struct Dice(u64);

impl Dice {
    fn roll(&mut self, sides: usize) -> usize {
        self.0 = self.0.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        ((self.0 >> 33) as usize) % sides.max(1)
    }
}

const WORDS: &[&str] = &[
    "var", "auto", "global", "def", "fun", "if", "else", "while", "for", "return", "break", "continue", "try", "catch", "finally", "switch", "case", "default", "true", "false", "class", "attr", "this", "_", "clip",
    "x", "y", "f", "s", "v", "print", "size", "to_string", "push_back", "GetAsciiString", "SetAsciiString", "AsciiTextReplaceRegex", "FormatCurrentTime", "RemoveFormat", "(", ")", "{", "}", "[", "]", ",", ";", ":", ".",
    "..", "=", ":=", "==", "!=", "<", "<=", ">", ">=", "+", "-", "*", "/", "%", "++", "--", "+=", "-=", "*=", "/=", "%=", "&&", "||", "!", "&", "|", "^", "~", "<<", ">>", "?", "\n", "\n", " ", "0", "1", "42", "3.5", "0x1F",
    "1e9", "'a'", "\"text\"", "\"${x}\"", "\"\\n\"", "// note\n", "/* note */", "`+`",
];

#[test]
fn random_text_never_crashes_the_engine_or_hangs_it() {
    let limits = Limits { max_steps: 20_000, max_millis: 5_000, max_call_depth: 30, max_memory_bytes: 1024 * 1024, max_output_bytes: 1024 };
    let mut dice = Dice(0x5EED);
    let started = Instant::now();
    // Scripts made of the language's own words in any order.
    for _ in 0..1200 {
        let length = 1 + dice.roll(40);
        let mut source = String::new();
        for _ in 0..length {
            source.push_str(WORDS[dice.roll(WORDS.len())]);
            if dice.roll(3) > 0 {
                source.push(' ');
            }
        }
        // `run_with` fails the test on an error of the engine itself.
        let ran = run_with(&source, rich(), &limits);
        if matches!(ran.verdict, Verdict::Failed { .. }) {
            assert_eq!(ran.clip, rich(), "{source}");
        }
        let _ = check(&source);
    }
    // Any characters at all.
    let alphabet: Vec<char> = "abc xyz_019(){}[]<>=!&|^~+-*/%.,;:?#@$\\\"'`\n\r\t\0\u{7f}\u{a0}\u{feff}éß日本\u{1F600}\u{202e}\u{0301}".chars().collect();
    for _ in 0..800 {
        let length = dice.roll(60);
        let source: String = (0..length).map(|_| alphabet[dice.roll(alphabet.len())]).collect();
        run_with(&source, rich(), &limits);
        let _ = check(&source);
    }
    assert!(started.elapsed() < Duration::from_secs(120), "it took {:?}", started.elapsed());
}

#[test]
fn a_real_script_with_a_slip_in_it_never_crashes_the_engine() {
    let limits = Limits { max_steps: 20_000, max_millis: 5_000, max_call_depth: 30, max_memory_bytes: 1024 * 1024, max_output_bytes: 1024 };
    let mut dice = Dice(0xD1770);
    let slips: Vec<char> = "(){}[]\"'\\$;=+-!.,:\n x1/*#".chars().collect();
    for example in reference().examples {
        let original: Vec<char> = example.script.chars().collect();
        for _ in 0..120 {
            let mut changed = original.clone();
            for _ in 0..1 + dice.roll(3) {
                let at = dice.roll(changed.len().max(1)).min(changed.len());
                match dice.roll(3) {
                    0 if at < changed.len() => {
                        changed.remove(at);
                    }
                    1 if at < changed.len() => changed[at] = slips[dice.roll(slips.len())],
                    _ => changed.insert(at, slips[dice.roll(slips.len())]),
                }
            }
            let source: String = changed.into_iter().collect();
            let ran = run_with(&source, rich(), &limits);
            if let Verdict::Failed { error } = &ran.verdict {
                assert!(error.line >= 1 && !error.message.is_empty(), "{source}\n=> {error:?}");
                assert_eq!(ran.clip, rich(), "{source}");
            }
        }
    }
}

#[test]
fn odd_input_is_handled() {
    for source in ["", " ", "\n\n\n", "\t", "\r\n", ";", ";;;", "\u{feff}", "\u{feff}return false", "\0", "return false\0", "\"", "'", "`", "/*", "*/", "//", "#", "\\", "$", "@", "\"${", "\"\\", "'\\", "0x", "0b", "1e", "1.", ".5", "1..", "..", "\u{1F600}"] {
        let ran = run_with(source, text_clip("kept"), &tight());
        if matches!(ran.verdict, Verdict::Failed { .. }) {
            assert_eq!(ran.clip, text_clip("kept"), "{source:?}");
        }
        let _ = check(source);
    }
    assert_eq!(verdict("\u{feff}return true"), Verdict::Cancel, "a byte order mark at the start is skipped");
    assert_eq!(verdict("return true\r\n"), Verdict::Cancel);
    // A NUL or another stray character is an error with its place, not a silent end of the script.
    let error = fails("var a = 1\nvar b = \0");
    assert_eq!((error.kind, error.line), (ErrorKind::Syntax, 2));
    let error = fails("return € false");
    assert_eq!((error.kind, error.line, error.column), (ErrorKind::Syntax, 1, 8));
    // Columns count characters, not bytes.
    let error = fails("var s = \"日本語\" + nope");
    assert_eq!((error.line, error.column), (1, 17));
}
