// The translator of the interface (ui/i18n.js): looking a string up, placeholders, falling back
// to English, switching language, direction, and what it does to a page.
//
//   node --test tests/ui/
import assert from 'node:assert/strict';
import { readdirSync, readFileSync } from 'node:fs';
import { createRequire } from 'node:module';
import { test } from 'node:test';

const require = createRequire(import.meta.url);
const i18n = require('../../ui/i18n.js');
const read = (path) => readFileSync(new URL(path, import.meta.url), 'utf8');
const shared = JSON.parse(read('./fixtures/lookup-cases.json'));

/** Made-up catalogues: the "translations" are marked text, not a real language. */
const catalogue = (code, strings, direction = 'ltr') => ({
  language: { code, name: `Name of ${code}`, english_name: `English name of ${code}`, direction, translators: 'Nobody' },
  strings,
});
const CATALOGUES = {
  de: catalogue('de', { Paste: '[de] Paste', 'Delete this clip?': '[de] one', 'Delete {count} clips?': '[de] {count} many', 'Reset to Defaults': '[de] Reset', Menu: '[de] Menu', 'Type to search': '[de] Type' }),
  fr: catalogue('fr', { Paste: '[fr] Paste' }),
  he: catalogue('he', { Paste: '[he] Paste', Menu: '[he] Menu' }, 'rtl'),
  'pt-BR': catalogue('pt-BR', { Paste: '[pt-BR] Paste' }),
};

/** A translator fed from CATALOGUES, with a note of every load and every change. */
function translator(extra = {}) {
  const loads = [];
  const applied = [];
  const t = i18n.createI18n({
    loadCatalogue: async (code) => {
      loads.push(code);
      return CATALOGUES[code] || null;
    },
    onApply: (language) => applied.push(language.code),
    ...extra,
  });
  return { t, loads, applied };
}

test('placeholders are filled and unknown ones are left as written', () => {
  assert.equal(i18n.format('Delete {count} clips?', { count: 7 }), 'Delete 7 clips?');
  assert.equal(i18n.format('{a}{b}{a}', { a: 'x', b: 'y' }), 'xyx');
  assert.equal(i18n.format('Moved to {name}'), 'Moved to {name}');
  assert.equal(i18n.format('Moved to {name}', {}), 'Moved to {name}');
  assert.equal(i18n.format('{name} and {other}', { name: 'A' }), 'A and {other}');
  // null and undefined are not values: the placeholder shows, the word "undefined" never does.
  assert.equal(i18n.format('Group: {name}', { name: undefined }), 'Group: {name}');
  assert.equal(i18n.format('Group: {name}', { name: null }), 'Group: {name}');
  assert.equal(i18n.format('{n} left', { n: 0 }), '0 left');
  assert.equal(i18n.format('{n}', { n: false }), 'false');
  // Not placeholders.
  for (const plain of ['{}', '{ name }', '{name', 'name}', '{na me}', '100%', '{a-b}']) {
    assert.equal(i18n.format(plain, { name: 'X', a: 'X' }), plain);
  }
  assert.equal(i18n.format('{{name}', { name: 'X' }), '{X');
  // A value is put in as it is: it is not read again, and `$` has no special meaning.
  assert.equal(i18n.format('{a}', { a: '{b}', b: 'no' }), '{b}');
  assert.equal(i18n.format('{a}', { a: '$& $1 $$' }), '$& $1 $$');
  // Names every object has are not parameters.
  assert.equal(i18n.format('{constructor} {toString} {hasOwnProperty}', {}), '{constructor} {toString} {hasOwnProperty}');
  assert.deepEqual(i18n.placeholders('{b} {a} {b} {a_1} {} { x }'), ['a', 'a_1', 'b']);
});

test('before a language is chosen everything is English', () => {
  const { t } = translator();
  assert.equal(t.language, 'en');
  assert.equal(t.direction, 'ltr');
  assert.deepEqual(t.info(), i18n.SOURCE_LANGUAGE);
  assert.equal(t.t('Paste'), 'Paste');
  assert.equal(t.t('Delete {count} clips?', { count: 3 }), 'Delete 3 clips?');
  assert.equal(t.t(''), '');
  assert.equal(t.t(null), '');
  assert.equal(t.t(undefined), '');
  assert.equal(t.t(42), '42');
  assert.equal(t.mark('Wildcard'), 'Wildcard');
});

