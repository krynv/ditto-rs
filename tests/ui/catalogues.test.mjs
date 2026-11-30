// The translation catalogues in ui/lang/: every one is checked for what the interface relies on,
// and against the text the interface really shows.
//
//   node --test tests/ui/
import assert from 'node:assert/strict';
import { existsSync, readdirSync, readFileSync } from 'node:fs';
import { createRequire } from 'node:module';
import { test } from 'node:test';
import { fileURLToPath } from 'node:url';

const require = createRequire(import.meta.url);
const i18n = require('../../ui/i18n.js');
const root = fileURLToPath(new URL('../../', import.meta.url));
const text = (path) => readFileSync(root + path, 'utf8');
const json = (path) => JSON.parse(text(path));

const folder = 'ui/lang/';
const files = readdirSync(root + folder).filter((name) => name.endsWith('.json') && name !== 'index.json').sort();
const catalogues = files.map((name) => ({ name, code: name.slice(0, -'.json'.length), data: json(folder + name) }));
const index = json(folder + 'index.json');
const strings = json('tools/i18n/strings.json');
const known = new Set(Object.keys(strings.strings));
/** What to do when the catalogues and the interface have drifted apart. */
const REMAKE = "run python3 -I tools/i18n_extract.py, then python3 -I tools/i18n_convert.py with the folder of Ditto's language files (or with --prune, which needs none and only takes out what is no longer used)";
/** The character a decoder puts where bytes could not be read (U+FFFD). */
const UNREADABLE = String.fromCodePoint(0xfffd);
/** Texts that stand with any number but 1, so a language with several plurals needs forms of them. */
const COUNTED = [
  'Copied {count} clips', 'Delete {count} Clips', 'Paste {count} Clips', 'Reading {count} more images in the background.',
  'Sent {count} clips to {to}', 'Show more ({count} lines to go)', 'Show {count} unchanged lines', '{count} clips. This cannot be undone.',
  '{count} differences', '{count} images read.', '{count} lines', '{count} lines added', '{count} lines changed', '{count} lines removed',
];
/** The languages with more than one form for the numbers above 1. */
const SEVERAL_PLURALS = ['cs', 'hr', 'pl', 'ro', 'sk', 'sl', 'uk'];

/** Rust sources: every .rs file under the three crates. */
function rustFiles(dir) {
  const out = [];
  for (const entry of readdirSync(root + dir, { withFileTypes: true })) {
    const path = `${dir}/${entry.name}`;
    if (entry.isDirectory()) out.push(...rustFiles(path));
    else if (entry.name.endsWith('.rs')) out.push(path);
  }
  return out;
}
const interfaceFiles = [
  ...readdirSync(root + 'ui').filter((name) => /\.(js|html)$/.test(name)).map((name) => `ui/${name}`),
  ...['app/src', 'crates/ditto-core/src', 'crates/ditto-platform/src'].flatMap(rustFiles),
];
// A Rust string may run over the end of a line: a backslash there joins it to the next line's text.
const interfaceText = interfaceFiles.map((path) => (path.endsWith('.rs') ? text(path).replace(/\\\r?\n\s*/g, '') : text(path))).join('\n');

