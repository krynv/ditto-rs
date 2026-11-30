"""Tests of tools/i18n_extract.py, which lists the text Ditto-RS shows to people.

Run: python3 -I -B -m unittest discover -s tests/tools -t tests/tools
(`node --test tests/ui/` runs them too, through tests/ui/tools.test.mjs.)
"""
import io
import json
import os
import random
import shutil
import sys
import tempfile
import unittest
from contextlib import redirect_stderr, redirect_stdout

HERE = os.path.dirname(os.path.abspath(__file__))
ROOT = os.path.abspath(os.path.join(HERE, "..", ".."))
sys.path.insert(0, os.path.join(ROOT, "tools"))
sys.dont_write_bytecode = True  # no __pycache__ beside the tools

import i18n_extract as extract  # noqa: E402

TREE = os.path.join(HERE, "fixtures", "tree")


def run(arguments):
    """Run the tool as from the command line. Returns (exit status, what it printed, its complaints)."""
    out, err = io.StringIO(), io.StringIO()
    with redirect_stdout(out), redirect_stderr(err):
        status = extract.main(arguments)
    return status, out.getvalue(), err.getvalue()


def strings_of(source):
    toks, _i, _line = extract.js_tokens(source)
    return [(use.text, use.callee, use.arg, use.prop) for use in extract.js_uses(toks)]


class ScriptTokens(unittest.TestCase):
    def kinds(self, source):
        toks, _i, _line = extract.js_tokens(source)
        return [(tok.kind, tok.value) for tok in toks]

    def test_strings_are_read_with_their_escapes(self):
        cases = {
            r"'plain'": "plain",
            r'"double"': "double",
            r"'it\'s'": "it's",
            r'"say \"hi\""': 'say "hi"',
            r"'a\nb\tc\\d'": "a\nb\tc\\d",
            "'line \\\ncontinued'": "line continued",
            r"'\q'": "q",
            "''": "",
        }
        # Escapes by code point, built from a backslash so that none is written out in this file:
        # the four digit form, the form in braces and the two digit form.
        backslash = chr(92)
        cases["'" + backslash + "u2026 " + backslash + "u{1F600} " + backslash + "x41'"] = chr(0x2026) + " " + chr(0x1F600) + " A"
        for source, text in cases.items():
            self.assertEqual(self.kinds(source), [("str", text)], source)

    def test_comments_are_not_code(self):
        source = "// 'no' t('no')\nconst a = 'yes'; /* 'no'\n 'no' */ const b = \"also\";"
        self.assertEqual([v for k, v in self.kinds(source) if k == "str"], ["yes", "also"])

    def test_a_slash_is_a_regular_expression_or_a_division(self):
        self.assertEqual([k for k, _v in self.kinds("const re = /it's \"quoted\"/g; const n = a / b / c;")].count("regex"), 1)
        self.assertEqual([v for k, v in self.kinds("x = /[/'\"]+/.test(s) ? 'yes' : 'no'") if k == "str"], ["yes", "no"])
        self.assertEqual([v for k, v in self.kinds("return /'/.test(s) && 'kept'") if k == "str"], ["kept"])
        self.assertEqual([v for k, v in self.kinds("f(a) / 2 + 'kept' + (b) / /x'y/.source") if k == "str"], ["kept"])
        self.assertEqual([v for k, v in self.kinds("a[0] / 2; 'kept'") if k == "str"], ["kept"])

    def test_templates_keep_their_expressions(self):
        toks, _i, _line = extract.js_tokens("`Saved to ${name} - ${n > 1 ? `${n} clips` : 'one clip'}!`")
        self.assertEqual(len(toks), 1)
        self.assertEqual(toks[0].kind, "tpl")
        self.assertEqual(extract.template_text(toks[0].parts), "Saved to {0} - {1}!")
        inner = [use.text for use in extract.js_uses(toks)]
        self.assertEqual(inner, ["Saved to {0} - {1}!", "{0} clips", "one clip"])
        # Braces inside an expression do not end it.
        toks, _i, _line = extract.js_tokens("`a ${ {b: '}'}.b } c`")
        self.assertEqual(extract.template_text(toks[0].parts), "a {0} c")
        self.assertEqual(extract.template_text(extract.js_tokens(r"`\${not} \`one\``")[0][0].parts), "${not} `one`")

    def test_lines_are_counted(self):
        toks, _i, _line = extract.js_tokens("a\n/* x\n y */\n'third'\n`fourth\n${'fifth'}`\n'sixth'")
        self.assertEqual([(t.kind, t.line) for t in toks], [("id", 1), ("str", 4), ("tpl", 5), ("str", 7)])
        self.assertEqual(toks[2].parts[1][0].line, 6)
        # Also after a string that its line left unfinished.
        toks, _i, _line = extract.js_tokens("a = 'never closed\nb = 'second line'")
        self.assertEqual([(t.value, t.line) for t in toks if t.kind == "str"], [("never closed", 1), ("second line", 2)])

    def test_a_literal_knows_where_it_is_in_the_source(self):
        source = "el('div', \"it's\", `Copied ${n > 1 ? 'clips' : \"clip\"} to ${where}`)"
        toks, _i, _line = extract.js_tokens(source)
        literals = [t for t in toks if t.kind in ("str", "tpl")]
        self.assertEqual([source[t.start:t.end] for t in literals], ["'div'", "\"it's\"", "`Copied ${n > 1 ? 'clips' : \"clip\"} to ${where}`"])
        inner = [t for t in literals[2].parts[1] if t.kind == "str"]
        self.assertEqual([source[t.start:t.end] for t in inner], ["'clips'", '"clip"'])

    def test_unfinished_text_ends_quietly(self):
        for source in ["'never closed", '"never closed\nnext = 1', "`never ${closed", "/* never closed", "`a ${ `b ${ 'c", "x = /never closed", "\\", "'\\", "`${", "${}}}}", "'\\u{110000}' '\\u{zz}'"]:
            toks, i, _line = extract.js_tokens(source)
            self.assertGreaterEqual(i, len(source), source)
            extract.js_uses(toks)
            extract.js_call_strings(toks, [], "x.js")

    def test_nonsense_never_raises_or_hangs(self):
        rng = random.Random(20261130)
        alphabet = "'\"`\\/${}()[],:;=>.?!*+- \n\tabt_0µ文"
        for _ in range(400):
            source = "".join(rng.choice(alphabet) for _ in range(rng.randrange(0, 80)))
            toks, _i, _line = extract.js_tokens(source)
            problems = []
            extract.js_uses(toks)
            extract.js_call_strings(toks, problems, "x.js")
            extract.js_shadowing(toks, "x.js")
            extract.rust_uses(extract.rust_tokens(source))
            extract.page_strings(source, True, problems, "x.html")


