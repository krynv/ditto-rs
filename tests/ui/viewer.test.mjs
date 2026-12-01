// Tests of the description of a clip: what is drawn of it and its menu (ui/viewer.js), its window
// (ui/viewer-window.js) and what the quick-paste window does about it:
//   node --test "tests/ui/*.test.mjs"
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { makePage } from './fake-page.mjs';
import { clip, openPopup, tick } from './popup-page.mjs';

const details = (more = {}) => ({ summary: clip(1), text: 'The quick brown fox', text_truncated: false, files: [], formats: [{ name: 'text', size: 19 }], image: null, image_size: null, image_text: null, html: null, rtf_text: null, ...more });
const PICTURE = details({ text: null, image: 'data:image/png;base64,AA==', image_size: [640, 480], formats: [{ name: 'image', size: 999 }] });

/** ui/viewer.js by itself. */
function viewer() {
  const page = makePage(['viewer.js'], { invoke: async (command, args) => { page.calls.push([command, args]); return { settings: args.settings }; } });
  page.calls = [];
  const body = page.document.createElement('div');
  page.document.body.append(body);
  const V = page.Ditto.viewer;
  return { page, V, body, draw: (d, tab, context = {}) => V.draw(body, d, tab, { settings: {}, ...context }) };
}

// ---- what is drawn --------------------------------------------------------------------------------

test('a clip has a view of each kind of content it has', () => {
  const { V } = viewer();
  const tabs = (d) => V.tabs(d).map(([id, label]) => `${id}: ${label}`);
  assert.deepEqual(tabs(details()), ['text: Text', 'info: Info']);
  assert.deepEqual(tabs(details({ html: '<b>x</b>', rtf_text: 'x' })), ['text: Text', 'html: HTML', 'rtf: RTF', 'info: Info']);
  assert.deepEqual(tabs({ ...PICTURE, image_text: 'words' }), ['image: Image', 'image-text: Text in Image', 'info: Info']);
  assert.deepEqual(tabs(details({ text: null, files: ['/a'] })), ['files: Files', 'info: Info']);
});

test('the view that is shown first is the one Ditto shows', () => {
  const { V } = viewer();
  for (const [d, first] of [
    [PICTURE, 'image'],
    [{ ...PICTURE, text: 'and text', html: '<img>' }, 'image'],
    [details({ html: '<b>x</b>' }), 'html'],
    [details({ html: '<b>x</b>', rtf_text: 'x' }), 'rtf'],
    [details({ rtf_text: 'x' }), 'rtf'],
    [details(), 'text'],
    [details({ text: null, files: ['/a'] }), 'files'],
    [details({ text: null }), 'info'],
  ]) assert.equal(V.firstTab(d), first);
});

test('text is drawn as it is, and wraps if that is chosen', () => {
  const { draw, body } = viewer();
  draw(details({ text: '<b>not</b> bold' }), 'text');
  assert.deepEqual([body.textContent, body.classList.contains('wrap')], ['<b>not</b> bold', false], 'Wrap Text is off, as in Ditto');
  draw(details(), 'text', { settings: { viewer: { wrap_text: true } } });
  assert.equal(body.classList.contains('wrap'), true);
  draw(details({ text_truncated: true }), 'text');
  assert.equal(body.textContent, 'The quick brown fox\n…');
});

test('what is searched for is marked, whatever its case and whatever is in it', () => {
  const { V, draw, body } = viewer();
  const marks = () => body.querySelectorAll('mark').map((m) => m.textContent);
  draw(details({ text: 'Fox, fox and FOX' }), 'text', { search: 'fox' });
  assert.deepEqual([marks(), body.textContent], [['Fox', 'fox', 'FOX'], 'Fox, fox and FOX']);
  draw(details({ text: 'a.b (c) [d] a+b' }), 'text', { search: '(c) [' });
  assert.deepEqual(marks(), ['(c) [']);
  draw(details({ text: 'x'.repeat(500) }), 'text', { search: 'x' });
  assert.equal(marks().length, 100, 'as many as Ditto marks');
  assert.equal(body.textContent.length, 500);
  draw(details(), 'text', { search: 'cat' });
  assert.deepEqual(marks(), []);
  // One after the other, and round.
  draw(details({ text: 'Fox, fox and FOX' }), 'text', { search: 'fox' });
  const current = () => body.querySelectorAll('mark').findIndex((m) => m.classList.contains('current'));
  const visited = [];
  for (const back of [false, false, false, false, true, true]) { V.find(body, back); visited.push(current()); }
  assert.deepEqual(visited, [0, 1, 2, 0, 2, 1]);
  draw(details(), 'text');
  assert.equal(V.find(body, false), false);
});

