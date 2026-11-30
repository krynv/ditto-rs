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
const interfaceText = interfaceFiles.map(text).join('\n');

/** The ways a string is written down in a script, a page or Rust source. */
function written(key) {
  const escaped = (quote) => key.replace(/\\/g, '\\\\').replace(/\n/g, '\\n').replaceAll(quote, `\\${quote}`);
  return [`'${escaped("'")}'`, `"${escaped('"')}"`, `\`${escaped('`')}\``, `>${key}<`];
}

test('there is a catalogue for every language of Ditto but English', () => {
  assert.equal(catalogues.length, 29);
  assert.deepEqual(catalogues.map((c) => c.code), [...new Set(catalogues.map((c) => c.code))], 'no code twice');
  assert.equal(existsSync(root + folder + 'en.json'), false, 'English is the text of the interface itself and has no catalogue');
});

for (const { name, code, data } of catalogues) {
  test(`${name}: says what language it is and who translated it`, () => {
    assert.deepEqual(Object.keys(data).sort(), ['language', 'strings']);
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
    const entries = Object.entries(data.strings);
    assert.ok(entries.length > 0, 'it translates nothing');
    // In the order tools/i18n_convert.py writes them: by the lower-case text, then the text.
    const before = (a, b) => (a < b ? -1 : a > b ? 1 : 0);
    assert.deepEqual(Object.keys(data.strings), Object.keys(data.strings).sort((a, b) => before(a.toLowerCase(), b.toLowerCase()) || before(a, b)), 'the keys are in the order the converter writes');
    for (const [english, translated] of entries) {
      const where = `${JSON.stringify(english)} -> ${JSON.stringify(translated)}`;
      assert.ok(known.has(english), `${JSON.stringify(english)} is not a string of the interface (tools/i18n/strings.json): ${REMAKE}`);
      assert.equal(typeof translated, 'string', where);
      assert.ok(translated.trim(), `empty: ${where}`);
      assert.equal(translated, translated.trim(), `spaces at the ends: ${where}`);
      assert.notEqual(translated, english, `the same as the English, so it says nothing: ${where}`);
      assert.deepEqual(i18n.placeholders(translated), i18n.placeholders(english), `placeholders: ${where}`);
      assert.equal(translated, translated.normalize('NFC'), where);
      // What belongs to Ditto's menus, not to the words: accelerator marks, a tab and a shortcut,
      // the two characters \n for a line break, a three-dot ellipsis where ours is one character.
      assert.doesNotMatch(translated, /&\w/u, `an accelerator mark: ${where}`);
      assert.doesNotMatch(translated, /(?!\n)\p{Cc}/u, `a control character: ${where}`);
      assert.ok(!translated.includes(UNREADABLE), `a character that could not be read: ${where}`);
      assert.ok(!translated.includes('\\n'), `a line break written as \\n: ${where}`);
      // Marks that steer the direction of text may follow the ellipsis: the translator put them there.
      if (english.endsWith('…')) assert.ok(translated.replace(/\p{Bidi_Control}+$/u, '').endsWith('…'), `our ellipsis: ${where}`);
      else assert.doesNotMatch(translated, /(\.\.\.|…)\p{Bidi_Control}*$/u, `an ellipsis the English does not have: ${where}`);
    }
    // The translator of the interface takes every entry as it is.
    const read = i18n.readCatalogue(data);
    assert.equal(read.strings.size, entries.length);
  });

  test(`${name}: holds no string the interface has stopped using`, () => {
    for (const english of Object.keys(data.strings)) {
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
    assert.deepEqual(index.languages.find((l) => l.code === code), { code, name, english_name, direction, translators, translated: Object.keys(data.strings).length }, code);
  }
  // Hebrew and Persian are the two that run from right to left.
  assert.deepEqual(index.languages.filter((l) => l.direction === 'rtl').map((l) => l.code).sort(), ['fa', 'he']);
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