class ScriptUses(unittest.TestCase):
    def test_a_literal_knows_the_call_it_is_handed_to(self):
        uses = strings_of("el('div', 'clip', 'Paste'); box.setAttribute('title', 'Hello'); new Option('Shown', 'value')")
        self.assertEqual(uses, [("div", "el", 0, None), ("clip", "el", 1, None), ("Paste", "el", 2, None), ("title", "box.setAttribute", 0, None),
                                ("Hello", "box.setAttribute", 1, None), ("Shown", "Option", 0, None), ("value", "Option", 1, None)])

    def test_brackets_and_objects_are_looked_through_but_function_bodies_are_not(self):
        uses = strings_of("tabs.push(['image', 'Image']); call('cmd', { op: 'top', label: 'Top' }); b.addEventListener('click', () => { b.textContent = 'Later'; })")
        self.assertEqual(uses, [("image", "tabs.push", 0, None), ("Image", "tabs.push", 0, None), ("cmd", "call", 0, None), ("top", "call", 1, "op"),
                                ("Top", "call", 1, "label"), ("click", "b.addEventListener", 0, None), ("Later", None, None, None)])

    def test_what_is_text_for_people(self):
        shown = {"image"}

        def text(source):
            toks, _i, _line = extract.js_tokens(source)
            return [use.text for use in extract.js_uses(toks) if extract.js_use_is_text(use, shown)]

        self.assertEqual(text("el('div', 'clip', 'Paste'); el('span', null, `Copied in ${app}`)"), ["Paste", "Copied in {0}"])
        self.assertEqual(text("toast('Saved', 'error'); invoke('save_settings'); listen('clips-changed', f)"), ["Saved"])
        self.assertEqual(text("if (e.key === 'Enter' || 'Escape' === k) {} switch (k) { case 'Delete': }"), [])
        self.assertEqual(text("x.setAttribute('title', 'A tip'); x.setAttribute('role', 'Button'); x.classList.add('Selected')"), ["A tip"])
        self.assertEqual(text("const o = { label: 'Paste', shortcut: 'Shift+Enter', kind: 'main', suffix: 'days', 'key': 'Value' }"), ["Paste", "days", "Value"])
        self.assertEqual(text("input.type = 'checkbox'; node.id = 'Toast'; status.textContent = 'Unsaved changes'"), ["Unsaved changes"])
        self.assertEqual(text("check('capture.text', 'Plain text', 'A hint'); checkNumber('limit', 'Maximum', 'max_entries')"), ["Plain text", "A hint", "Maximum"])
        self.assertEqual(text("a = ok ? 'Yes' : 'No'; b = one ? 'image' : 'images'; c = '<b>x</b>'; d = '.clip'; e = '--lines'; f = ' - '; g = '200px'"), ["Yes", "No", "image"])
        self.assertEqual(text("console.warn('menu shortcuts dropped:', err); hint.append(' Press ', key, ' anywhere.')"), [" Press ", " anywhere."])
        self.assertEqual(text("new Set(['ShiftLeft', 'Fn']); s.replace('Old', 'New'); row.dataset.kind = 'Kind'"), ["Kind"])