test('a search is taken without the letters that say where', () => {
  const { V } = viewer();
  assert.deepEqual(['fox', '/f fox', '\\q fox', '/Q  fox ', '', null].map(V.searchedText), ['fox', 'fox', 'fox', 'fox', '', '']);
});

test('HTML and RTF are drawn where nothing can run', () => {
  const { draw, body } = viewer();
  const frame = () => body.querySelector('iframe');
  draw(details({ html: '<p>Hello</p>' }), 'html');
  assert.deepEqual([frame().getAttribute('sandbox'), /<p>Hello<\/p>$/.test(frame().srcdoc), body.classList.contains('html-mode')], ['', true, true]);
  draw(details({ rtf_text: 'Hello', rtf_html: '<b>Hello</b>' }), 'rtf');
  assert.deepEqual([frame().getAttribute('sandbox'), /<b>Hello<\/b>$/.test(frame().srcdoc), /white-space:pre\}/.test(frame().srcdoc)], ['', true, true]);
  draw(details({ rtf_text: 'Hello', rtf_html: '<b>Hello</b>' }), 'rtf', { settings: { viewer: { wrap_text: true } } });
  assert.equal(/white-space:pre\}/.test(frame().srcdoc), false);
  // Without HTML of it, or while something is searched for, its text.
  draw(details({ rtf_text: 'Hello' }), 'rtf');
  assert.deepEqual([frame(), body.textContent], [null, 'Hello']);
  draw(details({ rtf_text: 'Hello', rtf_html: '<b>Hello</b>' }), 'rtf', { search: 'ell' });
  assert.deepEqual([frame(), body.querySelector('mark').textContent], [null, 'ell']);
});

test('a picture is as wide as the window, or as large as it is', () => {
  const { draw, body } = viewer();
  const img = () => body.querySelector('img');
  let zoom = null;
  let clicks = 0;
  const context = { scaled: () => { clicks += 1; }, zoomed: (z) => { zoom = z; } };
  draw(PICTURE, 'image', context);
  img().clientWidth = 320;
  img().fire('load');
  assert.deepEqual([body.classList.contains('scaled'), img().style.width, zoom, img().alt], [true, '', 0.5, 'clip 1']);
  img().click();
  assert.equal(clicks, 1);
  draw(PICTURE, 'image', { ...context, settings: { viewer: { scale_images: false } } });
  img().clientWidth = 640;
  img().fire('load');
  assert.deepEqual([body.classList.contains('scaled'), img().style.width, zoom], [false, '640px', 1]);
  // The wheel with Ctrl zooms, as in Ditto, and by itself scrolls.
  assert.equal(img().fire('wheel', { ctrlKey: true, deltaY: -1, clientX: 60, clientY: 30 }).prevented, true);
  assert.deepEqual([img().style.width, Math.round(zoom * 10)], ['704px', 11]);
  for (let i = 0; i < 30; i++) img().fire('wheel', { ctrlKey: true, deltaY: 1, clientX: 60, clientY: 30 });
  assert.ok(zoom > 0 && img().style.width === '6px');
  assert.equal(img().fire('wheel', { ctrlKey: false, deltaY: 1 }).prevented, false);
});

