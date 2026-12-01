// Tests of ui/custom_formats.js (Options - General - Supported types) without a browser and
// without npm packages:
//   node --test "tests/ui/*.test.mjs"
// The script runs on a stand-in for the page, just enough of one for what it does, with a
// backend that answers its commands. The real clipboard is nowhere near.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { createRequire } from 'node:module';
import vm from 'node:vm';

const source = readFileSync(new URL('../../ui/custom_formats.js', import.meta.url), 'utf8');
const i18n = createRequire(import.meta.url)('../../ui/i18n.js');

let focused = null;

/** A piece of the page: what custom_formats.js asks of an element, and nothing more. */
function node(tag, className, text) {
  const listeners = [];
  const own = { text: text == null ? '' : String(text) };
  const self = {
    tagName: tag.toUpperCase(), className: className || '', children: [], parent: null, attributes: {}, hidden: false, disabled: false, value: '', checked: false,
    append(...kids) {
      for (const kid of kids) {
        const child = typeof kid === 'string' ? node('#text', '', kid) : kid;
        child.parent = self;
        self.children.push(child);
      }
    },
    setAttribute(name, value) { self.attributes[name] = String(value); },
    removeAttribute(name) { delete self.attributes[name]; },
    addEventListener(type, handler) { listeners.push({ type, handler }); },
    /** Run the listeners of this element and of those around it, as a page does. */
    fire(type, event = {}) {
      const full = { target: self, detail: 0, preventDefault() { full.prevented = true; }, ...event };
      const results = [];
      for (let at = self; at; at = at.parent) results.push(...at.listeners(type).map((handler) => handler(full)));
      return Promise.all(results).then(() => full);
    },
    listeners: (type) => listeners.filter((l) => l.type === type).map((l) => l.handler),
    focus() { if (!self.disabled && !self.hidden) focused = self; },
    all() { return self.children.flatMap((kid) => [kid, ...kid.all()]); },
    get textContent() { return own.text + self.children.map((kid) => kid.textContent).join(''); },
    set textContent(value) {
      for (const kid of self.children) kid.parent = null;
      self.children = [];
      own.text = String(value);
    },
  };
  return self;
}

const settled = () => new Promise((done) => setTimeout(done, 0));

/** ui/custom_formats.js on a stand-in page, drawn for these formats. */
function load({ names = [], backend = () => null, info = { os: 'macos' }, translate, settings } = {}) {
  focused = null;
  const calls = [];
  const translator = i18n.createI18n();
  const Ditto = {
    t: translate || translator.t,
    tn: translator.tn,
    i18n: translator,
    // The arguments are copied: made inside the script, they are objects of another realm.
    invoke: async (command, args) => { calls.push([command, JSON.parse(JSON.stringify(args))]); return backend(command, args); },
    el: node,
  };
  vm.runInNewContext(source, { window: { Ditto } });
  const given = () => JSON.parse(JSON.stringify(settings || { custom_formats: { names } }));
  const saved = given();
  const draft = given();
  const changes = [];
  const changed = (path, value) => { draft[path] = value; changes.push(path); };
  const root = Ditto.customFormats.list({ saved, draft, info, changed });
  const page = {
    root, saved, draft, calls, changes, api: Ditto.customFormats,
    names: () => Array.from(draft.custom_formats.names),
    find: (wanted) => root.all().find(wanted),
    all: (wanted) => root.all().filter(wanted),
    button: (label) => root.all().find((n) => n.tagName === 'BUTTON' && (n.attributes['aria-label'] || n.textContent) === label),
    panel: () => root.all().find((n) => n.attributes.role === 'group' && n.attributes['aria-labelledby'] === 'type-editor-title'),
    radio: (id) => root.all().find((n) => n.type === 'radio' && n.value === id),
    ticks: () => root.all().filter((n) => n.type === 'checkbox'),
    field: () => root.all().find((n) => n.tagName === 'INPUT' && n.type === 'text'),
    alert: () => root.all().find((n) => n.attributes.role === 'alert'),
    status: () => root.all().find((n) => n.attributes.role === 'status').textContent,
    async click(label) {
      const b = page.button(label);
      assert.ok(b, `there is no button "${label}"`);
      assert.equal(b.disabled, false, `"${label}" is switched off`);
      await b.fire('click');
      await settled();
    },
    async open() { await page.click('Add Supported Type'); },
    /** The panel's own "Add" (the one above it is named after the panel). */
    async add() { await page.click('Add'); },
    async choose(id) {
      for (const other of ['current', 'primary', 'custom']) page.radio(other).checked = other === id;
      await page.radio(id).fire('change');
      await settled();
    },
  };
  return page;
}