/** The ways a string is written down in a script, a page or Rust source. */
function written(key) {
  const escaped = (quote) => key.replace(/\\/g, '\\\\').replace(/\n/g, '\\n').replaceAll(quote, `\\${quote}`);
  return [`'${escaped("'")}'`, `"${escaped('"')}"`, `\`${escaped('`')}\``, `>${key}<`];
}

test('there is a catalogue for every language of Ditto but English and Russian', () => {
  assert.equal(catalogues.length, 28);
  // Russian is left out by the owner's choice; Ukrainian is offered.
  assert.ok(!catalogues.some((c) => c.code === 'ru') && !index.languages.some((l) => l.code === 'ru'));
  assert.ok(catalogues.some((c) => c.code === 'uk') && index.languages.some((l) => l.code === 'uk'));
  assert.deepEqual(catalogues.map((c) => c.code), [...new Set(catalogues.map((c) => c.code))], 'no code twice');
  assert.equal(existsSync(root + folder + 'en.json'), false, 'English is the text of the interface itself and has no catalogue');
});

for (const { name, code, data } of catalogues) {
  test(`${name}: says what language it is and who translated it`, () => {
    assert.deepEqual(Object.keys(data), ['language', 'strings', 'machine']);
    const language = data.language;
    assert.equal(language.code, code, 'the code is the name of the file');
    // A BCP 47 code in its usual spelling ("pt-BR", "zh-Hans").
    assert.deepEqual(Intl.getCanonicalLocales(code), [code]);
    assert.equal(i18n.cleanCode(code), code);
    for (const field of ['name', 'english_name', 'translators']) {
      assert.equal(typeof language[field], 'string', field);
      assert.ok(language[field].trim(), `${field} is empty`);
      assert.equal(language[field], language[field].trim(), field);
    }
    assert.equal(typeof language.notes, 'string');
    assert.ok(['ltr', 'rtl'].includes(language.direction), `direction: ${language.direction}`);
    // The direction is the one the Unicode data built into Node gives for the language.
    const locale = new Intl.Locale(code);
    const info = typeof locale.getTextInfo === 'function' ? locale.getTextInfo() : locale.textInfo;
    if (info) assert.equal(language.direction, info.direction, 'direction');
    assert.equal(language.source.project, 'Ditto');
    assert.match(language.source.version, /^\d+(\.\d+)+$/, 'the Ditto version the file came from');
    assert.match(language.source.file, /^[^/\\]+\.xml$/);
    assert.equal(typeof language.source.file_version, 'string');
    assert.equal(language.source.licence, 'GPL-3.0', "Ditto's licence");
    assert.deepEqual(Object.keys(language).sort(), ['code', 'direction', 'english_name', 'name', 'notes', 'source', 'translators']);
    assert.deepEqual(Object.keys(language.source).sort(), ['file', 'file_version', 'licence', 'project', 'version']);
  });

  test(`${name}: every entry translates a string the interface uses`, () => {
    const before = (a, b) => (a < b ? -1 : a > b ? 1 : 0);
    const inOrder = (keys) => [...keys].sort((a, b) => before(a.toLowerCase(), b.toLowerCase()) || before(a, b));
    const checkText = (english, translated) => {
      const where = `${JSON.stringify(english)} -> ${JSON.stringify(translated)}`;
      assert.equal(typeof translated, 'string', where);
      assert.ok(translated.trim(), `empty: ${where}`);
      assert.equal(translated, translated.trim(), `spaces at the ends: ${where}`);
      assert.deepEqual(i18n.placeholders(translated), i18n.placeholders(english), `placeholders: ${where}`);
      assert.equal(translated, translated.normalize('NFC'), where);
      // What is set apart from the direction of the text around it (code in Hebrew) is closed again.
      assert.equal(translated.split('\u2066').length, translated.split('\u2069').length, `direction isolates: ${where}`);
      // What belongs to Ditto's menus, not to the words: accelerator marks, a tab and a shortcut,
      // the two characters \n for a line break, a three-dot ellipsis where ours is one character.
      assert.doesNotMatch(translated, /&\w/u, `an accelerator mark: ${where}`);
      assert.doesNotMatch(translated, /(?!\n)\p{Cc}/u, `a control character: ${where}`);
      assert.ok(!translated.includes(UNREADABLE), `a character that could not be read: ${where}`);
      assert.ok(!translated.includes('\\n'), `a line break written as \\n: ${where}`);
      // Marks that steer the direction of text may follow the ellipsis: the translator put them there.
      if (english.endsWith('…')) assert.ok(translated.replace(/\p{Bidi_Control}+$/u, '').endsWith('…'), `our ellipsis: ${where}`);
      else assert.doesNotMatch(translated, /(\.\.\.|…)\p{Bidi_Control}*$/u, `an ellipsis the English does not have: ${where}`);
    };
    const checkKnown = (english) => assert.ok(known.has(english), `${JSON.stringify(english)} is not a string of the interface (tools/i18n/strings.json): ${REMAKE}`);

    // What Ditto's translators wrote.
    const people = Object.entries(data.strings);
    assert.ok(people.length > 0, 'it translates nothing');
    assert.deepEqual(Object.keys(data.strings), inOrder(Object.keys(data.strings)), 'the keys are in the order the converter writes');
    for (const [english, translated] of people) {
      checkKnown(english);
      checkText(english, translated);
      assert.notEqual(translated, english, `the same as the English, so it says nothing: ${english}`);
    }

    // What was translated by machine, for the strings no translator of Ditto's has.
    const machine = Object.entries(data.machine);
    assert.deepEqual(Object.keys(data.machine), inOrder(Object.keys(data.machine)), 'the keys are in the order the converter writes');
    const possible = new Set(Array.from({ length: 1001 }, (_, n) => i18n.pluralCategory(code, n)));
    for (const [english, value] of machine) {
      checkKnown(english);
      assert.equal(Object.hasOwn(data.strings, english), false, `${english}: what a person translated goes first and needs no machine`);
      const forms = typeof value === 'string' ? { other: value } : value;
      for (const translated of Object.values(forms)) {
        checkText(english, translated);
        assert.doesNotMatch(translated, /[\u2013\u2014]/, `a long dash: ${translated}`);
      }
      if (typeof value === 'string') continue;
      assert.match(english, /\{(count|seconds)\}/, `${english}: forms are for a text that stands with a number`);
      assert.deepEqual(Object.keys(forms), i18n.CATEGORIES.filter((c) => c in forms), `${english}: the plural categories, in their order`);
      assert.ok('other' in forms && Object.keys(forms).length > 1, `${english}: "other" and at least one more`);
      for (const category of Object.keys(forms)) assert.ok(category === 'other' || possible.has(category), `${english}: ${code} has no "${category}"`);
      // Every number but 1 finds its own form (1 has a string of its own).
      for (let n = 0; n <= 1000; n += 1) {
        if (n === 1) continue;
        const category = i18n.pluralCategory(code, n);
        assert.ok(category in forms, `${english}: no form "${category}", which ${n} takes`);
      }
    }
    for (const english of COUNTED) {
      const value = data.machine[english] ?? data.strings[english];
      if (SEVERAL_PLURALS.includes(code)) assert.equal(typeof value, 'object', `${english} needs the forms of ${code}`);
      else assert.equal(typeof value, 'string', `${english} needs no forms in ${code}`);
    }

    // The translator of the interface takes every entry as it is.
    const read = i18n.readCatalogue(data);
    assert.equal(read.strings.size, people.length + machine.length);
  });

  test(`${name}: nothing is left in English`, () => {
    const translated = new Set([...Object.keys(data.strings), ...Object.keys(data.machine)]);
    const missing = [...known].filter((english) => !translated.has(english));
    assert.deepEqual(missing, [], `translate these in tools/i18n/machine/${name}, then ${REMAKE}`);
  });

  test(`${name}: the machine part is the one in tools/i18n/machine`, () => {
    const source = json(`tools/i18n/machine/${name}`);
    assert.deepEqual(Object.keys(source), ['about', 'strings']);
    assert.match(source.about, /translated by machine/);
    assert.match(source.about, /not checked by a speaker/);
    assert.deepEqual(source.strings, data.machine, REMAKE);
  });

  test(`${name}: holds no string the interface has stopped using`, () => {
    for (const english of [...Object.keys(data.strings), ...Object.keys(data.machine)]) {
      assert.ok(written(english).some((form) => interfaceText.includes(form)), `${JSON.stringify(english)} is translated but no longer written anywhere in ui/ or the Rust sources: ${REMAKE}`);
    }
  });
}

test('the list of languages agrees with the catalogues', () => {
  assert.deepEqual(Object.keys(index).sort(), ['about', 'languages', 'strings']);
  assert.equal(index.strings, known.size, 'how many strings the interface has');
  assert.deepEqual(index.languages.map((l) => l.english_name), index.languages.map((l) => l.english_name).sort(), 'in the order of the English names');
  const english = index.languages.filter((l) => l.code === 'en');
  assert.deepEqual(english, [{ ...i18n.SOURCE_LANGUAGE, translated: index.strings }]);
  assert.equal(index.languages.length, catalogues.length + 1);
  for (const { code, data } of catalogues) {
    const { name, english_name, direction, translators } = data.language;
    assert.deepEqual(index.languages.find((l) => l.code === code), { code, name, english_name, direction, translators, translated: Object.keys(data.strings).length, machine: Object.keys(data.machine).length }, code);
  }
  // Hebrew and Persian are the two that run from right to left.
  assert.deepEqual(index.languages.filter((l) => l.direction === 'rtl').map((l) => l.code).sort(), ['fa', 'he']);
});

test('the program credits Ditto\'s translators and says nothing about machines', () => {
  // The owner's choice. How a text was translated is kept in tools/i18n/machine, for whoever works on it.
  assert.deepEqual([...known].filter((english) => /\bby machine\b|machine translat|checked by a speaker/i.test(english)), []);
  assert.ok(known.has("{translated} of {strings} texts come from Ditto's translators. Credit: {translators}."));
});

test('there is a machine file for every catalogue and for nothing else', () => {
  assert.deepEqual(readdirSync(root + 'tools/i18n/machine').sort(), files);
});

test('the list of strings names real files and holds text only', () => {
  assert.ok(['literals', 'calls'].includes(strings.mode));
  assert.ok(known.size > 100);
  for (const [english, places] of Object.entries(strings.strings)) {
    assert.ok(english && english === english.trim(), JSON.stringify(english));
    assert.ok(Array.isArray(places) && places.length > 0, english);
    for (const place of places) assert.ok(existsSync(root + place), `${place} (for ${JSON.stringify(english)})`);
  }
  // Decisions of a reader about single strings must be about strings that still exist.
  const review = json('tools/i18n/review.json');
  for (const entry of [...review.withheld, ...review.not_from, ...(review.same_as || [])]) {
    assert.ok(known.has(entry.source), `tools/i18n/review.json names ${JSON.stringify(entry.source)}, which the interface no longer uses`);
    assert.ok(entry.reason && entry.reason.trim(), `${entry.source}: say why`);
    if (entry.languages && entry.languages !== 'all') for (const code of entry.languages) assert.ok(catalogues.some((c) => c.code === code), `${entry.source}: no language ${code}`);
  }
  // A text of Ditto's that a reader called the same as one of ours differs from it in spelling or
  // punctuation only: the same number of words. It is never a way to take another wording.
  for (const entry of review.same_as || []) {
    for (const dittos of [entry.ditto].flat()) {
      assert.notEqual(dittos, entry.source);
      assert.equal(dittos.split(/\s+/).length, entry.source.split(/\s+/).length, `${entry.source}: ${dittos} is another wording`);
    }
  }
  for (const entry of review.withheld) {
    for (const { code, data } of catalogues) {
      if (entry.languages === 'all' || entry.languages.includes(code)) assert.equal(data.strings[entry.source], undefined, `${code}: ${entry.source} is withheld`);
    }
  }
});

test('what the pages mark for translation is in the list of strings', () => {
  const marks = [];
  const pages = readdirSync(root + 'ui').filter((name) => name.endsWith('.html')).map((name) => `ui/${name}`);
  for (const page of ['ui/compare.html', 'ui/index.html', 'ui/settings.html']) assert.ok(pages.includes(page), `${page} is one of the pages`);
  for (const page of pages) {
    for (const [, tag, attributes, inner] of text(page).matchAll(/<([a-z0-9]+)((?:\s+[a-z0-9-]+(?:="[^"]*")?)*)\s*>([^<]*)/g)) {
      const attribute = (name) => {
        const found = new RegExp(`\\s${name}(?:="([^"]*)")?(?=\\s|$)`).exec(attributes);
        return found ? found[1] || '' : null;
      };
      if (attribute('data-i18n') !== null) marks.push([page, tag, attribute('data-i18n') || inner.replace(/\s+/g, ' ').trim()]);
      for (const name of i18n.TEXT_ATTRIBUTES) {
        if (attribute(`data-i18n-${name}`) !== null) marks.push([page, `${tag} ${name}`, attribute(`data-i18n-${name}`) || attribute(name) || '']);
      }
    }
  }
  assert.ok(marks.length >= 10, `only ${marks.length} marks were found`);
  for (const [page, where, key] of marks) {
    assert.ok(key, `${page}: <${where}> is marked but has no text`);
    assert.ok(known.has(key), `${page}: <${where}> marks ${JSON.stringify(key)}, which is not in tools/i18n/strings.json`);
  }
});