test('the line below the clip says what Ditto says there', () => {
  const { V, page } = viewer();
  const date = page.Ditto.formatDate(1);
  const s = clip(1, { last_used_at: 1, never_auto_delete: true, quick_paste_text: 'sig', hotkey: 'Ctrl+Alt+KeyK', sticky: true });
  const first = `Added: ${date} | Last used: ${date}`;
  assert.equal(V.footer(details({ summary: clip(1, { last_used_at: 1 }) })), `${first} | Length: 19 | Words: 4`);
  assert.equal(V.footer(details({ summary: s })), `${first} | Never auto delete | Quick paste text: sig | Ctrl+Alt+K | Sticky | Length: 19 | Words: 4`);
  assert.equal(V.footer(details({ summary: clip(1, { last_used_at: 1, group_sticky: true }) }), { inGroup: true }).endsWith('| Sticky | Length: 19 | Words: 4'), true);
  assert.equal(V.footer({ ...PICTURE, summary: clip(1, { last_used_at: 1 }) }, { zoom: 0.5 }), `${first} | 640 × 480, 50%`);
  assert.equal(V.footer(details({ summary: clip(1, { last_used_at: 1 }), text: ' one\ttwo\r\n three ' })).endsWith('Length: 17 | Words: 3'), true);
});

test('how large it is: the picture, or the longest of the first hundred lines', () => {
  const { V, page } = viewer();
  assert.deepEqual(V.size(PICTURE), { width: 640, height: 480, picture: true });
  // Everything is 100 wide and 20 high on the stand-in page.
  assert.deepEqual(V.size(details({ text: 'one\ntwo\nthree' })), { width: 100, height: 60, picture: false });
  assert.deepEqual(V.size(details({ text: 'line\n'.repeat(5000) })).height, 2000);
  assert.deepEqual(V.size(details({ text: null, rtf_text: 'a\nb' })).height, 40);
  assert.equal(page.document.body.querySelector('.viewer-ruler'), null, 'the ruler is gone again');
});

test('the menu has the labels and the order of Ditto', () => {
  const { V } = viewer();
  const menu = (more = {}) => V.menu({ settings: {}, details: details({ html: '<p>', rtf_text: 'x' }), tab: 'rtf', own: true, change: () => {}, view: () => {}, ...more });
  const shown = (items) => items.map((i) => (i === '-' ? '-' : `${i.checked ? '✓ ' : ''}${i.label}${i.disabled ? ' (off)' : ''}`));
  assert.deepEqual(shown(menu()), [
    'Remember window position', '✓ Size window to content', '✓ Scale images to fit window', '✓ Hide description window on mouse clip selection', 'Wrap Text', 'Always on top', '-',
    'View as Text', '✓ View as RTF', 'View as HTML', 'View as Image (off)',
  ]);
  // Over the list there is no window to speak of.
  assert.deepEqual(shown(menu({ own: false })).filter((i) => i.endsWith('(off)')), ['Remember window position (off)', '✓ Size window to content (off)', '✓ Hide description window on mouse clip selection (off)', 'Always on top (off)', 'View as Image (off)']);
  const told = [];
  for (const item of menu({ settings: { viewer: { wrap_text: true } }, onTop: true, change: (patch) => told.push(patch), view: (tab) => told.push(tab), toggleOnTop: () => told.push('top') })) if (item !== '-') item.action();
  assert.deepEqual(told, [{ remember_position: true }, { size_to_content: false }, { scale_images: false }, { hide_on_click: false }, { wrap_text: false }, 'top', 'text', 'rtf', 'html', 'image']);
});

test('an option that is changed leaves the others as they are', async () => {
  const { V, page } = viewer();
  const settings = { theme: 'dark', viewer: { wrap_text: false, size: [300, 300], text_editor: '/usr/bin/x' } };
  await V.change(settings, { wrap_text: true });
  const { viewer: saved, theme } = page.calls[0][1].settings;
  assert.deepEqual([page.calls[0][0], theme, saved.wrap_text, saved.size, saved.text_editor], ['save_settings', 'dark', true, [300, 300], '/usr/bin/x']);
});

// ---- its window -----------------------------------------------------------------------------------

