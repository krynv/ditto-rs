// Tests of ui/transfer.js and ui/remote-files.js (copied files that are on another computer)
// without a browser and without npm packages:
//   node --test "tests/ui/*.test.mjs"
// The scripts run on a stand-in for the page, just enough of one for what they do.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { createRequire } from 'node:module';
import vm from 'node:vm';

const read = (name) => readFileSync(new URL(`../../ui/${name}`, import.meta.url), 'utf8');
const i18n = createRequire(import.meta.url)('../../ui/i18n.js');
/** What a script made is an object of another realm: compared as the data it is. */
const plain = (value) => JSON.parse(JSON.stringify(value));
const settled = () => new Promise((done) => setTimeout(done, 5));

/** A piece of the page, as far as the two scripts ask for one. */
function node(tag, className, text) {
  const listeners = [];
  const classes = new Set((className || '').split(' ').filter(Boolean));
  const self = {
    tag, textContent: text == null ? '' : String(text), children: [], attributes: {}, hidden: false, value: 0, checked: false, focused: false,
    append(...kids) { self.children.push(...kids); },
    setAttribute(name, value) { self.attributes[name] = value; },
    classList: { toggle(name, on) { if (on) classes.add(name); else classes.delete(name); }, contains: (name) => classes.has(name) },
    addEventListener(type, handler) { listeners.push([type, handler]); },
    fire(type, event) { listeners.filter(([t]) => t === type).forEach(([, handler]) => handler(event || {})); },
    focus() { self.focused = true; },
    all() { return [self, ...self.children.flatMap((kid) => (kid && kid.all ? kid.all() : []))]; },
    text() { return [self.textContent, ...self.children.map((kid) => (kid && kid.text ? kid.text() : String(kid)))].join(' ').trim(); },
  };
  return self;
}

const formatBytes = (n) => (n < 1024 ? `${n} B` : `${Math.round(n / 1024)} KB`);

/** ui/transfer.js on a stand-in page. `backend(command)` answers what it asks of the app. */
function transfer({ backend = () => null, page = true } = {}) {
  const calls = [];
  const handlers = {};
  const nodes = Object.fromEntries(['transfer', 'message', 'bars', 'all', 'name', 'size', 'one', 'stop'].map((id) => [id, node('div')]));
  const translator = i18n.createI18n();
  const Ditto = {
    t: translator.t,
    i18n: translator,
    setLanguage: async () => 'en',
    isMac: false,
    formatBytes,
    applied: [],
    applyAppearance(settings) { Ditto.applied.push(settings); },
    invoke: async (command) => { calls.push(command); return backend(command); },
    listen: async (event, handler) => { handlers[event] = handler; },
  };
  const document = node('document');
  document.getElementById = (id) => (page ? nodes[id] : null);
  vm.runInNewContext(read('transfer.js'), { window: { Ditto }, document, Math, Promise });
  return { Ditto, calls, handlers, nodes, document, describe: (view) => plain(Ditto.transfer.describe(view)) };
}

const VIEW = { phase: 'connecting', computer: 'OFFICE-PC', address: '192.168.1.23', number: 0, count: 0, file: '', done: 0, size: 0, message: '', failed: false };

test('the window says what is going on in the words of Ditto', () => {
  const { describe } = transfer();
  assert.equal(describe(VIEW).message, 'Opening Connection to OFFICE-PC (192.168.1.23)');
  assert.equal(describe({ ...VIEW, phase: 'requesting' }).message, 'Requesting Files from OFFICE-PC (192.168.1.23)');
  const copying = describe({ ...VIEW, phase: 'copying', number: 2, count: 3, file: 'report.pdf', done: 512, size: 2048 });
  assert.deepEqual(copying, {
    message: 'Copying File 2 of 3', failed: false, bars: { all: 2 / 3, one: 0.25 }, name: 'Copying \u2068report.pdf\u2069', size: '\u2068512 B\u2069 of \u20682 KB\u2069', button: 'Cancel',
  });
  assert.equal(describe(VIEW).button, 'Cancel');
});

