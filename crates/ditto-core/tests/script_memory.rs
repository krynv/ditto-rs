//! What a script really takes. The script engine keeps its own account of the memory a script
//! uses and stops one that goes over its limit; here the account is checked against the heap
//! itself, which this test counts with an allocator of its own. A file of its own, because an
//! allocator is shared by everything in a test program.

use std::alloc::{GlobalAlloc, Layout, System};
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use ditto_core::script::{Limits, TestReport, TestSample, test_script};

struct Counting;

static NOW: AtomicUsize = AtomicUsize::new(0);
static MOST: AtomicUsize = AtomicUsize::new(0);

fn took(bytes: usize) {
    let now = NOW.fetch_add(bytes, Ordering::Relaxed) + bytes;
    MOST.fetch_max(now, Ordering::Relaxed);
}

// SAFETY: every request is handed to the system's allocator unchanged; only counters are added.
unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        let block = unsafe { System.alloc(layout) };
        if !block.is_null() {
            took(layout.size());
        }
        block
    }

    unsafe fn dealloc(&self, block: *mut u8, layout: Layout) {
        NOW.fetch_sub(layout.size(), Ordering::Relaxed);
        unsafe { System.dealloc(block, layout) }
    }

    unsafe fn realloc(&self, block: *mut u8, layout: Layout, size: usize) -> *mut u8 {
        let moved = unsafe { System.realloc(block, layout, size) };
        if !moved.is_null() {
            took(size);
            NOW.fetch_sub(layout.size(), Ordering::Relaxed);
        }
        moved
    }
}

#[global_allocator]
static HEAP: Counting = Counting;

/// The counters are the program's, so one test at a time.
static ONE_AT_A_TIME: Mutex<()> = Mutex::new(());

const LIMIT: usize = 16 * 1024 * 1024;

/// Run `source` and say what it took at most, in bytes, and how long it was.
fn measure(source: &str, limits: &Limits) -> (TestReport, usize, Duration) {
    let sample = TestSample { input: "some text to work on ".repeat(50), app: "test".into(), ..TestSample::default() };
    let before = NOW.load(Ordering::Relaxed);
    MOST.store(before, Ordering::Relaxed);
    let started = Instant::now();
    let report = test_script(source, &sample, limits);
    let took = started.elapsed();
    (report, MOST.load(Ordering::Relaxed).saturating_sub(before), took)
}

/// A Vector of 40,000 numbers called `v`, and `k`, a Vector that holds `v` itself 4,000 times.
const SHARED: &str = "var v = []\nv.resize(40000, 1)\nvar k = []\nfor (var i = 0; i < 4000; ++i) { k.push_back_ref(v) }\n";
/// A text of about a million characters called `s`.
const LONG: &str = "var s = \"0123456789abcdef\"\nfor (var i = 0; i < 16; ++i) { s += s }\n";