/** viewer.html, showing the clip 1 unless it is told otherwise. */
async function open({ shown = { id: 1, search: '', on_top: false }, isMac = false, program = {}, viewer: options = {} } = {}) {
  const calls = [];
  const menus = [];
  const state = { details: details(), groups: [], settings: { theme: 'light', language: 'en', font_size: 13, ui_zoom: 100, quick_paste_keyboard: { keys: {} }, viewer: { ...options } } };
  const answers = {
    get_settings: () => state.settings,
    app_info: () => ({ os: isMac ? 'macos' : 'windows', zoom_supported: true }),
    list_groups: () => state.groups,
    clip_details: () => { if (!state.details) throw new Error('clip not found'); return JSON.parse(JSON.stringify(state.details)); },
    viewer_shown: () => shown,
    save_settings: ({ settings }) => { state.settings = settings; return { settings, warnings: [] }; },
    ...program,
  };
  const page = makePage(['shortcuts.js', 'viewer.js', 'viewer-window.js'], {
    isMac,
    html: 'viewer.html',
    invoke: async (command, args) => { calls.push([command, args]); return answers[command] ? answers[command](args) : null; },
    menu: { Menu: { new: async ({ items }) => { menus.push(items); return { popup: async () => {}, close: async () => {} }; } } },
  });
  page.selection = { text: '', toString() { return this.text; }, selectAllChildren(node) { this.all = node; } };
  await tick(6);
  const $ = (id) => page.document.getElementById(id);
  const w = Object.assign(page, {
    state, menus, $, body: $('viewer-body'),
    all: (command) => calls.filter(([c]) => c === command).map(([, args]) => args),
    asked: () => calls.filter(([c]) => c === 'viewer_ask').map(([, { what }]) => what),
    clear: () => { calls.length = 0; menus.length = 0; },
    tabs: () => $('viewer-tabs').querySelectorAll('button').map((b) => (b.getAttribute('aria-selected') === 'true' ? `[${b.textContent}]` : b.textContent)),
    press: async (...key) => { const event = page.key(...key); await tick(); return event; },
    tell: async (event, payload) => { await page.emit(event, payload); await tick(); },
    menu: async () => { $('viewer-options').click(); await tick(); return menus.at(-1); },
  });
  return w;
}

test('the window shows the clip it was opened for', async () => {
  const w = await open();
  assert.deepEqual([w.tabs(), w.body.textContent, w.$('viewer-folder').hidden, w.$('viewer-title').textContent], [['[Text]', 'Info'], 'The quick brown fox', true, '']);
  assert.ok(w.$('viewer-data').textContent.endsWith('| Length: 19 | Words: 4'));
  // Opened and closed again before its page was there.
  const none = await open({ shown: null });
  assert.deepEqual([none.body.textContent, none.all('clip_details')], ['', []]);
});

test('and then the one it is told', async () => {
  const w = await open();
  w.state.details = details({ summary: clip(2, { group_id: 6 }), text: 'another', html: '<b>another</b>' });
  w.state.groups = [{ id: 5, name: 'Work', parent_id: null }, { id: 6, name: 'Letters', parent_id: 5 }];
  await w.tell('viewer-show', { id: 2, search: '', on_top: true });
  assert.deepEqual([w.tabs(), w.$('viewer-folder').textContent, w.$('viewer-folder').hidden, w.$('viewer-title').textContent], [['Text', '[HTML]', 'Info'], 'Work \\ Letters', false, '[Always on top]']);
  // The view is chosen for this clip, and the next has its own.
  await w.$('viewer-tabs').querySelectorAll('button')[0].click();
  await tick();
  assert.deepEqual([w.tabs(), w.body.textContent], [['[Text]', 'HTML', 'Info'], 'another']);
  await w.tell('viewer-show', { id: 2, search: '', on_top: false });
  assert.deepEqual([w.tabs(), w.$('viewer-title').textContent], [['[Text]', 'HTML', 'Info'], '']);
  w.state.details = details({ summary: clip(3), html: '<p>' });
  await w.tell('viewer-show', { id: 3, search: '', on_top: false });
  assert.deepEqual(w.tabs(), ['Text', '[HTML]', 'Info']);
});