test('the shared cases: the interface and the program translate alike', async () => {
  const t = i18n.createI18n({ loadCatalogue: async () => shared.catalogue });
  assert.equal(await t.setLanguage('xx'), 'xx');
  assert.ok(shared.cases.length >= 10);
  for (const c of shared.cases) {
    assert.equal(t.t(c.english, c.params), c.expected, c.why);
  }
});

test('a catalogue is read defensively', () => {
  const read = i18n.readCatalogue(shared.catalogue);
  assert.equal(read.language.code, 'xx');
  // Blank, lost or extra placeholders, numbers, null, lists: left out.
  for (const dropped of ['Cancel', 'Blank', 'Copied {count} clips', 'Yes', 'Not text', 'Nothing', 'A list']) {
    assert.equal(read.strings.has(dropped), false, dropped);
  }
  assert.equal(read.strings.get('Paste'), 'Etsap');
  for (const bad of [null, undefined, 7, 'text', [], {}, { strings: {} }, { language: { code: 'de' } }, { language: { code: 'de' }, strings: 'x' }, { language: { code: '../de' }, strings: {} }]) {
    assert.equal(i18n.readCatalogue(bad), null, JSON.stringify(bad));
  }
  // A direction that is not "rtl" is left to right.
  assert.equal(i18n.readCatalogue({ language: { code: 'de', direction: 'sideways' }, strings: {} }).language.direction, 'ltr');
  assert.equal(i18n.readCatalogue({ language: { code: 'he', direction: 'rtl' }, strings: {} }).language.direction, 'rtl');
});

test('switching language changes what t() gives, and back', async () => {
  const { t, loads } = translator();
  assert.equal(await t.setLanguage('de'), 'de');
  assert.equal(t.language, 'de');
  assert.equal(t.t('Paste'), '[de] Paste');
  // What German does not have is English.
  assert.equal(t.t('Paste Plain Text Only'), 'Paste Plain Text Only');
  assert.equal(await t.setLanguage('fr'), 'fr');
  assert.equal(t.t('Paste'), '[fr] Paste');
  assert.equal(t.t('Menu'), 'Menu');
  assert.equal(await t.setLanguage('en'), 'en');
  assert.equal(t.t('Paste'), 'Paste');
  assert.equal(await t.setLanguage('pt-BR'), 'pt-BR');
  assert.equal(t.t('Paste'), '[pt-BR] Paste');
  // English needs no file, and a catalogue is fetched once.
  await t.setLanguage('de');
  assert.deepEqual(loads, ['de', 'fr', 'pt-BR']);
});

test('direction follows the language', async () => {
  const { t } = translator();
  await t.setLanguage('he');
  assert.equal(t.direction, 'rtl');
  assert.equal(t.info().name, 'Name of he');
  await t.setLanguage('de');
  assert.equal(t.direction, 'ltr');
  await t.setLanguage('he');
  await t.setLanguage('en');
  assert.equal(t.direction, 'ltr');
});

test('a language that is missing or broken is English, and never an error', async () => {
  const broken = { throws: () => { throw new Error('no'); }, rejects: () => Promise.reject(new Error('no')), text: () => 'not a catalogue', list: () => [], empty: () => ({}), nothing: () => undefined };
  for (const [name, load] of Object.entries(broken)) {
    const t = i18n.createI18n({ loadCatalogue: load });
    await t.setLanguage('de');
    assert.equal(t.language, 'en', name);
    assert.equal(t.t('Paste'), 'Paste', name);
  }
  // Without a loader at all.
  const bare = i18n.createI18n();
  assert.equal(await bare.setLanguage('de'), 'en');
  assert.deepEqual(await bare.languages(), { strings: 0, languages: [{ ...i18n.SOURCE_LANGUAGE }] });
  // A language that failed is asked for again next time, as it may only have been out of reach.
  const { t, loads } = translator();
  assert.equal(await t.setLanguage('xx'), 'en');
  assert.equal(await t.setLanguage('xx'), 'en');
  assert.deepEqual(loads, ['xx', 'xx']);
  // Falling back from a language to a missing one leaves English, not the language before.
  await t.setLanguage('de');
  assert.equal(await t.setLanguage('xx'), 'en');
  assert.equal(t.t('Paste'), 'Paste');
});