class Calls(unittest.TestCase):
    def calls(self, source):
        problems = []
        toks, _i, _line = extract.js_tokens(source)
        return [text for text, _line in extract.js_call_strings(toks, problems, "x.js")], problems

    def test_the_strings_of_the_translation_functions(self):
        found, problems = self.calls("t('One'); D.t(\"Two\", { n }); Ditto.i18n.mark(`Three`); tn('A clip', '{count} clips', n, { x }); el('p', null, t('Four'))")
        self.assertEqual(found, ["One", "Two", "Three", "A clip", "{count} clips", "Four"])
        self.assertEqual(problems, [])

    def test_a_name_or_an_expression_is_not_a_string(self):
        found, problems = self.calls("t(label); t(MODES[mode]); t(a ? 'x' : 'y'); t('a' + 'b'); tn(one, 'Many', n); t(); t")
        self.assertEqual(found, ["Many"])
        self.assertEqual(problems, [])

    def test_a_template_with_a_value_in_it_is_reported(self):
        found, problems = self.calls("t(`Copied ${n} clips`); t(`No values`)")
        self.assertEqual(found, ["No values"])
        self.assertEqual(len(problems), 1)
        self.assertIn("x.js:1", problems[0])
        self.assertIn("{name} placeholder", problems[0])

    def test_calls_inside_templates_and_other_calls_are_found(self):
        found, _problems = self.calls("`${t('Inside')} - ${f(t('Deeper'), `${tn('One', 'Other', 2)}`)}`")
        self.assertEqual(found, ["Inside", "Deeper", "One", "Other"])

    def test_other_functions_and_the_definition_itself_are_left_alone(self):
        found, _problems = self.calls("toast('No'); format('No'); function t(english) { return english; } const o = { t(english) { return 'No'; } }; nt('No'); o.other.t('Yes')")
        self.assertEqual(found, ["Yes"])

    def test_every_placeholder_must_be_given_a_value(self):
        # A {name} without a value would be shown as it is written.
        fine = ("t('Saved to {path}', { path }); t('{a} of {b}', { a: 1, b: f(x, { c: 2 }) }); t(\"Moved to {group}\", { 'group': name });"
                " tn('One clip', '{count} clips', n); tn('{count} line in {file}', '{count} lines in {file}', n, { count: nice(n), file });"
                " mark('{count} changed'); t(later, { count }); t('Press {key} now').split('{key}');"
                # Values that cannot be read here are taken on trust.
                " t('{x}', params); t('{x}', { ...rest }); t('{x}', { [name]: 1 })")
        self.assertEqual(self.calls(fine)[1], [])
        _found, problems = self.calls("t('Saved to {path}');\nt('{a} of {b}', { a });\ntn('One', '{count} of {total}', n);\ntn('{n} one', 'many', k, { m: 1 });\nt(`In {place}`, {})")
        self.assertEqual(len(problems), 5, problems)
        self.assertIn("x.js:1: t(...) gives no value for {path}", problems[0])
        self.assertIn("x.js:2: t(...) gives no value for {b}", problems[1])
        self.assertIn("x.js:3: tn(...) gives no value for {total}", problems[2])
        self.assertIn("x.js:4: tn(...) gives no value for {n}", problems[3])
        self.assertIn("x.js:5: t(...) gives no value for {place}", problems[4])

    def test_text_that_is_not_wrapped_can_be_listed(self):
        source = ("const { el, toast, t, tn } = D;\n"
                  "el('p', 'hint', t('Wrapped'));\n"
                  "el('p', 'hint', 'Not wrapped yet');\n"
                  "toast(`Saved to ${path}`);\n"
                  "row.title = tn('One', '{count} of them', n);\n"
                  "node.classList.add('selected'); invoke('save_settings', { id: 'x' });\n"
                  "button.textContent = 'Close';\n")
        self.assertEqual(extract.js_unwrapped(source), [(3, "'Not wrapped yet'"), (4, "`Saved to ${path}`"), (7, "'Close'")])
        # Source that breaks off is read as far as it goes.
        self.assertEqual(extract.js_unwrapped("const broken = 'never closed"), [(1, "'never closed")])

    def test_a_script_must_take_the_translation_functions_it_calls(self):
        def missing(source):
            return extract.js_undeclared(extract.js_tokens(source)[0], "x.js")

        # Taken from Ditto in any of the usual ways, or not called by its bare name at all.
        for fine in ["const { invoke, el, t, tn } = D; const { mark } = D.i18n; t('a'); tn('a', 'b', 1); mark('c');",
                     "const t = (english, params) => window.Ditto.t(english, params); el('p', null, t('a'));",
                     "const { translate: t } = other; t('a');",
                     "function t(english) { return english; } t('a');",
                     "D.t('a'); window.Ditto.tn('a', 'b', 2); D.i18n.mark('c'); o?.t('d'); const text = 't(x)';",
                     "const { invoke } = D; toast('no translation here');"]:
            self.assertEqual(missing(fine), [], fine)
        problems = missing("const { invoke, el } = D;\nel('p', null, t('a'));\nconst s = `${tn('one', 'other', n)}`;\nconst { t: other } = D;")
        self.assertEqual(len(problems), 2, problems)
        self.assertIn("x.js:2: t() is called", problems[0])
        self.assertIn("x.js:3: tn() is called", problems[1])
        # A name that is only renamed away, or declared after a different one, does not count.
        self.assertEqual(len(missing("const { mark: note } = D.i18n; mark('a');")), 1)

    def test_a_local_name_that_hides_t_is_reported(self):
        def hidden(source):
            return extract.js_shadowing(extract.js_tokens(source)[0], "x.js")

        self.assertEqual(len(hidden("(function () { function f(desc) { let t = desc.trim(); return t; } })();")), 1)
        self.assertEqual(len(hidden("items.map((t) => t.label); items.map(t => t.id); function f(a, t) {}")), 3)
        self.assertEqual(len(hidden("const s = `${list.map((t) => t.id)}`;")), 1)
        # mark is a translation function too.
        self.assertEqual(len(hidden("(function () { function draw() { const mark = el('span'); mark.id = 'x'; } })();")), 1)
        # The script's own name for the translation function, at its top, is what it should be.
        self.assertEqual(hidden("(function () { const t = (english, params) => window.Ditto.t(english, params); const tn = D.tn; })();"), [])
        self.assertEqual(hidden("const { t, tn } = D; const t2 = 1; t('x'); f(t, 1); const t = D.t; o.t = 1; g({ t: 1 });"), [])