test('an answer that comes late is not shown for the next clip', async () => {
  const waiting = [];
  const w = await open({ program: { clip_details: ({ id }) => (id === 1 ? details() : new Promise((done) => { waiting.push(() => done(details({ summary: clip(id), text: `clip ${id}` }))); })) } });
  w.tell('viewer-show', { id: 2, search: '', on_top: false });
  w.tell('viewer-show', { id: 3, search: '', on_top: false });
  await tick();
  waiting[1]();
  await tick();
  waiting[0]();
  await tick();
  assert.equal(w.body.textContent, 'clip 3');
});

test('RTF is drawn as it looks', async () => {
  const w = await open({ program: { viewer_rtf: ({ id }) => `<b>RTF of ${id}</b>` } });
  w.state.details = details({ summary: clip(2), rtf_text: 'RTF of 2' });
  await w.tell('viewer-show', { id: 2, search: '', on_top: false });
  assert.match(w.body.querySelector('iframe').srcdoc, /<b>RTF of 2<\/b>$/);
  await w.tell('viewer-show', { id: 2, search: 'of', on_top: false });
  assert.deepEqual([w.body.querySelector('iframe'), w.body.querySelectorAll('mark').length], [null, 1]);
});

test('a clip that has changed is drawn again, and one that has not is left alone', async () => {
  const w = await open();
  const before = w.body.children[0];
  await w.tell('clips-changed');
  assert.equal(w.body.children[0], before, 'what is selected in it stays selected');
  w.state.details.text = 'changed';
  await w.tell('clips-changed');
  assert.equal(w.body.textContent, 'changed');
  w.state.details = null;
  await w.tell('clips-changed');
  assert.equal(w.all('viewer_hide').length, 1, 'the clip is gone, and so is the window');
});

test('F3 in the list goes from one place to the next', async () => {
  const w = await open({ shown: { id: 1, search: 'o', on_top: false } });
  const current = () => w.body.querySelectorAll('mark').findIndex((m) => m.classList.contains('current'));
  await w.tell('viewer-find', { back: false });
  await w.tell('viewer-find', { back: false });
  assert.deepEqual([w.body.querySelectorAll('mark').length, current()], [2, 1]);
  await w.tell('viewer-find', { back: true });
  assert.equal(current(), 0);
});

test('Ditto\'s keys of the window', async () => {
  const w = await open();
  for (const key of ['n', 'p', 'N']) await w.press(key, ...(key === 'N' ? ['shift'] : []));
  assert.deepEqual(w.asked(), [{ step: 1 }, { step: -1 }], 'a capital letter is another key');
  await w.press('w');
  assert.deepEqual([w.all('save_settings')[0].settings.viewer.wrap_text, w.body.classList.contains('wrap')], [true, true]);
  await w.press('w');
  assert.equal(w.body.classList.contains('wrap'), false);
  await w.press('Escape');
  assert.equal(w.all('viewer_hide').length, 1);
  // Always on top, Esc is for the list, which closes.
  await w.tell('viewer-show', { id: 1, search: '', on_top: true });
  w.clear();
  await w.press('Escape');
  assert.deepEqual([w.all('viewer_hide'), w.asked().map((a) => a.key.key)], [[], ['Escape']]);
});

test('every other key is for the list, but those that scroll', async () => {
  for (const isMac of [false, true]) {
    const w = await open({ isMac });
    const main = isMac ? 'meta' : 'ctrl';
    for (const key of [['ArrowDown'], ['PageUp'], ['Home'], [' '], ['Tab'], ['x'], ['5'], ['Shift', 'shift']]) await w.press(...key);
    assert.deepEqual(w.asked(), [], 'nothing is typed into the search from here');
    for (const key of [['Enter'], ['F3'], ['e', main], ['Delete'], ['F3', 'shift'], [' ', 'ctrl'], ['1', main]]) assert.equal((await w.press(...key)).prevented, true);
    assert.deepEqual(w.asked().map(({ key: k }) => [k.key, k.ctrlKey, k.metaKey, k.shiftKey]), [['Enter', false, false, false], ['F3', false, false, false], ['e', !isMac, isMac, false], ['Delete', false, false, false], ['F3', false, false, true], [' ', true, false, false], ['1', !isMac, isMac, false]]);
    // Enter presses a button that has the keyboard.
    w.clear();
    w.$('viewer-close').focus();
    assert.equal((await w.press('Enter')).prevented, false);
    assert.deepEqual(w.asked(), []);
  }
});