test('only a language code reaches the loader', async () => {
  const { t, loads } = translator();
  for (const odd of ['../de', 'de/../fr', 'de.json', 'lang/de', '', ' ', 'a'.repeat(9), 'a-b-c-d-e', 'dé', 'de fr', null, undefined, 42, {}, ['de']]) {
    assert.equal(await t.setLanguage(odd), 'en', String(odd));
  }
  assert.deepEqual(loads, []);
  assert.equal(await t.setLanguage(' de '), 'de');
  assert.equal(i18n.cleanCode('zh-Hans'), 'zh-Hans');
  assert.equal(i18n.cleanCode('EN'), 'EN');
  // English in any capitals needs no catalogue.
  assert.equal(await t.setLanguage('EN'), 'en');
  assert.deepEqual(loads, ['de']);
});

test('listeners hear of each change of language and of nothing else', async () => {
  const { t, applied } = translator();
  const heard = [];
  const stop = t.onChange((change) => heard.push(change));
  t.onChange(() => { throw new Error('a broken listener must not stop the others'); });
  const later = [];
  t.onChange((change) => later.push(change.language));
  const error = console.error;
  console.error = () => {};
  try {
    await t.setLanguage('en'); // already English: applied once (the first time), nobody is told
    await t.setLanguage('he');
    await t.setLanguage('he'); // the same again: nothing happens
    await t.setLanguage('de');
    stop();
    await t.setLanguage('en');
    await t.setLanguage('nowhere'); // still English
  } finally {
    console.error = error;
  }
  assert.deepEqual(heard, [{ language: 'he', direction: 'rtl' }, { language: 'de', direction: 'ltr' }]);
  assert.deepEqual(later, ['he', 'de', 'en']);
  assert.deepEqual(applied, ['en', 'he', 'de', 'en']);
});

test('the last language asked for wins, whichever catalogue arrives first', async () => {
  const waiting = {};
  const t = i18n.createI18n({ loadCatalogue: (code) => new Promise((resolve) => { waiting[code] = () => resolve(CATALOGUES[code]); }) });
  const first = t.setLanguage('de');
  const second = t.setLanguage('fr');
  await Promise.resolve();
  waiting.fr();
  assert.equal(await second, 'fr');
  waiting.de(); // German arrives late and must not take over
  assert.equal(await first, 'fr');
  assert.equal(t.t('Paste'), '[fr] Paste');
  // English asked for while a catalogue is on its way.
  const slow = t.setLanguage('he');
  assert.equal(await t.setLanguage('en'), 'en');
  await Promise.resolve();
  waiting.he();
  assert.equal(await slow, 'en');
  assert.equal(t.direction, 'ltr');
});

test('counts choose between two strings', async () => {
  const { t } = translator();
  assert.equal(t.tn('Delete this clip?', 'Delete {count} clips?', 1), 'Delete this clip?');
  assert.equal(t.tn('Delete this clip?', 'Delete {count} clips?', 3), 'Delete 3 clips?');
  assert.equal(t.tn('Delete this clip?', 'Delete {count} clips?', 0), 'Delete 0 clips?');
  assert.equal(t.tn('{count} clip in {group}', '{count} clips in {group}', 1, { group: 'Tips' }), '1 clip in Tips');
  assert.equal(t.tn('{count} clip in {group}', '{count} clips in {group}', 12, { group: 'Tips' }), '12 clips in Tips');
  assert.equal(t.tn('one', 'other', '1'), 'one');
  await t.setLanguage('de');
  assert.equal(t.tn('Delete this clip?', 'Delete {count} clips?', 1), '[de] one');
  assert.equal(t.tn('Delete this clip?', 'Delete {count} clips?', 5), '[de] 5 many');
});