class Pages(unittest.TestCase):
    def page(self, source, marked_only=True):
        problems = []
        found, loose = extract.page_strings(source, marked_only, problems, "p.html")
        return [text for text, _line in found], [text for text, _line in loose], problems

    def test_marked_text_and_attributes(self):
        found, loose, problems = self.page('<button data-i18n>Reset to\n  Defaults</button><input placeholder="Type" data-i18n-placeholder><a title="Tip" data-i18n-title="Other key">x</a>')
        self.assertEqual(found, ["Reset to Defaults", "Type", "Other key"])
        self.assertEqual(loose, ["x"])
        self.assertEqual(problems, [])

    def test_the_key_can_be_given(self):
        found, _loose, _problems = self.page('<b data-i18n="Save">anything</b>')
        self.assertEqual(found, ["Save"])

    def test_unmarked_text_is_listed_apart(self):
        found, loose, _problems = self.page('<title>Ditto-RS</title><p>Fish &amp; chips</p><img alt="A picture"><script>var a = "no";</script><style>.a{}</style>')
        self.assertEqual(found, [])
        self.assertEqual(loose, ["Fish & chips", "A picture"])

    def test_every_text_is_taken_when_nothing_is_wrapped_yet(self):
        found, loose, _problems = self.page('<title>Options</title><p>Fish &amp; chips</p><input aria-label="Search clips"><script>var a = "no";</script>', marked_only=False)
        self.assertEqual(sorted(found), ["Fish & chips", "Options", "Search clips"])
        self.assertEqual(loose, [])

    def test_marks_with_nothing_to_translate_are_reported(self):
        _found, _loose, problems = self.page('<b data-i18n>  </b><input data-i18n><i data-i18n-title></i>')
        self.assertEqual(len(problems), 3)
        # So is a mark on an attribute the translator of the interface does not handle.
        found, _loose, problems = self.page('<i data-i18n-value value="Send">x</i>')
        self.assertEqual((found, len(problems)), ([], 1))
        self.assertIn("data-i18n-value", problems[0])

    def test_a_marked_element_must_hold_text_alone(self):
        # The interface writes the text of a marked element: an element inside it would be lost.
        _found, _loose, problems = self.page('<p data-i18n>Press <kbd>Ctrl</kbd> now</p>\n<button data-i18n>Menu<br></button>')
        self.assertEqual(len(problems), 2)
        self.assertIn("p.html:1: <kbd> inside the element marked data-i18n on line 1", problems[0])
        self.assertIn("p.html:2: <br> inside the element marked data-i18n on line 2", problems[1])
        # Marked elements side by side, and attributes marked on an element that holds others, are fine.
        found, _loose, problems = self.page('<p title="Help" data-i18n-title><b data-i18n>Save</b> <i data-i18n>Cancel</i></p>')
        self.assertEqual((sorted(found), problems), (["Cancel", "Help", "Save"], []))

    def test_signs_and_what_is_not_for_translation_are_not_text(self):
        # An arrow or a sign beside a marked label is not text that someone forgot to mark.
        found, loose, problems = self.page('<button title="→"><span aria-hidden="true">↑</span> <span data-i18n>Previous</span></button><p>42 %</p>')
        self.assertEqual((found, loose, problems), (["Previous"], [], []))
        # translate="no" is HTML's own way of saying that an element, and what is in it, stays as it is.
        found, loose, problems = self.page('<mark translate="no" title="abc">abc <b>def</b></mark><i title="Sample">ghi</i>')
        self.assertEqual((found, loose, problems), ([], ["Sample", "ghi"], []))
        # The same when the page is read without marks.
        found, _loose, _problems = self.page('<p>↑ <b translate="NO">abc</b> Next</p>', marked_only=False)
        self.assertEqual(found, ["Next"])

    def test_a_stray_end_tag_does_not_lose_the_open_elements(self):
        found, loose, problems = self.page('<div><b data-i18n>Save</p> the day</b></span><i>loose</i></div>')
        self.assertEqual((found, loose, problems), (["Save the day"], ["loose"], []))

    def test_the_marked_attributes_are_those_the_interface_translates(self):
        with open(os.path.join(ROOT, "ui", "i18n.js"), encoding="utf-8") as f:
            script = f.read()
        listed = script.split("const TEXT_ATTRIBUTES = [", 1)[1].split("]", 1)[0]
        self.assertEqual(sorted(name.strip(" '") for name in listed.split(",")), sorted(extract.TEXT_ATTRIBUTES))