test('text that is selected here is copied from here', async () => {
  const w = await open();
  await w.press('c', 'ctrl');
  assert.equal(w.asked().length, 1, 'nothing is selected: the clip is copied');
  w.selection.text = 'brown fox';
  w.clear();
  assert.equal((await w.press('c', 'ctrl')).prevented, false);
  assert.deepEqual(w.asked(), []);
  w.document.body.fire('copy');
  await tick();
  assert.deepEqual([w.asked(), w.document.getElementById('toast').textContent], [[{ copied: true }], 'Copied to the clipboard']);
  w.clear();
  await w.press('a', 'ctrl');
  assert.deepEqual([w.selection.all, w.asked()], [w.body, []], 'all of the description, not all clips');
});

test('its menu changes what it shows at once', async () => {
  const w = await open();
  const item = async (text) => (await w.menu()).find((i) => i.text === text || (i.text || '').startsWith(text));
  await (await item('Wrap Text')).action();
  await tick();
  assert.deepEqual([w.all('save_settings')[0].settings.viewer.wrap_text, w.body.classList.contains('wrap')], [true, true]);
  assert.equal((await item('Wrap Text')).checked, true);
  await (await item('Size window to content')).action();
  await tick();
  assert.deepEqual([w.all('save_settings')[1].settings.viewer.size_to_content, w.all('viewer_fit')], [false, [{ at: { left: 0, bottom: 0, width: 100, height: 20, picture: false } }]]);
  await (await item('Always on top')).action();
  assert.equal(w.all('viewer_toggle_on_top').length, 1);
  assert.deepEqual([(await item('View as Text')).checked, (await item('View as Image')).enabled], [true, false]);
  // It is the right-click menu, too, but not on text that is selected.
  w.clear();
  assert.equal(w.body.fire('contextmenu', { clientX: 5, clientY: 5 }).prevented, true);
  await tick();
  assert.equal(w.menus.length, 1);
  w.selection.text = 'fox';
  assert.equal(w.body.fire('contextmenu', { clientX: 5, clientY: 5 }).prevented, false);
});

test('settings that are changed elsewhere are followed', async () => {
  const w = await open();
  const before = w.body.children[0];
  await w.tell('settings-changed', { ...w.state.settings, font_size: 15 });
  assert.equal(w.body.children[0], before);
  await w.tell('settings-changed', { ...w.state.settings, viewer: { wrap_text: true } });
  assert.equal(w.body.classList.contains('wrap'), true);
});

test('a double click on its upper edge keeps it on top', async () => {
  const w = await open();
  w.$('viewer-head').fire('mousedown', { button: 0, detail: 2 });
  assert.equal(w.all('viewer_toggle_on_top').length, 1);
  w.$('viewer-close').fire('mousedown', { button: 0, detail: 2 });
  assert.equal(w.all('viewer_toggle_on_top').length, 1, 'but not on a button there');
  w.$('viewer-close').click();
  assert.equal(w.all('viewer_hide').length, 1);
});

// ---- the quick-paste window ---------------------------------------------------------------------------

const WINDOW = { info: { description_window: true } };
const shownClips = (p) => p.all('viewer_show').map((a) => a.id);

test('F3 opens the window beside the clip and closes it again', async () => {
  const p = await openPopup(WINDOW);
  await p.press('F3');
  assert.deepEqual(p.all('viewer_show'), [{ id: 1, search: '', at: { left: 10, bottom: 40, width: 100, height: 20, picture: false } }]);
  assert.deepEqual([p.preview(), p.document.activeElement], [false, p.search], 'the keyboard stays in the list');
  await p.press('F3');
  assert.deepEqual([p.all('viewer_hide').length, shownClips(p)], [1, [1]]);
  await p.press('F3');
  await p.press('Escape');
  assert.deepEqual([p.all('viewer_hide').length, p.all('hide_popup').length], [2, 0]);
});