test('which form stands with a number is what Unicode says, in every language offered', () => {
  const plurals = JSON.parse(read('./fixtures/plural-cases.json'));
  const codes = readdirSync(new URL('../../ui/lang/', import.meta.url)).filter((name) => name.endsWith('.json') && name !== 'index.json').map((name) => name.slice(0, -'.json'.length));
  assert.deepEqual(Object.keys(plurals.languages).sort(), [...codes].sort(), 'the shared cases cover the languages there are');
  for (const [code, expected] of Object.entries(plurals.languages)) {
    assert.deepEqual(plurals.numbers.map((n) => i18n.pluralCategory(code, n)), expected, code);
  }
  // Node carries the Unicode data itself: every whole number up to 3000 agrees with it.
  for (const code of codes) {
    const rules = new Intl.PluralRules(code);
    for (let n = 0; n <= 3000; n += 1) assert.equal(i18n.pluralCategory(code, n), rules.select(n), `${code}: ${n}`);
  }
  // What is not a whole number has no form of its own, and a language nobody knows counts like English.
  for (const odd of [1.5, -1, NaN, Infinity, '1', null, undefined]) assert.equal(i18n.pluralCategory('pl', odd), 'other', String(odd));
  assert.deepEqual([0, 1, 2].map((n) => i18n.pluralCategory('xx', n)), ['other', 'one', 'other']);
  assert.deepEqual(i18n.CATEGORIES, ['one', 'two', 'few', 'many', 'other']);
});

/** A translator with one catalogue in use. */
async function speaking(data) {
  const t = i18n.createI18n({ loadCatalogue: async () => data });
  assert.equal(await t.setLanguage(data.language.code), data.language.code);
  return t;
}

test('a count takes the form its language has for it', async () => {
  const one = '{count} line in {name}';
  const other = '{count} lines in {name}';
  const t = await speaking({ ...catalogue('sl', {}), machine: { [one]: '{count} vrstica v {name}', [other]: { one: '{count} VRSTICA v {name}', two: '{count} vrstici v {name}', few: '{count} vrstice v {name}', other: '{count} vrstic v {name}' } } });
  const say = (n) => t.tn(one, other, n, { name: 'A' });
  // 1 has a string of its own; 101 takes the form for one of the other string.
  assert.deepEqual([1, 2, 3, 4, 5, 0, 100, 101, 102, 103].map(say), [
    '1 vrstica v A', '2 vrstici v A', '3 vrstice v A', '4 vrstice v A', '5 vrstic v A', '0 vrstic v A', '100 vrstic v A', '101 VRSTICA v A', '102 vrstici v A', '103 vrstice v A',
  ]);
  // The number may be shown in another way than it is counted.
  assert.equal(t.tn(one, other, 1002, { name: 'A', count: '1.002' }), '1.002 vrstici v A');
  // A fraction, and text that is a number.
  assert.equal(say(1.5), '1.5 vrstic v A');
  assert.equal(say('2'), '2 vrstici v A');
  // The same string for both: 1 is told apart by its form alone.
  const both = await speaking({ ...catalogue('cs', {}), machine: { '{count} added': { one: 'přidán {count}', few: 'přidány {count}', other: 'přidáno {count}' } } });
  assert.deepEqual([1, 2, 5].map((n) => both.tn('{count} added', '{count} added', n)), ['přidán 1', 'přidány 2', 'přidáno 5']);
  // Looked up without a number, a text with forms gives the one for "other".
  assert.equal(both.t('{count} added', { count: 2 }), 'přidáno 2');
  // A form that is missing is the one for "other", never English and never nothing.
  const few = await speaking({ ...catalogue('pl', {}), machine: { [other]: { few: '{count} wiersze {name}', other: '{count} wiersza {name}' } } });
  assert.deepEqual([2, 5].map((n) => few.tn(one, other, n, { name: 'A' })), ['2 wiersze A', '5 wiersza A']);
  assert.equal(few.tn(one, other, 1, { name: 'A' }), '1 line in A', 'what is not translated is English');
});

test('forms that cannot be used are left out', () => {
  const other = '{count} lines';
  const usable = { few: '{count} a', other: '{count} b' };
  const odd = {
    'no "other"': { few: '{count} a' },
    'a category that does not exist': { ...usable, several: '{count} c' },
    'a form that lost the number': { ...usable, few: 'a' },
    'a form with another placeholder': { ...usable, few: '{count} {name}' },
    'an empty form': { ...usable, few: ' ' },
    'a form that is not text': { ...usable, few: 7 },
    'forms inside a form': { ...usable, few: usable },
    'no forms': {},
    'a list': ['{count} a', '{count} b'],
  };
  for (const [why, value] of Object.entries(odd)) {
    assert.equal(i18n.readCatalogue({ ...catalogue('cs', {}), machine: { [other]: value } }).strings.has(other), false, why);
  }
  assert.deepEqual(i18n.readCatalogue({ ...catalogue('cs', {}), machine: { [other]: usable } }).strings.get(other), new Map(Object.entries(usable)));
  // Forms may stand among what people wrote as well.
  assert.deepEqual(i18n.readCatalogue(catalogue('cs', { [other]: usable })).strings.get(other), new Map(Object.entries(usable)));
});