class RustSource(unittest.TestCase):
    def strings(self, source):
        return [(use.text, use.function, use.callee, use.arg) for use in extract.rust_uses(extract.rust_tokens(source))]

    def test_strings_of_every_kind(self):
        source = 'fn f() { a("one\\n\\"two\\" \\u{2026} \\x41"); b(r#"raw "x" \\n"#, r"r", b"bytes"); let c = \'"\'; let d: &\'static str = "after a lifetime"; }'
        self.assertEqual([s[0] for s in self.strings(source)], ['one\n"two" … A', 'raw "x" \\n', "r", "bytes", "after a lifetime"])

    def test_a_string_continued_on_the_next_line(self):
        self.assertEqual(self.strings('const A: &str = "one \\\n        two";')[0][:2], ("one two", "A"))

    def test_comments_nest(self):
        self.assertEqual([s[0] for s in self.strings('/* a "no" /* b "no" */ c "no" */ fn f() { g("yes") } // "no"')], ["yes"])

    def test_the_function_and_the_call_are_known(self):
        source = 'fn outer() { log::warn!("a {}", 1); MenuItem::with_id(app, "id", "Label", true); x.dialog().title("T"); let y = format!("{n} of {}", 2); }'
        self.assertEqual(self.strings(source), [("a {}", "outer", "log::warn!", 0), ("id", "outer", "MenuItem::with_id", 1), ("Label", "outer", "MenuItem::with_id", 2),
                                                ("T", "outer", ".title", 0), ("{n} of {}", "outer", "format!", 0)])

    def test_tests_are_not_the_interface(self):
        source = 'fn real() { t("shown") }\n#[cfg(test)]\nmod tests {\n    #[test]\n    fn a() { t("hidden") }\n}\n#[test]\nfn b() { t("hidden too") }\nfn again() { t("shown again") }'
        self.assertEqual([(use.text, use.in_test) for use in extract.rust_uses(extract.rust_tokens(source))],
                         [("shown", False), ("hidden", True), ("hidden too", True), ("shown again", False)])

    def test_format_strings_become_source_strings(self):
        self.assertEqual(extract.rust_placeholders("{label}: could not register {} ({e:?}) {:>3} {{braces}}"), "{label}: could not register {0} ({e}) {1} {braces}")
        self.assertEqual(extract.rust_placeholders("no placeholders, and an open { brace"), "no placeholders, and an open { brace")

    def test_every_placeholder_of_a_rust_call_must_be_given_a_value(self):
        fine = ('fn f(tr: &Translator) { tr.t("Exit"); tr.t_with("Clip {id}", &[("id", &id)]); tr.tn("Sent to {to}", "Sent {count} clips to {to}", n, &[("to", &to)]);'
                ' tr.t_with(if left { "The left clip ({title})" } else { "The right clip ({title})" }, &[("title", &title)]);'
                ' tr.t_with("{a}", pairs); other.t_with_more("{x}"); t("{not a method}"); }')
        self.assertEqual(extract.rust_call_problems(fine, "x.rs"), [])
        bad = 'fn f() {\n tr.t("Clip {id}");\n tr.t_with("{name}: {error}", &[("name", &name)]);\n tr.tn("One", "{count} of {total}", n, &[]);\n}'
        self.assertEqual(extract.rust_call_problems(bad, "x.rs"), [
            "x.rs:2: .t(...) gives no value for {id}",
            "x.rs:3: .t_with(...) gives no value for {error}",
            "x.rs:4: .tn(...) gives no value for {total}",
        ])
        for source in ['x.t_with("{a}"', "x.t(", 'x.tn("{a}", "{b}", 1, &[("a"', ".t"]:
            extract.rust_call_problems(source, "x.rs")

    def test_unfinished_source_ends_quietly(self):
        for source in ['"never closed', 'r#"never closed', "/* never closed", "fn f( {", "#[cfg(test", "'", "fn", 'b"', "}}}}))))"]:
            extract.rust_uses(extract.rust_tokens(source))