test('the window follows the list', async () => {
  const p = await openPopup(WINDOW);
  await p.press('F3');
  await p.press('ArrowDown');
  await p.press('ArrowDown');
  await p.press('ArrowUp');
  assert.deepEqual(shownClips(p), [1, 2, 3, 2]);
  // It looks for itself whether the clip has changed.
  await p.emit('clips-changed');
  await p.pass(500);
  assert.deepEqual(shownClips(p), [1, 2, 3, 2]);
  await p.press('F3');
  await p.press('ArrowDown');
  assert.equal(shownClips(p).length, 4, 'closed, it is not opened again');
});

test('Ditto\'s keys for the next description and the one before', async () => {
  const p = await openPopup({ ...WINDOW, settings: { quick_paste_keyboard: { keys: { next_full_description: ['F8'], previous_full_description: ['F6'] }, double_keystroke_timeout_ms: 350 } } });
  await p.press('F3');
  await p.press('F8');
  await p.press('F8');
  await p.press('F6');
  assert.deepEqual(shownClips(p), [1, 2, 3, 2]);
});

test('a click on a clip closes the window, unless that is off or it is on top', async () => {
  const click = async (p) => { p.rows()[1].fire('mousedown', { button: 0 }); await tick(); };
  let p = await openPopup(WINDOW);
  await p.press('F3');
  await click(p);
  assert.equal(p.all('viewer_hide').length, 1);
  p = await openPopup(WINDOW);
  await p.press('F3');
  p.rows()[1].fire('mousedown', { button: 2 });
  assert.equal(p.all('viewer_hide').length, 0, 'the right button opens the menu');
  p = await openPopup(WINDOW);
  p.settings.viewer.hide_on_click = false;
  await p.press('F3');
  await click(p);
  assert.equal(p.all('viewer_hide').length, 0);
  p = await openPopup(WINDOW);
  await p.press('F3');
  await p.emit('viewer-show', { id: 1, search: '', on_top: true });
  await click(p);
  assert.equal(p.all('viewer_hide').length, 0);
});

test('a new search closes it, and while there is one F3 goes to the next place', async () => {
  const p = await openPopup(WINDOW);
  await p.press('F3');
  p.search.value = 'text';
  p.search.fire('input');
  await p.pass(1000);
  assert.equal(p.all('viewer_hide').length, 1);
  await p.press('F3');
  assert.deepEqual(p.all('viewer_show').at(-1).search, 'text');
  await p.press('F3');
  await p.press('F3', 'shift');
  assert.deepEqual([p.all('viewer_find'), p.all('viewer_hide').length], [[{ back: false }, { back: true }], 1]);
});

test('it closes when a menu or a dialog opens, unless it is on top', async () => {
  for (const onTop of [false, true]) {
    for (const opens of [
      (p) => p.press('Enter', 'alt'),
      (p) => p.press('F2'),
      (p) => p.press('F7'),
      (p) => p.press('g', 'ctrl'),
      (p) => p.click(p.document.getElementById('group-button')),
      (p) => p.click(p.document.getElementById('menu-button')),
    ]) {
      const p = await openPopup(WINDOW);
      await p.press('F3');
      if (onTop) await p.emit('viewer-show', { id: 1, search: '', on_top: true });
      await opens(p);
      assert.equal(p.all('viewer_hide').length, onTop ? 0 : 1, String(opens));
    }
  }
  // The right-click menu leaves it open, as in Ditto.
  const p = await openPopup(WINDOW);
  await p.press('F3');
  await p.press('F10', 'shift');
  assert.deepEqual([p.menus.length, p.all('viewer_hide').length], [1, 0]);
});