test('what a person translated goes before what a machine did', async () => {
  const data = { ...catalogue('de', { Paste: '[person] Paste', 'Moved to {name}': 'the placeholder is lost', Blank: ' ' }), machine: { Paste: '[machine] Paste', Menu: '[machine] Menu', 'Moved to {name}': '[machine] {name}', Blank: '[machine] Blank' } };
  const t = await speaking(data);
  assert.equal(t.t('Paste'), '[person] Paste');
  assert.equal(t.t('Menu'), '[machine] Menu');
  // A person's text that cannot be shown leaves the place to the machine's.
  assert.equal(t.t('Moved to {name}', { name: 'A' }), '[machine] A');
  assert.equal(t.t('Blank'), '[machine] Blank');
  assert.equal(t.t('Cancel'), 'Cancel');
  // A catalogue without that part, or with something else in its place, is one that people wrote alone.
  for (const machine of [undefined, null, 7, 'text', true]) {
    assert.deepEqual([...i18n.readCatalogue({ ...catalogue('de', { Paste: 'x' }), machine }).strings], [['Paste', 'x']], String(machine));
  }
});

test('numbers are written as the language writes them', async () => {
  const { t } = translator();
  assert.equal(t.number(1234567), '1,234,567');
  await t.setLanguage('de');
  assert.equal(t.number(1234567), '1.234.567');
  await t.setLanguage('en');
  assert.equal(t.number(0), '0');
});

test('the list of languages comes from the loader, and is English alone without one', async () => {
  let calls = 0;
  const list = { strings: 10, languages: [{ code: 'en', name: 'English', english_name: 'English', direction: 'ltr', translated: 10 }, { code: 'de', name: 'Deutsch', english_name: 'German', direction: 'ltr', translators: 'Somebody', translated: 4 }, { code: '../x', name: 'Bad' }, { code: 'fr' }, null] };
  const t = i18n.createI18n({ loadLanguages: async () => { calls += 1; return calls === 1 ? null : list; } });
  // Nothing to be had: English, and not remembered.
  assert.deepEqual(await t.languages(), { strings: 0, languages: [{ ...i18n.SOURCE_LANGUAGE }] });
  const got = await t.languages();
  assert.equal(got.strings, 10);
  assert.deepEqual(got.languages.map((l) => l.code), ['en', 'de']); // entries without a proper code or a name are dropped
  await t.languages();
  assert.equal(calls, 2);
  const failing = i18n.createI18n({ loadLanguages: () => Promise.reject(new Error('no')) });
  assert.equal((await failing.languages()).languages.length, 1);
});

// ---- the page ---------------------------------------------------------------------------------

class FakeElement {
  constructor(attributes = {}, text = '') {
    this.attributes = new Map(Object.entries(attributes));
    this.textContent = text;
  }

  getAttribute(name) { return this.attributes.has(name) ? this.attributes.get(name) : null; }

  setAttribute(name, value) { this.attributes.set(name, String(value)); }
}

function fakeWindow({ elements = [], invoke, fetch } = {}) {
  const documentElement = new FakeElement({ lang: 'en' });
  const document = {
    documentElement,
    querySelectorAll(selector) {
      const marker = /^\[([a-z0-9-]+)\]$/.exec(selector);
      assert.ok(marker, `an unexpected selector: ${selector}`);
      return elements.filter((e) => e.attributes.has(marker[1]));
    },
  };
  const window = { document, Ditto: {} };
  if (invoke) window.Ditto.invoke = invoke;
  if (fetch) window.fetch = fetch;
  return window;
}

const answering = (catalogues) => async (command, args) => {
  if (command === 'language_catalogue') return catalogues[args.code] || null;
  if (command === 'list_languages') return { strings: 6, languages: [{ code: 'en', name: 'English' }, { code: 'de', name: 'Deutsch' }] };
  throw new Error(`unknown command ${command}`);
};