class WholeTree(unittest.TestCase):
    def test_calls_mode_reads_exactly_the_wrapped_strings(self):
        strings, problems, unmarked = extract.extract(TREE, "calls")
        self.assertEqual(sorted(strings), sorted([
            "A 'quoted' word and a line\nbreak", "Capitalise Case", "Delete group “{name}”?", "Delete this clip?", "Delete {count} clips?", "Ditto-RS ({state})",
            "Esc cancels", "Marked by its path", "Marked in Rust", "Menu", "Option pages", "Paste", "Paste, Don't Change Clip Order", "Regex", "Reset to Defaults",
            "Save", "Search clips", "Show Quick Paste", "Type to search", "UPPER CASE", "Wildcard", "lower case", "{count} clip", "{count} clips",
        ]))
        self.assertEqual(strings["Paste"], ["ui/app.js:15"])
        self.assertEqual(strings["Show Quick Paste"], ["app/src/tray.rs:11"])
        # What cannot be a key, and names that hide t(), are reported with their place.
        self.assertEqual(len(problems), 3, problems)
        self.assertTrue(problems[0].startswith("ui/broken.js:8: t(`"), problems[0])
        self.assertTrue(all("hides the translation function" in p for p in problems[1:]), problems)
        # Text of the pages without a mark.
        self.assertEqual(unmarked, ["ui/page.html:13: Search clips", "ui/page.html:15: All clips", "ui/page.html:16: Fish & chips"])

    def test_literals_mode_takes_what_reads_like_text(self):
        strings, problems, _unmarked = extract.extract(TREE, "literals")
        self.assertEqual(problems, [])
        self.assertEqual(sorted(strings), sorted([
            'a "raw" string', "A 'quoted' word and a line\nbreak", "A Label", "All clips", "Capitalise Case", "Click again to confirm", "clips", "Copied {0} clips", "days",
            "Delete group “{name}”?", "Delete this clip?", "Delete {count} clips?", "Ditto-RS ({state})", "Esc cancels", "Exit", "Fish & chips",
            "Install Tesseract to search the text in images: the tesseract-ocr package.", "lower case", "Marked by its path", "Marked in Rust", "Menu", "Option pages",
            "Options…", "Paste", "Paste, Don't Change Clip Order", "Regex", "Reset to Defaults", "Save", "Saved to {0} - {1}", "Search clips", "Show Quick Paste",
            "shown until the script runs", "Type to search", "UPPER CASE", "Wildcard", "{label}: could not register {0} ({e})",
        ]))
        # Not text for people: names, commands, comments, tests, the reviewed lists, the translator's own file.
        for absent in ["use strict", "div", "paste_clips", "main", "error", "Ctrl+K", "Enter", "show", "options", "Not this, it is a comment", "Only in a test",
                       "Not in a listed function", "not for people: {0}", "Ditto-RS Options", "Text inside the translator", "clip", "not text", "app.js"]:
            self.assertNotIn(absent, strings)

    def test_a_listed_rust_file_that_is_gone_is_a_problem(self):
        with tempfile.TemporaryDirectory() as folder:
            tree = os.path.join(folder, "tree")
            shutil.copytree(TREE, tree)
            os.remove(os.path.join(tree, "app", "src", "tray.rs"))
            _strings, problems, _unmarked = extract.extract(tree, "literals")
            self.assertEqual(len(problems), 1)
            self.assertIn("app/src/tray.rs", problems[0])

    def test_an_empty_tree_has_no_strings(self):
        with tempfile.TemporaryDirectory() as folder:
            self.assertEqual(extract.extract(folder, "calls"), ({}, [], []))
            self.assertEqual(extract.extract(folder, "literals"), ({}, [], []))