test('the bars stay within their ends whatever they are told', () => {
  const { describe } = transfer();
  const bars = (view) => describe({ ...VIEW, phase: 'copying', ...view }).bars;
  assert.deepEqual(bars({ number: 1, count: 1, done: 0, size: 0 }), { all: 1, one: 1 }, 'an empty file is there at once');
  assert.deepEqual(bars({ number: 5, count: 3, done: 900, size: 300 }), { all: 1, one: 1 });
  assert.deepEqual(bars({ number: 0, count: 0, done: 0, size: 5 }), { all: 0, one: 0 });
  assert.deepEqual(bars({ number: -1, count: 4, done: -5, size: 5 }), { all: 0, one: 0 });
  for (const phase of ['connecting', 'requesting']) assert.deepEqual(describe({ ...VIEW, phase }).bars, { all: 0, one: 0 });
});

test('when it is over the window only says how it ended', () => {
  const { describe } = transfer();
  assert.deepEqual(describe({ ...VIEW, phase: 'over', message: 'Error receiving files.', failed: true }), { message: 'Error receiving files.', failed: true, bars: null, name: '', size: '', button: 'Close' });
  assert.deepEqual(describe({ ...VIEW, phase: 'over', message: 'The files are on the clipboard.', failed: false }).failed, false);
  // Before anything is known there is nothing to say.
  for (const nothing of [null, undefined, {}]) assert.deepEqual(describe(nothing), { message: '', failed: false, bars: { all: 0, one: 0 }, name: '', size: '', button: 'Cancel' });
});

test('the window starts with what was said before it was there, and follows from then on', async () => {
  const { calls, handlers, nodes, Ditto } = transfer({
    backend: (command) => ({ get_settings: { language: 'en', theme: 'dark' }, remote_files_view: { ...VIEW, phase: 'copying', number: 1, count: 2, file: 'a.txt', done: 1, size: 4 } })[command],
  });
  await settled();
  assert.deepEqual(calls, ['get_settings', 'remote_files_view']);
  assert.equal(Ditto.applied[0].theme, 'dark');
  assert.equal(nodes.message.textContent, 'Copying File 1 of 2');
  assert.equal(nodes.name.textContent, 'Copying \u2068a.txt\u2069');
  assert.deepEqual([nodes.all.value, nodes.one.value], [0.5, 0.25]);
  assert.equal(nodes.stop.textContent, 'Cancel');
  assert.ok(nodes.stop.focused);
  handlers['remote-files-view']({ payload: { ...VIEW, phase: 'over', message: 'Error receiving files.', failed: true } });
  assert.equal(nodes.message.textContent, 'Error receiving files.');
  assert.ok(nodes.message.classList.contains('failed') && nodes.bars.hidden);
  assert.equal(nodes.stop.textContent, 'Close');
  // Another fetch, in the window the last one left open.
  handlers['remote-files-view']({ payload: VIEW });
  assert.ok(!nodes.message.classList.contains('failed') && !nodes.bars.hidden);
  assert.equal(nodes.stop.textContent, 'Cancel');
});

test('the button and Esc end the fetch', async () => {
  const { calls, nodes, document } = transfer();
  await settled();
  calls.length = 0;
  nodes.stop.fire('click');
  let prevented = 0;
  const key = (name, extra = {}) => document.fire('keydown', { key: name, altKey: false, ctrlKey: false, metaKey: false, preventDefault() { prevented += 1; }, ...extra });
  key('Escape');
  key('w', { ctrlKey: true });
  assert.deepEqual(calls, ['remote_files_cancel', 'remote_files_cancel', 'remote_files_cancel']);
  assert.equal(prevented, 2);
  for (const other of ['Enter', 'a', 'w', 'Tab']) key(other);
  assert.equal(calls.length, 3);
});

test('a backend that knows none of it leaves a window that can be closed', async () => {
  const { nodes, calls } = transfer({ backend: () => { throw new Error('unknown command'); } });
  await settled();
  assert.equal(nodes.stop.textContent, 'Cancel');
  nodes.stop.fire('click');
  await settled();
  assert.equal(calls.at(-1), 'remote_files_cancel');
  // And on another page the script does nothing at all.
  assert.deepEqual(transfer({ page: false }).calls, []);
});

// ---- the quick-paste and options windows ---------------------------------------------------------

/** ui/remote-files.js on a stand-in page. */
function remoteFiles() {
  const Ditto = { el: node, t: i18n.createI18n().t };
  vm.runInNewContext(read('remote-files.js'), { window: { Ditto } });
  return Ditto.remoteFiles;
}