test('a window gets Ditto.t, Ditto.tn, Ditto.setLanguage and Ditto.i18n', async () => {
  const window = fakeWindow({ invoke: answering(CATALOGUES) });
  const made = i18n.install(window);
  const D = window.Ditto;
  assert.equal(D.i18n, made);
  assert.equal(D.t('Paste'), 'Paste');
  assert.equal(await D.setLanguage('de'), 'de');
  assert.equal(D.t('Paste'), '[de] Paste');
  assert.equal(D.tn('Delete this clip?', 'Delete {count} clips?', 2), '[de] 2 many');
  assert.deepEqual((await D.i18n.languages()).languages.map((l) => l.code), ['en', 'de']);
  // A page without the helpers of common.js still gets a translator.
  const bare = { document: fakeWindow().document };
  i18n.install(bare);
  assert.equal(bare.Ditto.t('Paste'), 'Paste');
  assert.equal(await bare.Ditto.setLanguage('de'), 'en');
});

test('the page is told its language and direction', async () => {
  const window = fakeWindow({ invoke: answering(CATALOGUES) });
  i18n.install(window);
  const html = window.document.documentElement;
  await window.Ditto.setLanguage('he');
  assert.equal(html.getAttribute('lang'), 'he');
  assert.equal(html.getAttribute('dir'), 'rtl');
  await window.Ditto.setLanguage('pt-BR');
  assert.equal(html.getAttribute('lang'), 'pt-BR');
  assert.equal(html.getAttribute('dir'), 'ltr');
  await window.Ditto.setLanguage('he');
  await window.Ditto.setLanguage('en');
  assert.equal(html.getAttribute('lang'), 'en');
  assert.equal(html.getAttribute('dir'), 'ltr');
});

test('text marked in the page is translated, and comes back', async () => {
  const button = new FakeElement({ 'data-i18n': '' }, '\n   Reset to\n   Defaults ');
  const keyed = new FakeElement({ 'data-i18n': 'Menu' }, 'whatever is written here');
  const input = new FakeElement({ placeholder: 'Type to search', 'data-i18n-placeholder': '', 'aria-label': 'Search clips', 'data-i18n-aria-label': '' });
  const titled = new FakeElement({ title: 'Menu', 'data-i18n-title': '' });
  const empty = new FakeElement({ 'data-i18n': '', 'data-i18n-alt': '' }, '   ');
  const plain = new FakeElement({ title: 'Menu' }, 'Paste');
  // An element that holds others (here an icon) is not text: writing it would take them out.
  const withIcon = new FakeElement({ 'data-i18n': 'Menu', title: 'Menu', 'data-i18n-title': '' }, 'Menu');
  withIcon.childElementCount = 1;
  const window = fakeWindow({ elements: [button, keyed, input, titled, empty, plain, withIcon], invoke: answering(CATALOGUES) });
  i18n.install(window);
  const D = window.Ditto;

  await D.setLanguage('de');
  assert.equal(withIcon.textContent, 'Menu', 'left as it is');
  assert.equal(withIcon.getAttribute('title'), '[de] Menu', 'its attributes are translated all the same');
  assert.equal(button.textContent, '[de] Reset');
  assert.equal(button.getAttribute('data-i18n'), 'Reset to Defaults', 'the English text is kept as the key');
  assert.equal(keyed.textContent, '[de] Menu');
  assert.equal(input.getAttribute('placeholder'), '[de] Type');
  assert.equal(input.getAttribute('aria-label'), 'Search clips', 'German has no word for it: English');
  assert.equal(titled.getAttribute('title'), '[de] Menu');
  // Nothing to translate, nothing touched; and what is not marked is left alone.
  assert.equal(empty.textContent, '   ');
  assert.equal(empty.getAttribute('alt'), null);
  assert.equal(plain.textContent, 'Paste');
  assert.equal(plain.getAttribute('title'), 'Menu');

  await D.setLanguage('he');
  assert.equal(button.textContent, 'Reset to Defaults');
  assert.equal(keyed.textContent, '[he] Menu');
  assert.equal(titled.getAttribute('title'), '[he] Menu');
  assert.equal(input.getAttribute('placeholder'), 'Type to search');

  await D.setLanguage('en');
  assert.equal(button.textContent, 'Reset to Defaults');
  assert.equal(keyed.textContent, 'Menu');
  assert.equal(input.getAttribute('placeholder'), 'Type to search');
  assert.equal(titled.getAttribute('title'), 'Menu');

  // Something added to the page later is translated on request.
  await D.setLanguage('de');
  const later = new FakeElement({ 'data-i18n': '' }, 'Paste');
  const scope = { querySelectorAll: (selector) => (selector === '[data-i18n]' ? [later] : []) };
  D.i18n.translatePage(scope);
  assert.equal(later.textContent, '[de] Paste');
  // Asking for the language already in use does not touch the page again.
  button.textContent = 'changed by the page itself';
  await D.setLanguage('de');
  assert.equal(button.textContent, 'changed by the page itself');
  D.i18n.translatePage();
  assert.equal(button.textContent, '[de] Reset');
  i18n.translatePage(null, D.t);
  i18n.translatePage({}, D.t);
});