class CommandLine(unittest.TestCase):
    def setUp(self):
        self.folder = tempfile.TemporaryDirectory()
        self.tree = os.path.join(self.folder.name, "tree")
        shutil.copytree(TREE, self.tree)
        os.remove(os.path.join(self.tree, "ui", "broken.js"))
        self.list = os.path.join(self.tree, "tools", "i18n", "strings.json")

    def tearDown(self):
        self.folder.cleanup()

    def test_unwrapped_text_is_printed_and_nothing_is_written(self):
        status, out, _err = run(["--root", self.tree, "--unwrapped"])
        self.assertEqual(status, 0)
        self.assertIn("ui/app.js:", out)
        self.assertIn("are not handed to t()", out)
        self.assertFalse(os.path.exists(self.list))

    def test_the_list_can_be_written_to_a_file_named_without_a_folder(self):
        here = os.getcwd()
        os.chdir(self.folder.name)
        try:
            status, out, _err = run(["--root", self.tree, "--out", "list.json"])
        finally:
            os.chdir(here)
        self.assertEqual(status, 0)
        self.assertTrue(os.path.exists(os.path.join(self.folder.name, "list.json")))

    def test_the_list_is_written_and_then_found_up_to_date(self):
        status, out, _err = run(["--root", self.tree, "--mode", "calls"])
        self.assertEqual(status, 0)
        self.assertIn("24 strings", out)
        with open(self.list, encoding="utf-8") as f:
            text = f.read()
        document = json.loads(text)
        self.assertEqual(document["mode"], "calls")
        self.assertEqual(document["strings"]["Paste"], ["ui/app.js"])
        self.assertEqual(document["strings"]["Search clips"], ["ui/app.js"])
        self.assertEqual(list(document["strings"]), sorted(document["strings"], key=lambda s: (s.lower(), s)))
        # One string to a line, and no line numbers, so that moving code does not change the file.
        self.assertIn('\n    "Paste": ["ui/app.js"],\n', text)
        self.assertEqual(run(["--root", self.tree, "--mode", "calls", "--check"])[0], 0)

    def test_a_change_of_the_interface_makes_the_list_out_of_date(self):
        run(["--root", self.tree, "--mode", "calls"])
        script = os.path.join(self.tree, "ui", "app.js")
        with open(script, encoding="utf-8") as f:
            source = f.read()
        with open(script, "w", encoding="utf-8") as f:
            f.write(source.replace("t('Paste')", "t('Paste It')"))
        status, _out, err = run(["--root", self.tree, "--mode", "calls", "--check"])
        self.assertEqual(status, 1)
        self.assertIn('new in the sources: "Paste It"', err)
        self.assertIn('no longer in the sources: "Paste"', err)
        self.assertIn("out of date", err)
        # Writing it again puts it right. Moving a line does not make it out of date.
        self.assertEqual(run(["--root", self.tree, "--mode", "calls"])[0], 0)
        with open(script, "w", encoding="utf-8") as f:
            f.write("\n\n" + source.replace("t('Paste')", "t('Paste It')"))
        self.assertEqual(run(["--root", self.tree, "--mode", "calls", "--check"])[0], 0)

    def test_the_other_mode_or_a_missing_list_is_out_of_date_too(self):
        self.assertEqual(run(["--root", self.tree, "--mode", "calls", "--check"])[0], 1)  # no list yet
        run(["--root", self.tree, "--mode", "calls"])
        self.assertEqual(run(["--root", self.tree, "--mode", "literals", "--check"])[0], 1)
        with open(self.list, "w", encoding="utf-8") as f:
            f.write("not json")
        self.assertEqual(run(["--root", self.tree, "--mode", "calls", "--check"])[0], 1)

    def test_without_a_mode_the_sources_are_read_as_the_list_was_made(self):
        # No list yet: the calls, which is how a wrapped interface is read.
        status, out, _err = run(["--root", self.tree])
        self.assertEqual(status, 0)
        self.assertIn("24 strings", out)
        self.assertIn("(calls mode)", out)
        self.assertEqual(run(["--root", self.tree, "--check"])[0], 0)
        self.assertEqual(extract.recorded_mode(self.list), "calls")
        # Asked once for the literals, it stays with them.
        self.assertIn("(literals mode)", run(["--root", self.tree, "--mode", "literals"])[1])
        status, out, _err = run(["--root", self.tree])
        self.assertIn("(literals mode)", out)
        self.assertEqual(run(["--root", self.tree, "--check"])[0], 0)
        self.assertEqual(extract.recorded_mode(self.list), "literals")
        self.assertEqual(sorted(extract.extract(self.tree)[0]), sorted(extract.extract(self.tree, "literals")[0]))
        # And back.
        self.assertIn("(calls mode)", run(["--root", self.tree, "--mode", "calls"])[1])
        self.assertEqual(sorted(extract.extract(self.tree)[0]), sorted(extract.extract(self.tree, "calls")[0]))
        # A list that cannot be read, or that names no mode, says nothing.
        for text in ["not json", "[]", '{"mode": "other"}', "{}"]:
            with open(self.list, "w", encoding="utf-8") as f:
                f.write(text)
            self.assertEqual(extract.recorded_mode(self.list), "calls", text)
        self.assertEqual(extract.recorded_mode(os.path.join(self.tree, "no such file")), "calls")

    def test_problems_fail_the_run_and_lint_adds_the_unmarked_text(self):
        shutil.copy(os.path.join(TREE, "ui", "broken.js"), os.path.join(self.tree, "ui", "broken.js"))
        status, _out, err = run(["--root", self.tree, "--mode", "calls"])
        self.assertEqual(status, 1)
        self.assertEqual(err.count("problem: "), 3)
        os.remove(os.path.join(self.tree, "ui", "broken.js"))
        self.assertEqual(run(["--root", self.tree, "--mode", "calls"])[0], 0)
        status, _out, err = run(["--root", self.tree, "--mode", "calls", "--lint"])
        self.assertEqual(status, 1)
        self.assertEqual(err.count("not marked for translation: "), 3)

    def test_where_prints_the_places(self):
        _status, out, _err = run(["--root", self.tree, "--mode", "calls", "--where"])
        self.assertIn('"Paste"  ui/app.js:15\n', out)


class ThisRepository(unittest.TestCase):
    """The real list, tools/i18n/strings.json, against the real sources."""

    def test_the_list_of_strings_is_up_to_date(self):
        status, _out, err = run(["--check"])
        self.assertEqual(status, 0, "tools/i18n/strings.json is out of date: run python3 -I tools/i18n_extract.py, then the converter\n" + err)

    def test_the_review_lists_name_nothing_twice_and_only_files_that_exist(self):
        review = extract.load_review(ROOT)
        self.assertEqual(set(review["not_shown"]) & set(review["same_in_every_language"]), set())
        for path in review["rust_functions"]:
            self.assertTrue(os.path.exists(os.path.join(ROOT, path)), path)
        strings, problems, _unmarked = extract.extract(ROOT)
        self.assertEqual(problems, [])
        # What the reviewed lists set aside is really not in the list.
        for text in list(review["not_shown"]) + list(review["same_in_every_language"]):
            self.assertNotIn(text, strings)


if __name__ == "__main__":
    unittest.main()