const OFFERS = [
  { name: 'com.adobe.pdf', note: null },
  { name: 'com.example.svg', note: null },
  { name: 'public.html', note: '“public.html” is saved by the tick box “HTML”.' },
  { name: 'org.nspasteboard.ConcealedType', note: '“org.nspasteboard.ConcealedType” marks copies that are not to be saved, such as passwords. It can never be added.' },
];
const answering = (choices = OFFERS) => (command, args) => {
  if (command === 'custom_format_choices') return choices;
  if (command === 'custom_format_check') return args.name.trim();
  throw new Error(`unknown command ${command}`);
};

// ---- the list ---------------------------------------------------------------------------------

test('every format that was added is listed with a button of its own', () => {
  const page = load({ names: ['Biff12', 'com.adobe.pdf'] });
  const list = page.find((n) => n.tagName === 'UL');
  assert.equal(list.attributes.role, 'list', 'also where a list has no bullets');
  assert.equal(list.attributes['aria-label'], 'Other formats');
  assert.deepEqual(list.children.map((item) => [item.tagName, item.children[0].textContent, item.children[1].textContent, item.children[1].attributes['aria-label']]), [
    ['LI', 'Biff12', 'Delete', 'Delete Biff12'],
    ['LI', 'com.adobe.pdf', 'Delete', 'Delete com.adobe.pdf'],
  ]);
  assert.ok(page.root.textContent.includes('2 of 24'));
  assert.equal(page.button('Add Supported Type').textContent, 'Add', 'the word of Ditto, inside the name it is read out by');
  assert.equal(page.button('Add Supported Type').attributes['aria-expanded'], 'false');

  const empty = load();
  assert.equal(empty.find((n) => n.tagName === 'UL'), undefined);
  assert.ok(empty.root.textContent.includes('No other formats are saved.'));
  assert.ok(empty.root.textContent.includes('0 of 24'));
});

test('drawing the page asks nothing of the app, let alone of the clipboard', async () => {
  const page = load({ names: ['com.adobe.pdf'], backend: answering() });
  await settled();
  assert.deepEqual(page.calls, []);
  assert.deepEqual(page.changes, [], 'and changes nothing');
});

test('deleting takes a format out of the draft and passes the keyboard on', async () => {
  const page = load({ names: ['a.a', 'b.b', 'c.c'] });
  await page.click('Delete b.b');
  assert.deepEqual(page.names(), ['a.a', 'c.c']);
  assert.equal(focused, page.button('Delete c.c'), 'the one that has taken its place');
  assert.equal(page.status(), 'Deleted b.b');
  await page.click('Delete c.c');
  assert.equal(focused, page.button('Delete a.a'), 'the last one left');
  await page.click('Delete a.a');
  assert.equal(focused, page.button('Add Supported Type'));
  assert.deepEqual(page.names(), []);
  assert.deepEqual(page.changes, ['custom_formats', 'custom_formats', 'custom_formats']);
  assert.deepEqual(Array.from(page.saved.custom_formats.names), ['a.a', 'b.b', 'c.c'], 'nothing is saved before Save is pressed');
});

test('while the panel is open the last format can be deleted without losing the keyboard', async () => {
  const page = load({ names: ['a.a'], backend: answering() });
  await page.open();
  await page.click('Delete a.a');
  assert.equal(focused, page.radio('current'));
  assert.equal(page.button('Add Supported Type').disabled, true);
});

test('settings without a list are given an empty one, which is not a change', () => {
  for (const settings of [{}, { custom_formats: null }, { custom_formats: 'x' }, { custom_formats: {} }, { custom_formats: { names: 'x' } }, { custom_formats: { names: [1, null, {}] } }]) {
    const page = load({ settings });
    assert.equal(JSON.stringify(page.saved), JSON.stringify(page.draft));
    assert.deepEqual(page.names(), []);
  }
  // What another version keeps beside the names stays.
  const page = load({ settings: { custom_formats: { names: ['a.a'], later: 1 } } });
  assert.equal(page.draft.custom_formats.later, 1);
});