test('a clip of files that are elsewhere is told by its format', () => {
  const { isRemote } = remoteFiles();
  assert.equal(isRemote({ formats: ['remote_files', 'text'] }), true);
  for (const clip of [{ formats: ['files', 'text'] }, { formats: [] }, { formats: 'remote_files' }, {}, null, undefined]) assert.equal(isRemote(clip), false);
});

test('the list shows the files, and where they are apart from them', () => {
  const { lines } = remoteFiles();
  const clip = (description, formats = ['remote_files']) => plain(lines({ description, formats }));
  assert.deepEqual(clip('C:\\a.txt\nC:\\b.txt\n(OFFICE-PC)(192.168.1.23)'), { files: ['C:\\a.txt', 'C:\\b.txt'], from: '(OFFICE-PC)(192.168.1.23)' });
  // The sender's name may be anything, also nothing.
  assert.equal(clip('C:\\a.txt\n()(10.0.0.7)').from, '()(10.0.0.7)');
  assert.equal(clip('C:\\a.txt\n(a)(b)(10.0.0.7)').from, '(a)(b)(10.0.0.7)');
  // Without that line, or with one that only looks like it.
  assert.deepEqual(clip('C:\\a.txt\nC:\\b.txt'), { files: ['C:\\a.txt', 'C:\\b.txt'], from: 'On another computer' });
  assert.deepEqual(clip('(OFFICE-PC)(192.168.1.23)'), { files: ['(OFFICE-PC)(192.168.1.23)'], from: 'On another computer' });
  assert.equal(clip('C:\\a.txt\n(OFFICE-PC)').from, 'On another computer');
  // Files of this computer are never read that way.
  assert.deepEqual(clip('/tmp/a.txt\n(x)(1.2.3.4)', ['files']), { files: ['/tmp/a.txt', '(x)(1.2.3.4)'], from: '' });
  assert.deepEqual(clip('', ['files']), { files: [], from: '' });
});

test('a copy that has to wait for its files is not called done', () => {
  const { copied } = remoteFiles();
  assert.equal(copied([{ formats: ['text'] }, { formats: ['files'] }], 'Copied'), 'Copied');
  assert.equal(copied([{ formats: ['text'] }, { formats: ['remote_files'] }], 'Copied'), '');
  assert.equal(copied([], 'Copied'), 'Copied');
});

test('the preview says where the files are', () => {
  const { origin } = remoteFiles();
  assert.equal(origin({ remote_files: { computer: 'OFFICE-PC', address: '192.168.1.23' } }).text(), 'These files are on OFFICE-PC (192.168.1.23). They are fetched when you paste the clip.');
  for (const details of [{ remote_files: null }, {}, null]) assert.equal(origin(details), null);
});

test('the Friends page has the two choices of Ditto, and the second is the usual one', () => {
  const { options } = remoteFiles();
  const draft = { network: { request_files_using_ip: false } };
  const changes = [];
  const section = (title, ...children) => { const box = node('section', null, title); box.append(...children); return box; };
  const box = options({ draft, section, changed: (path, value) => changes.push([path, value]) });
  assert.equal(box.textContent, 'Remote Files');
  const radios = box.all().filter((n) => n.type === 'radio');
  const labels = box.all().filter((n) => n.tag === 'label').map((n) => n.text());
  assert.deepEqual(labels.map((label) => label.replace(/\[object Object\]/g, '').trim()), ['Request using IP Address', 'Request using Host Name']);
  assert.deepEqual(radios.map((radio) => radio.checked), [false, true]);
  assert.deepEqual([...new Set(radios.map((radio) => radio.name))], ['request-files']);
  radios[0].checked = true;
  radios[0].fire('change');
  radios[1].checked = false;
  radios[1].fire('change');
  assert.deepEqual(changes, [['network.request_files_using_ip', true]]);
  assert.deepEqual(box.all().filter((n) => n.attributes.role === 'radiogroup').map((n) => n.attributes['aria-label']), ['Remote Files']);
  // Switched over, and what an older version saved.
  const other = options({ draft: { network: { request_files_using_ip: true } }, section, changed() {} });
  assert.deepEqual(other.all().filter((n) => n.type === 'radio').map((radio) => radio.checked), [true, false]);
  assert.equal(options({ draft: { network: {} }, section, changed() {} }), null);
  assert.equal(options({ draft: {}, section, changed() {} }), null);
});