fn hostile() -> Vec<(&'static str, String)> {
    let shared = |rest: &str| format!("{SHARED}{rest}");
    let long = |rest: &str| format!("{LONG}{rest}");
    vec![
        ("a Vector pushed into itself", "var v = [1]\nwhile (true) { v.push_back(v) }".into()),
        ("a Vector that grows", "var v = [1]\nwhile (true) { v.push_back(\"text\") }".into()),
        ("the same element over and over", "var v = [1]\nvar x = 1\nwhile (true) { v.push_back_ref(x) }".into()),
        ("a Vector copied for ever", shared("var all = []\nwhile (true) { all.push_back(v) }")),
        ("a Vector assigned for ever", shared("while (true) { var w = v }")),
        ("a Vector in a Vector literal", shared("var w = [0]\nwhile (true) { w = [w, v, v, v, v] }")),
        ("resize with a large filler", shared("var w = []\nw.resize(100000, v)")),
        ("a Vector of Vectors turned round", shared("reverse(k)")),
        ("part of a Vector of Vectors", shared("take(k, 3999)")),
        ("two Vectors of Vectors put together", shared("concat(k, k)")),
        ("two Vectors of Vectors side by side", shared("zip(k, k)")),
        ("a Vector of Vectors gone through with a function", shared("map(k, fun(x) { x })")),
        ("a Vector of Vectors filtered", shared("filter(k, fun(x) { true })")),
        ("a Vector of Vectors as text", shared("to_string(k)")),
        ("a Vector of Vectors joined", shared("join(k, \", \")")),
        ("ranges over a large Vector", shared("var r = []\nwhile (true) { r.push_back(range(v)) }")),
        ("lambdas that hold on to a Vector", shared("var f = []\nwhile (true) { f.push_back(fun[v, k](x) { x }) }")),
        ("loops inside loops over one Vector", shared("def f(v) { for (x : v) { f(v) } }\nf(v)")),
        ("pairs of a Vector", shared("var p = []\nwhile (true) { p.push_back(Pair(v, v)) }")),
        ("a Map of Maps", "var m = [\"a\": 1]\nvar i = 0\nwhile (true) { m[to_string(i)] = m; ++i }".into()),
        ("a Map that grows", "var m = [\"a\": 1]\nvar i = 0\nwhile (true) { m[to_string(i)] = i; ++i }".into()),
        ("a Map copied for ever", "var m = [\"a\": 1]\nfor (var i = 0; i < 3000; ++i) { m[to_string(i)] = i }\nvar all = []\nwhile (true) { all.push_back(m) }".into()),
        ("loops inside loops over one Map", "var m = [\"a\": 1]\nfor (var i = 0; i < 3000; ++i) { m[to_string(i)] = i }\ndef f(m) { for (x : m) { f(m) } }\nf(m)".into()),
        ("a Map put into another", "var m = [\"a\": 1]\nfor (var i = 0; i < 3000; ++i) { m[to_string(i)] = i }\nvar all = []\nwhile (true) { var n = Map()\n n.insert(m)\n all.push_back_ref(n) }".into()),
        ("text that doubles", "var s = \"x\"\nwhile (true) { s = s + s }".into()),
        ("text that doubles in place", "var s = \"x\"\nwhile (true) { s += s }".into()),
        ("text that doubles in a string", "var s = \"x\"\nwhile (true) { s = \"${s}${s}\" }".into()),
        ("long text copied for ever", long("var all = []\nwhile (true) { all.push_back(s) }")),
        ("loops inside loops over long text", long("def f(s) { for (c : s) { f(s) } }\nf(s)")),
        ("ranges over long text", long("var r = []\nwhile (true) { r.push_back(range(s)) }")),
        ("long text turned round", long("reverse(s)")),
        ("long text gone through with a function", long("map(s, fun(c) { c })")),
        ("long text put together", long("concat(s, s)")),
        ("long text searched and replaced", long("s.replace(\"0\", s)")),
        ("shared Vectors printed, twice as much at every level", "var v = [1]\nfor (var i = 0; i < 60; ++i) { var w = []\n w.push_back_ref(v)\n w.push_back_ref(v)\n v := w }\nto_string(v)".into()),
        ("small texts without end", "var v = [\"a\"]\nwhile (true) { v.push_back(\"\") }".into()),
        ("a fold that gathers text", "foldl([1..20000], fun(x, all) { all + \"0123456789012345678901234567890123456789\" }, \"\")".into()),
        ("the clip's text doubled", "while (true) { clip.SetAsciiString(clip.GetAsciiString() + clip.GetAsciiString()) }".into()),
        ("a replacement that grows", "while (true) { clip.AsciiTextReplaceRegex(\"[a-z]\", \"xxxxxxxxxxxxxxxxxxxx\") }".into()),
        ("what is printed", "while (true) { print(\"0123456789012345678901234567890123456789\") }".into()),
        ("functions that call themselves with copies", shared("def f(x) { var mine = x\n return f(mine) }\nf(v)")),
        ("a large range", "var v = [1..2000000000]\nv.size()".into()),
    ]
}

#[test]
fn no_script_takes_much_more_memory_than_its_limit() {
    let _alone = ONE_AT_A_TIME.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    let limits = Limits { max_memory_bytes: LIMIT, max_millis: 600, ..Limits::default() };
    let mut bad = Vec::new();
    for (name, source) in hostile() {
        let (report, most, took) = measure(&source, &limits);
        let said = format!("{:?}", report.run.verdict).chars().take(110).collect::<String>();
        println!("{:>7.1} MB {:>6} ms  {name}: {said}", most as f64 / 1048576.0, took.as_millis());
        // The account is a round one, a list keeps room to grow and the last copy before the
        // limit may be as large as the limit: five times over is the most all that can come to.
        if most > 5 * LIMIT {
            bad.push(format!("{name}: {} MB", most / 1048576));
        }
        if took > Duration::from_millis(600 + 2500) {
            bad.push(format!("{name}: {} ms", took.as_millis()));
        }
    }
    assert!(bad.is_empty(), "{bad:#?}");
}