// ---- "Add Supported Type" ---------------------------------------------------------------------

test('the clipboard is listed only when the user opens that list', async () => {
  const page = load({ names: ['com.example.listed'], backend: answering() });
  const asked = () => page.calls.filter(([command]) => command === 'custom_format_choices').map(([, args]) => args.source);
  await settled();
  assert.deepEqual(asked(), []);
  await page.open();
  assert.deepEqual(page.calls, [['custom_format_choices', { source: 'current', listed: ['com.example.listed'] }]], "Ditto's dialog opens with it");
  await page.choose('custom');
  assert.deepEqual(asked(), ['current'], 'the field for a name needs no list');
  await page.choose('primary');
  assert.deepEqual(asked(), ['current', 'primary']);
  await page.choose('current');
  await page.click('Refresh');
  assert.deepEqual(asked(), ['current', 'primary', 'current', 'current']);
  assert.equal(page.status(), 'The list was read again.');
  await page.click('Cancel');
  await settled();
  assert.equal(asked().length, 4);
});

test('the panel has the choices of Ditto in its order, and says what it is', async () => {
  const page = load({ backend: answering() });
  await page.open();
  const panel = page.panel();
  assert.equal(panel.children[0].textContent, 'Add Supported Type');
  assert.equal(panel.children[0].id, 'type-editor-title');
  const radios = page.all((n) => n.type === 'radio');
  assert.deepEqual(radios.map((radio) => [radio.value, radio.checked, radio.name, radio.parent.tagName, radio.parent.textContent]), [
    ['current', true, 'type-source', 'LABEL', 'Current Clipboard Types'],
    ['primary', false, 'type-source', 'LABEL', 'Primary Clipboard Types'],
    ['custom', false, 'type-source', 'LABEL', 'Custom Clipboard Type'],
  ]);
  const group = radios[0].parent.parent;
  assert.deepEqual([group.attributes.role, group.attributes['aria-labelledby']], ['radiogroup', 'type-editor-title']);
  assert.equal(focused, radios[0], 'the keyboard is in the panel');
  assert.equal(page.button('Add Supported Type').disabled, true, 'it is open');
  assert.equal(page.button('Add Supported Type').attributes['aria-expanded'], 'true');
  // Everything in it can be reached and is named.
  for (const control of panel.all().filter((n) => ['INPUT', 'BUTTON'].includes(n.tagName))) {
    const named = control.tagName === 'BUTTON' ? control.textContent : control.parent.textContent;
    assert.ok(named, `${control.tagName} ${control.type} has no name`);
    if (control.tagName === 'BUTTON') assert.equal(control.type, 'button');
    else assert.equal(control.parent.tagName, 'LABEL');
  }
});

test('what can be added can be ticked, and the rest says why not', async () => {
  const page = load({ backend: answering() });
  await page.open();
  assert.deepEqual(page.ticks().map((tick) => [tick.value, tick.checked, tick.parent.tagName, tick.parent.textContent]), [
    ['com.adobe.pdf', false, 'LABEL', 'com.adobe.pdf'],
    ['com.example.svg', false, 'LABEL', 'com.example.svg'],
  ]);
  const group = page.ticks()[0].parent.parent;
  assert.deepEqual([group.attributes.role, group.attributes['aria-label']], ['group', 'Current Clipboard Types']);
  const others = page.find((n) => n.tagName === 'DETAILS');
  assert.equal(others.children[0].tagName, 'SUMMARY');
  assert.equal(others.children[0].textContent, 'Formats that cannot be added');
  assert.deepEqual(others.children[1].children.map((item) => item.textContent), [OFFERS[2].note, OFFERS[3].note]);
  assert.equal(page.button('Refresh').hidden, false);
  await page.choose('primary');
  assert.equal(page.ticks()[0].parent.parent.attributes['aria-label'], 'Primary Clipboard Types');
  assert.equal(page.button('Refresh').hidden, true, 'that list never changes');
});