test('"Always on top" is for the window while there is one', async () => {
  const p = await openPopup(WINDOW);
  await p.press(' ', 'ctrl');
  assert.deepEqual([p.all('toggle_keep_open').length, p.all('viewer_toggle_on_top').length], [1, 0]);
  await p.press('F3');
  await p.press(' ', 'ctrl');
  assert.deepEqual([p.all('toggle_keep_open').length, p.all('viewer_toggle_on_top').length], [1, 1]);
  // On top it outlives the list: Esc is for the list then.
  await p.emit('viewer-show', { id: 1, search: '', on_top: true });
  await p.press('Escape');
  assert.deepEqual([p.all('viewer_hide').length, p.all('hide_popup').length], [0, 1]);
  await p.emit('popup-shown', {});
  await tick();
  assert.equal(p.all('viewer_hide').length, 0);
  await p.press('ArrowDown');
  assert.equal(shownClips(p).at(-1), 2, 'and it follows the list when that comes back');
});

test('the window has been closed', async () => {
  const p = await openPopup(WINDOW);
  await p.press('F3');
  await p.emit('viewer-closed');
  await p.press('ArrowDown');
  assert.deepEqual([shownClips(p), p.all('viewer_hide').length], [[1], 0]);
  await p.press('F3');
  assert.deepEqual(shownClips(p), [1, 2]);
});

test('what is asked for in the window is done in the list', async () => {
  const p = await openPopup(WINDOW);
  globalThis.KeyboardEvent = class { constructor(type, init) { Object.assign(this, init, { type, target: p.document.body, currentTarget: p.document, preventDefault() {}, stopPropagation() {}, getModifierState: () => false }); } };
  p.document.dispatchEvent = (event) => { for (const [type, handler] of p.listeners.slice()) if (type === event.type) handler(event); };
  await p.press('F3');
  await p.emit('viewer-asked', { step: 1 });
  await tick();
  await p.emit('viewer-asked', { step: 1 });
  await tick();
  await p.emit('viewer-asked', { step: -1 });
  await tick();
  assert.deepEqual(shownClips(p), [1, 2, 3, 2]);
  await p.emit('viewer-asked', { key: { key: 'Enter', code: 'Enter', ctrlKey: false, altKey: false, shiftKey: false, metaKey: false, repeat: false } });
  await tick();
  assert.deepEqual(p.all('paste_clips').map(({ request }) => request.ids), [[2]]);
  await p.emit('viewer-asked', null);
  delete globalThis.KeyboardEvent;
});

test('where the window cannot be had the clip is shown over the list', async () => {
  const p = await openPopup({ ...WINDOW, program: { viewer_show: () => { throw new Error('no screen'); } } });
  await p.press('F3');
  await tick(6);
  assert.deepEqual([p.preview(), p.body.textContent], [true, 'the text of 1']);
  await p.press('ArrowDown');
  assert.equal(p.body.textContent, 'the text of 2');
  await p.press('F3');
  assert.deepEqual([p.preview(), p.all('viewer_hide').length], [false, 0]);
});

test('over the list there is the same menu, and Wrap Text has a key', async () => {
  const p = await openPopup({ settings: { quick_paste_keyboard: { keys: { toggle_description_word_wrap: ['F9'] }, double_keystroke_timeout_ms: 350 } } });
  await p.press('F9');
  assert.equal(p.all('save_settings').length, 0, 'nothing is shown');
  await p.press('F3');
  assert.deepEqual([p.preview(), p.body.classList.contains('wrap')], [true, false]);
  await p.press('F9');
  assert.deepEqual([p.all('save_settings')[0].settings.viewer.wrap_text, p.body.classList.contains('wrap')], [true, true]);
  await p.click(p.document.getElementById('preview-options'));
  const items = p.menus.at(-1);
  const wrap = items.find((i) => (i.text || '').startsWith('Wrap Text'));
  assert.deepEqual([wrap.checked, wrap.accelerator, items.find((i) => i.text === 'Remember window position').enabled], [true, 'F9', false]);
  await wrap.action();
  await tick();
  assert.equal(p.body.classList.contains('wrap'), false);
  // What is searched for is marked here as well, and F3 goes through it.
  await p.press('F3');
  p.search.value = 'text';
  p.search.fire('input');
  await p.pass(1000);
  await p.press('F3');
  assert.equal(p.body.querySelectorAll('mark').length, 1);
  await p.press('F3');
  assert.deepEqual([p.preview(), p.body.querySelector('mark').classList.contains('current')], [true, true]);
});