test('the catalogue comes from the program, or from the file beside the page', async () => {
  const fetched = [];
  const files = (available) => async (url) => {
    fetched.push(url);
    const body = available[url];
    return { ok: body !== undefined, json: async () => body };
  };
  const beside = { 'lang/de.json': CATALOGUES.de, 'lang/index.json': { strings: 3, languages: [{ code: 'en', name: 'English' }, { code: 'fr', name: 'Français' }] } };

  // The program answers: no file is read.
  let window = fakeWindow({ invoke: answering(CATALOGUES), fetch: files(beside) });
  i18n.install(window);
  assert.equal(await window.Ditto.setLanguage('de'), 'de');
  assert.deepEqual(fetched, []);

  // No program (the demo on the website), one that fails, one that knows nothing: the file.
  const noAnswer = [undefined, async () => { throw new Error('unknown command'); }, async () => null];
  for (const invoke of noAnswer) {
    fetched.length = 0;
    window = fakeWindow({ invoke, fetch: files(beside) });
    i18n.install(window);
    assert.equal(await window.Ditto.setLanguage('de'), 'de');
    assert.equal(window.Ditto.t('Paste'), '[de] Paste');
    assert.deepEqual(fetched, ['lang/de.json']);
    assert.deepEqual((await window.Ditto.i18n.languages()).languages.map((l) => l.code), ['en', 'fr']);
    // A language with no file either: English.
    assert.equal(await window.Ditto.setLanguage('he'), 'en');
    assert.equal(window.Ditto.t('Paste'), 'Paste');
  }

  // Neither: English, quietly. Also when reading the file fails or it is not JSON.
  const failing = [undefined, async () => { throw new Error('offline'); }, async () => ({ ok: true, json: async () => { throw new SyntaxError('not JSON'); } }), async () => ({ ok: false, json: async () => ({}) })];
  for (const fetch of failing) {
    window = fakeWindow({ fetch });
    i18n.install(window);
    assert.equal(await window.Ditto.setLanguage('de'), 'en');
    assert.equal((await window.Ditto.i18n.languages()).languages.length, 1);
  }
});

test('what the program words itself is looked up where a page shows it', () => {
  // The script reference, the state of text recognition and errors arrive in English from the program.
  const scripts = read('../../ui/scripts.js');
  assert.match(scripts, /el\('dd', null, t\(entry\.does\)\)/);
  assert.match(scripts, /const title = t\(example\.title\);/);
  assert.equal(scripts.match(/example\.title/g).length, 1, 'the title of an example is shown in the language only');
  assert.match(read('../../ui/settings.js'), /t\(s\.detail, \{ languages: /);
  assert.match(read('../../ui/common.js'), /t\(String\(message\)\)/);
  assert.match(read('../../ui/settings.js'), /updateSaveBar\(t\(String\(e\)\)/);
});

test('every page loads the translator straight after the helpers, before any script that shows text', () => {
  const pages = readdirSync(new URL('../../ui/', import.meta.url)).filter((name) => name.endsWith('.html')).sort();
  for (const page of ['compare.html', 'index.html', 'settings.html']) assert.ok(pages.includes(page), `${page} is one of the pages`);
  for (const page of pages) {
    const scripts = Array.from(read(`../../ui/${page}`).matchAll(/<script src="([^"]+)"><\/script>/g), (m) => m[1]);
    // The scripts of the features take Ditto.t when they load, so it has to be there by then.
    assert.deepEqual(scripts.slice(0, 2), ['common.js', 'i18n.js'], `${page}: ${scripts.join(', ')}`);
    assert.ok(scripts.length > 2, `${page} has a script of its own`);
    assert.deepEqual(scripts, [...new Set(scripts)], `${page} loads no script twice`);
  }
});