test('ticked formats join the list in the order of Ditto, and the panel closes', async () => {
  const page = load({ names: ['Zeta.z', 'com.beta'], backend: answering([{ name: 'com.adobe.pdf', note: null }, { name: 'COM.Alpha', note: null }, { name: 'not.this', note: null }]) });
  await page.open();
  page.ticks()[0].checked = true;
  page.ticks()[1].checked = true;
  await page.add();
  assert.deepEqual(page.names(), ['com.adobe.pdf', 'COM.Alpha', 'com.beta', 'Zeta.z'], 'by the alphabet, whatever the capitals');
  assert.equal(page.panel(), undefined);
  assert.equal(focused, page.button('Add Supported Type'));
  assert.equal(page.status(), 'Added com.adobe.pdf, COM.Alpha');
  assert.equal(page.button('Add Supported Type').attributes['aria-expanded'], 'false');
});

test('a double click adds the format, as in Ditto', async () => {
  const page = load({ backend: answering() });
  await page.open();
  await page.ticks()[1].parent.fire('dblclick');
  await settled();
  assert.deepEqual(page.names(), ['com.example.svg']);
  assert.equal(page.panel(), undefined);
});

test('adding nothing says so and leaves the panel open', async () => {
  const page = load({ backend: answering() });
  await page.open();
  assert.equal(page.alert().hidden, true);
  await page.add();
  assert.deepEqual([page.alert().hidden, page.alert().textContent], [false, 'Tick the formats to add.']);
  assert.equal(focused, page.ticks()[0]);
  assert.deepEqual(page.changes, []);
  await page.ticks()[0].fire('change');
  assert.equal(page.alert().hidden, true, 'gone as soon as it is put right');
});

test('an empty clipboard and a list with nothing to add are told apart', async () => {
  const page = load({ backend: answering([]) });
  await page.open();
  assert.ok(page.panel().textContent.includes('There is nothing on the clipboard.'));
  await page.add();
  assert.equal(page.alert().textContent, 'Tick the formats to add.');
  await page.choose('primary');
  assert.ok(page.panel().textContent.includes('None of these formats can be added.'));

  const taken = load({ backend: answering(OFFERS.slice(2)) });
  await taken.open();
  assert.ok(taken.panel().textContent.includes('None of these formats can be added.'));
  assert.equal(taken.ticks().length, 0);
  assert.ok(taken.panel().textContent.includes('It can never be added.'));
});

test('a name that is typed is looked at by the app before it is added', async () => {
  const page = load({ names: ['a.a'], backend: answering() });
  await page.open();
  await page.choose('custom');
  const field = page.field();
  assert.equal(field.parent.tagName, 'LABEL');
  assert.ok(field.parent.textContent.includes('Custom Clipboard Type'));
  const hint = page.find((n) => n.id === field.attributes['aria-describedby']);
  assert.equal(hint.textContent, 'On macOS a format goes by its uniform type identifier, such as com.adobe.pdf.');
  assert.deepEqual([field.maxLength, field.spellcheck, field.attributes.autocapitalize, field.attributes.autocorrect], [249, false, 'off', 'off']);
  field.value = '  com.adobe.pdf ';
  await page.add();
  assert.deepEqual(page.calls.at(-1), ['custom_format_check', { name: '  com.adobe.pdf ', listed: ['a.a'] }]);
  assert.deepEqual(page.names(), ['a.a', 'com.adobe.pdf']);
  assert.equal(page.status(), 'Added com.adobe.pdf');
});

test('each system has its own names', async () => {
  for (const [os, part] of [['windows', 'XML Spreadsheet'], ['macos', 'com.adobe.pdf'], ['linux', 'image/svg+xml'], ['freebsd', 'image/svg+xml']]) {
    const page = load({ backend: answering(), info: { os } });
    await page.open();
    await page.choose('custom');
    assert.ok(page.panel().textContent.includes(part), os);
  }
  const page = load({ backend: answering(), info: null });
  await page.open();
  await page.choose('custom');
  assert.ok(page.field());
});

test('a name that is refused says why and can be corrected', async () => {
  let refuse = true;
  const why = '“org.nspasteboard.ConcealedType” marks copies that are not to be saved, such as passwords. It can never be added.';
  const page = load({
    backend: (command, args) => {
      if (command !== 'custom_format_check') return [];
      if (refuse) throw why;
      return args.name;
    },
  });
  await page.open();
  await page.choose('custom');
  const field = page.field();
  field.value = 'org.nspasteboard.ConcealedType';
  await page.add();
  assert.deepEqual([page.alert().hidden, page.alert().textContent], [false, why]);
  assert.equal(page.alert().attributes.role, 'alert');
  assert.equal(field.attributes['aria-invalid'], 'true');
  assert.equal(focused, field);
  assert.deepEqual(page.names(), []);
  await field.fire('input');
  assert.equal(page.alert().hidden, true);
  assert.equal(field.attributes['aria-invalid'], undefined);
  refuse = false;
  field.value = 'com.adobe.pdf';
  await page.add();
  assert.deepEqual(page.names(), ['com.adobe.pdf']);
});

test('Enter adds the name that is typed and Escape closes the panel', async () => {
  const page = load({ backend: answering() });
  await page.open();
  await page.choose('custom');
  page.field().value = 'com.adobe.pdf';
  const enter = await page.field().fire('keydown', { key: 'Enter' });
  await settled();
  assert.equal(enter.prevented, true);
  assert.deepEqual(page.names(), ['com.adobe.pdf']);

  await page.open();
  // Enter on a button or a tick is that button's or that tick's business.
  const other = await page.radio('current').fire('keydown', { key: 'Enter' });
  assert.equal(other.prevented, undefined);
  const escape = await page.radio('current').fire('keydown', { key: 'Escape' });
  assert.equal(escape.prevented, true);
  assert.equal(page.panel(), undefined);
  assert.equal(focused, page.button('Add Supported Type'));
  assert.deepEqual(page.names(), ['com.adobe.pdf']);
  assert.equal(page.status(), '');
});

test('the mouse on "Custom Clipboard Type" puts the keyboard in the field, the arrow keys do not', async () => {
  const page = load({ backend: answering() });
  await page.open();
  await page.choose('custom');
  await page.radio('custom').fire('click', { detail: 0 });
  assert.equal(focused, page.radio('current'), 'left where it was');
  await page.radio('custom').fire('click', { detail: 1 });
  assert.equal(focused, page.field());
});

test('an answer that comes too late is not shown', async () => {
  const waiting = [];
  const page = load({ backend: (command) => (command === 'custom_format_choices' ? new Promise((done) => waiting.push(done)) : 'com.adobe.pdf') });
  await page.button('Add Supported Type').fire('click');
  assert.ok(page.panel().textContent.includes('Loading…'));
  await page.choose('custom');
  waiting[0](OFFERS);
  await settled();
  assert.equal(page.ticks().length, 0);
  assert.ok(page.field());
  // Of two lists that were asked for the last one counts, whichever comes first.
  page.radio('primary').checked = true;
  page.radio('primary').fire('change');
  page.radio('current').checked = true;
  page.radio('current').fire('change');
  waiting[2]([{ name: 'com.example.second', note: null }]);
  await settled();
  waiting[1]([{ name: 'com.example.first', note: null }]);
  await settled();
  assert.deepEqual(page.ticks().map((tick) => tick.value), ['com.example.second']);
  // And when the panel has been closed nothing is drawn.
  page.button('Refresh').fire('click');
  await page.click('Cancel');
  waiting[3](OFFERS);
  await settled();
  assert.equal(page.panel(), undefined);
  assert.equal(page.ticks().length, 0);
});

test('a name that was checked too late is not added', async () => {
  let answer;
  const page = load({ backend: (command) => (command === 'custom_format_check' ? new Promise((done) => { answer = done; }) : []) });
  await page.open();
  await page.choose('custom');
  page.field().value = 'com.adobe.pdf';
  page.button('Add').fire('click');
  await page.click('Cancel');
  answer('com.adobe.pdf');
  await settled();
  assert.deepEqual(page.names(), []);
});

test('a list that cannot be read says so', async () => {
  const page = load({ backend: () => { throw 'clipboard: it is in use'; } });
  await page.open();
  assert.deepEqual([page.alert().hidden, page.alert().textContent], [false, 'clipboard: it is in use']);
  assert.equal(page.ticks().length, 0);
  await page.click('Refresh');
  assert.equal(page.alert().hidden, false);
  assert.equal(page.status(), '', 'it was not read again');
});

test('a backend that does not know the commands does no harm', async () => {
  const page = load({ backend: () => null });
  await page.open();
  assert.ok(page.panel().textContent.includes('There is nothing on the clipboard.'));
  await page.choose('custom');
  page.field().value = 'com.adobe.pdf';
  await page.add();
  assert.equal(page.alert().textContent, 'This version of Ditto-RS cannot save other formats.');
  assert.deepEqual(page.names(), []);
  // Nor does one that answers something else.
  for (const odd of [7, 'x', {}, [null, 7, {}, { name: 3 }]]) {
    const strange = load({ backend: () => odd });
    await strange.open();
    assert.equal(strange.ticks().length, 0);
  }
});

test('the list holds no more than it can', async () => {
  const many = Array.from({ length: 24 }, (_, n) => `com.example.n${n}`);
  const full = load({ names: many, backend: answering() });
  assert.equal(full.api.MAX_FORMATS, 24);
  assert.equal(full.button('Add Supported Type').disabled, true);
  assert.ok(full.root.textContent.includes('24 of 24'));
  await full.click('Delete com.example.n3');
  assert.equal(full.button('Add Supported Type').disabled, false);

  const nearly = load({ names: many.slice(0, 23), backend: answering() });
  await nearly.open();
  nearly.ticks().forEach((tick) => { tick.checked = true; });
  await nearly.add();
  assert.equal(nearly.alert().textContent, 'The list is full. It can hold 24 formats.');
  assert.equal(nearly.names().length, 23, 'all or none');
  nearly.ticks()[1].checked = false;
  await nearly.add();
  assert.equal(nearly.names().length, 24);
  assert.equal(nearly.button('Add Supported Type').disabled, true);
  assert.equal(focused, nearly.button('Delete com.adobe.pdf'), 'the keyboard goes where it can');
});

test('the limits are those of the app', async () => {
  const rust = (path) => readFileSync(new URL(`../../crates/ditto-core/src/${path}`, import.meta.url), 'utf8');
  const most = /pub const MAX_FORMATS: usize = (\d+);/.exec(rust('custom_formats.rs'));
  const longest = /pub const DESCRIPTION_LEN: usize = (\d+);/.exec(rust('net/wire.rs'));
  const page = load({ backend: answering() });
  assert.equal(page.api.MAX_FORMATS, Number(most[1]));
  await page.open();
  await page.choose('custom');
  assert.equal(page.field().maxLength, Number(longest[1]) - 1);
});

test('a format is not added twice', async () => {
  const page = load({ names: ['com.adobe.pdf'], backend: answering() });
  await page.open();
  page.ticks().forEach((tick) => { tick.checked = true; });
  await page.add();
  assert.deepEqual(page.names(), ['com.adobe.pdf', 'com.example.svg']);
});

test('names are put on the page as text, whatever is in them', async () => {
  const evil = '<img src=x onerror=alert(1)>';
  const page = load({ names: [evil], backend: answering([{ name: evil, note: null }, { name: 'x', note: evil }]) });
  await page.open();
  for (const piece of page.root.all()) assert.notEqual(piece.tagName, 'IMG');
  assert.equal(page.all((n) => n.className === 'type-name').filter((n) => n.textContent === evil).length, 2);
  assert.ok(!source.includes('innerHTML') && !source.includes('insertAdjacentHTML') && !source.includes('outerHTML'));
});

test('every text a person reads is handed to the translator', async () => {
  // A translator that marks what it is given: what stays unmarked was not handed to it.
  const translate = (english, params) => `[${i18n.format(english, params)}]`;
  const page = load({ names: ['com.adobe.pdf'], backend: answering(), translate });
  const unmarked = () => {
    const found = [];
    for (const piece of page.root.all()) {
      if (piece.className === 'type-name') continue;
      const text = piece.children.length ? '' : piece.textContent;
      const texts = [text, piece.attributes['aria-label'] || ''].filter((s) => s.trim());
      // The reasons come from the app, which has translated them.
      found.push(...texts.filter((s) => !s.startsWith('[') && !OFFERS.some((offer) => offer.note === s)));
    }
    return found;
  };
  assert.deepEqual(unmarked(), []);
  await page.click('[Add Supported Type]');
  assert.deepEqual(unmarked(), []);
  await page.click('[Add]');
  assert.deepEqual(unmarked(), []);
  await page.choose('custom');
  assert.deepEqual(unmarked(), []);
  await page.click('[Cancel]');
  await page.click('[Delete com.adobe.pdf]');
  assert.deepEqual(unmarked(), []);
});
