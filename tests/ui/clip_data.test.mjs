// Tests of the window "Delete Clip Data" (ui/clip_data.js), with a stand-in program behind it:
//   node --test "tests/ui/*.test.mjs"
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { makePage } from './fake-page.mjs';

const read = (path) => readFileSync(new URL(`../../${path}`, import.meta.url), 'utf8');
const tick = () => new Promise((done) => setImmediate(done));
const at = (text) => new Date(text).getTime();
const summary = (id, more = {}) => ({ id, description: `clip ${id}`, created_at: at('2026-03-01T10:00:00'), last_used_at: at('2026-03-02T10:00:00'), never_auto_delete: false, quick_paste_text: null, hotkey: null, sticky: false, ...more });

// Three clips, as the program lists them: the largest item is first.
const DATA = {
  clips: [
    [1, 'A picture', null, at('2026-03-01T10:00:00'), at('2026-03-05T10:00:00')],
    [2, 'Letter\nto Anna', 'sig', at('2026-03-02T10:00:00'), at('2026-03-04T10:00:00')],
    [3, '', null, at('2026-03-03T10:00:00'), at('2026-03-03T10:00:00')],
  ],
  formats: ['html', 'png', 'text'],
  items: [[0, 1, 5000], [1, 0, 300], [1, 2, 40], [2, 2, 8]],
  db_bytes: 2048,
  database: 1,
};

/** Only what makes the list, without a window. */
const pure = () => makePage(['clip_data.js']).Ditto.clipData;

async function open({ isMac = false, data = DATA, program = {}, settings = {} } = {}) {
  const calls = [];
  const menus = [];
  const answers = {
    get_settings: () => ({ theme: 'light', language: 'en', font_size: 13, ui_zoom: 100, ...settings }),
    app_info: () => ({ zoom_supported: true }),
    clip_data_items: () => data,
    clip_data_delete: ({ items }) => [{ items: items.length, clips: 0, hotkeys: false }, 1024],
    clip_data_item: ({ id }) => ({ summary: summary(id), text: `text of ${id}`, text_truncated: false, html: null, image: null }),
    ...program,
  };
  const page = makePage(['clip_data.js'], {
    isMac,
    html: 'clip_data.html',
    invoke: async (command, args) => { calls.push([command, args]); return answers[command] ? answers[command](args) : null; },
    menu: { Menu: { new: async ({ items }) => { menus.push(items); return { popup: async () => {}, close: async () => {} }; } } },
  });
  for (let i = 0; i < 8; i += 1) await tick();
  const $ = page.document.getElementById;
  const settle = async () => { for (let i = 0; i < 8; i += 1) await tick(); };
  const p = {
    ...page, $, menus, settle,
    calls: (command) => calls.filter(([c]) => (command ? c === command : !['get_settings', 'app_info', 'clip_data_items'].includes(c))).map(([c, a]) => (command ? a : [c, a])),
    clear: () => { calls.length = 0; menus.length = 0; },
    rows: () => $('rows').querySelectorAll('.row'),
    cells: (i) => p.rows()[i].children.map((c) => c.textContent),
    /** The items that are listed, as their clip and format. */
    listed: () => p.rows().map((r) => `${r.children[0].textContent} ${r.children[5].textContent}`),
    selected: () => p.rows().filter((r) => r.classList.contains('selected')).map((r) => Number(r.dataset.index)),
    caret: () => p.rows().findIndex((r) => r.classList.contains('caret')),
    head: (name) => $('head').querySelectorAll('button').find((b) => b.textContent.startsWith(name)),
    figures: () => [$('database-size').textContent, $('selected-size').textContent, $('selected-count').textContent],
    box: () => ($('layer').hidden ? null : $('layer').textContent),
    button: async (label) => { $('layer').querySelectorAll('button').find((b) => b.textContent === label).click(); await settle(); },
    press: async (...key) => { const event = page.key(...key); await settle(); return event; },
    mouse: (i, init = {}) => p.rows()[i].fire('mousedown', { button: 0, ...init }),
    tickBox: (id) => { $(`by-${id}`).type = 'checkbox'; $(`by-${id}`).click(); },
    /** Whether an element has the keyboard. (Two elements that are not the same take long to be compared.) */
    has: (id) => page.document.activeElement === $(id),
    shown: () => ($('description').hidden ? null : $('description-body').textContent),
    toast: () => ($('toast') || { textContent: '' }).textContent,
  };
  p.clear();
  return p;
}

// ---- the list, without a window -------------------------------------------------------------------

test('what the program lists is read as it is meant', () => {
  const items = pure().unpack(DATA);
  assert.deepEqual(items.map((i) => [i.id, i.format, i.size, i.quick]), [[1, 'png', 5000, ''], [2, 'html', 300, 'sig'], [2, 'text', 40, 'sig'], [3, 'text', 8, '']]);
  assert.deepEqual([items[1].title, items[1].created, items[1].used], ['Letter\nto Anna', at('2026-03-02T10:00:00'), at('2026-03-04T10:00:00')]);
  assert.deepEqual(pure().unpack({ clips: [], formats: [], items: [] }), []);
});

test('items are found by what is ticked, all of it', () => {
  const { matches, unpack } = pure();
  const items = unpack(DATA);
  const found = (wanted) => items.filter((i) => matches(i, wanted)).map((i) => `${i.id} ${i.format}`);
  assert.equal(found({}).length, 4);
  // As in Ditto: upper and lower case are the same, and a clip without a title is never left out for it.
  assert.deepEqual(found({ title: 'LETTER' }), ['2 html', '2 text', '3 text']);
  assert.deepEqual(found({ title: '' }).length, 4);
  assert.deepEqual(found({ format: 'text' }), ['2 text', '3 text']);
  const range = (from, to) => ({ from: at(from), to: at(to) });
  assert.deepEqual(found({ created: range('2026-03-01T10:00:00', '2026-03-02T09:59:59') }), ['1 png']);
  assert.deepEqual(found({ created: range('2026-03-02T10:00:00', '2026-03-03T10:00:00') }), ['2 html', '2 text', '3 text'], 'both ends count');
  assert.deepEqual(found({ used: range('2026-03-04T00:00:00', '2026-03-31T00:00:00') }), ['1 png', '2 html', '2 text']);
  assert.deepEqual(found({ title: 'letter', format: 'text', created: range('2026-03-02T00:00:00', '2026-03-02T23:59:59') }), ['2 text']);
  // A time is looked at by the second, which is what can be typed.
  const [item] = unpack({ ...DATA, clips: [[1, 'x', null, at('2026-03-01T10:00:00') + 999, 0]], items: [[0, 0, 1]] });
  assert.ok(matches(item, { created: range('2026-03-01T10:00:00', '2026-03-01T10:00:00') }));
});

test('a moment is written and read as the input does', () => {
  const { forInput, fromInput } = pure();
  const now = at('2026-12-01T07:05:09');
  assert.equal(forInput(now), '2026-12-01T07:05:09');
  for (const text of ['2026-12-01T07:05:09', ' 2026-12-01 07:05:09 ', '2026-12-01T07:05:09.000']) assert.equal(fromInput(text), now, text);
  assert.equal(fromInput('2026-12-01T07:05'), at('2026-12-01T07:05:00'));
  assert.equal(fromInput('2026-12-01'), at('2026-12-01T00:00:00'));
  for (const text of ['', 'x', '2026', '2026-13-01', '2026-02-31', '2026-01-00', '2026-01-01T10:75', '1.12.2026']) assert.equal(fromInput(text), null, text);
});

test('a column sorts by what is in it', () => {
  const { sorted, unpack, COLUMNS } = pure();
  const items = unpack(DATA);
  const order = (column, descending) => sorted(items, column, descending).map((i) => `${i.id} ${i.format}`);
  assert.deepEqual(COLUMNS.map((c) => c.name), ['ID', 'Title', 'Quick Paste Text', 'Created', 'Last Used', 'Format', 'Data Size']);
  assert.deepEqual(order('id', true), ['3 text', '2 html', '2 text', '1 png']);
  assert.deepEqual(order('id', false), ['1 png', '2 html', '2 text', '3 text']);
  assert.deepEqual(order('title', false), ['3 text', '1 png', '2 html', '2 text']);
  assert.deepEqual(order('quick', true), ['2 html', '2 text', '1 png', '3 text']);
  assert.deepEqual(order('used', true), ['1 png', '2 html', '2 text', '3 text']);
  assert.deepEqual(order('format', false), ['2 html', '1 png', '2 text', '3 text']);
  assert.deepEqual(order('size', false), ['3 text', '2 text', '2 html', '1 png']);
});

test('only the rows that are in view are drawn', () => {
  const { drawnRows } = pure();
  assert.deepEqual(drawnRows(0, 240, 24, 4), [0, 4]);
  assert.deepEqual(drawnRows(0, 240, 24, 100000), [0, 18]);
  assert.deepEqual(drawnRows(24 * 50000, 240, 24, 100000), [49992, 50018]);
  assert.deepEqual(drawnRows(24 * 99990, 240, 24, 100000), [99982, 100000]);
  assert.deepEqual(drawnRows(999999, 240, 24, 4), [4, 4]);
});

test('what is deleted goes from the last row to the first, in steps', () => {
  const { steps } = pure();
  assert.deepEqual(steps([1, 2, 3, 4, 5], 2), [[5, 4], [3, 2], [1]]);
  assert.deepEqual(steps([], 2), []);
});

// ---- the window -------------------------------------------------------------------------------------

test('everything is listed when the window opens', async () => {
  const p = await open();
  assert.deepEqual(p.listed(), ['1 png', '2 html', '2 text', '3 text']);
  const D = p.Ditto;
  assert.deepEqual(p.cells(1), ['2', 'Letter to Anna', 'sig', D.formatDate(DATA.clips[1][3]), D.formatDate(DATA.clips[1][4]), 'html', '300 B']);
  assert.equal(p.cells(3)[1], '(blank)');
  assert.deepEqual(p.figures(), ['2.0 KB', '0 B', '0']);
  assert.deepEqual(p.$('format').children.map((o) => o.value), ['html', 'png', 'text']);
  assert.equal(p.$('delete').disabled, true);
  // As in Ditto the ranges of time start with this moment, and are off.
  for (const id of ['created-from', 'created-to', 'used-from', 'used-to']) assert.ok(Math.abs(p.Ditto.clipData.fromInput(p.$(id).value) - Date.now()) < 60000, id);
  assert.deepEqual(['title', 'created', 'format', 'used'].map((id) => p.$(`by-${id}`).checked), [false, false, false, false]);
  assert.ok(p.has('items'));
  const empty = await open({ data: { clips: [], formats: [], items: [], db_bytes: 100 } });
  assert.equal(empty.$('message').textContent, 'There is no clip data to list');
});

test('a search is off until it is ticked, and then its field has the keyboard', async () => {
  const p = await open();
  for (const [id, fields] of [['title', ['title']], ['format', ['format']], ['created', ['created-from', 'created-to']], ['used', ['used-from', 'used-to']]]) {
    p.tickBox(id);
    assert.ok(p.has(fields[0]), id);
    assert.deepEqual(fields.map((f) => p.$(f).disabled), fields.map(() => false));
    p.tickBox(id);
    assert.deepEqual(fields.map((f) => p.$(f).disabled), fields.map(() => true));
  }
});

test('the search is carried out with the button and with Enter, wherever the keyboard is', async () => {
  const p = await open();
  p.tickBox('title');
  p.$('title').value = 'picture';
  assert.equal(p.listed().length, 4, 'not while it is typed');
  p.$('search').click();
  assert.deepEqual(p.listed(), ['1 png', '3 text']);
  p.$('title').value = 'letter';
  p.$('title').focus();
  assert.equal((await p.press('Enter')).prevented, true);
  assert.deepEqual(p.listed(), ['2 html', '2 text', '3 text']);
  p.tickBox('format');
  p.$('format').value = 'html';
  p.$('items').focus();
  await p.press('Enter');
  assert.deepEqual(p.listed(), ['2 html']);
  // A button that has the keyboard is not pressed by it.
  p.$('delete').focus();
  p.tickBox('title');
  p.tickBox('format');
  p.$('delete').focus();
  await p.press('Enter');
  assert.deepEqual([p.listed().length, p.box()], [4, null]);
  p.tickBox('used');
  p.$('used-from').value = '2026-03-04T00:00:00';
  p.$('used-to').value = 'nonsense';
  await p.press('Enter');
  assert.deepEqual(p.listed(), ['1 png', '2 html', '2 text'], 'what cannot be read leaves that end open');
  assert.deepEqual(['used-from', 'used-to'].map((id) => p.$(id).classList.contains('invalid')), [false, true]);
});

test('what is not listed any more is not selected any more', async () => {
  const p = await open();
  p.mouse(0);
  p.mouse(2, { shiftKey: true });
  assert.deepEqual([p.selected(), p.figures().slice(1)], [[0, 1, 2], ['5.2 KB', '3']]);
  p.tickBox('format');
  p.$('format').value = 'text';
  p.$('search').click();
  assert.deepEqual([p.listed(), p.selected(), p.figures().slice(1)], [['2 text', '3 text'], [0], ['40 B', '1']]);
  // Nor is it selected again when it comes back.
  p.tickBox('format');
  p.$('search').click();
  assert.deepEqual(p.selected(), [2]);
});

test('a click on a column sorts, and the next one the other way round', async () => {
  const p = await open();
  p.mouse(0);
  p.head('ID').click();
  assert.deepEqual([p.listed(), p.selected()], [['3 text', '2 html', '2 text', '1 png'], [3]]);
  assert.match(p.head('ID').textContent, /▼/);
  // As in Ditto, also of another column.
  p.head('Data Size').click();
  assert.deepEqual(p.listed(), ['3 text', '2 text', '2 html', '1 png']);
  assert.match(p.head('Data Size').textContent, /▲/);
  assert.doesNotMatch(p.head('ID').textContent, /▼|▲/);
  // What is found by the next search is in that order.
  p.tickBox('format');
  p.$('format').value = 'text';
  p.$('search').click();
  assert.deepEqual(p.listed(), ['3 text', '2 text']);
});

test('rows are selected with the mouse and the keyboard', async () => {
  for (const isMac of [false, true]) {
    const p = await open({ isMac });
    const mod = isMac ? 'meta' : 'ctrl';
    p.mouse(1);
    assert.deepEqual([p.selected(), p.caret()], [[1], 1]);
    p.mouse(3, { [`${mod}Key`]: true });
    assert.deepEqual([p.selected(), p.caret(), p.figures().slice(1)], [[1, 3], 3, ['308 B', '2']]);
    p.mouse(1, { [`${mod}Key`]: true });
    assert.deepEqual(p.selected(), [3]);
    p.mouse(0);
    await p.press('ArrowDown');
    assert.deepEqual([p.selected(), p.caret()], [[1], 1]);
    await p.press('ArrowDown', 'shift');
    assert.deepEqual([p.selected(), p.caret()], [[1, 2], 2]);
    await p.press('ArrowUp', mod);
    assert.deepEqual([p.selected(), p.caret()], [[1, 2], 1]);
    await p.press(' ', mod);
    assert.deepEqual(p.selected(), [2]);
    await p.press('End');
    assert.deepEqual([p.selected(), p.caret()], [[3], 3]);
    await p.press('Home', 'shift');
    assert.deepEqual(p.selected(), [0, 1, 2, 3]);
    await p.press('PageDown');
    assert.deepEqual(p.selected(), [3]);
    await p.press('a', mod);
    assert.equal(p.selected().length, 4);
    // With the right button what is selected stays, if it was pressed on it.
    p.mouse(2, { button: 2 });
    assert.equal(p.selected().length, 4);
    p.mouse(1);
    p.mouse(2, { button: 2 });
    assert.deepEqual(p.selected(), [2]);
  }
});

test('nothing is deleted unasked', async () => {
  const p = await open();
  // With nothing selected there is nothing to ask.
  await p.press('Delete');
  assert.equal(p.box(), null);
  p.mouse(1);
  for (const ask of [() => p.press('Delete'), () => p.$('delete').click()]) {
    await ask();
    await p.settle();
    assert.equal(p.box(), 'Delete selected items? This cannot be undone!CancelOK');
    await p.button('Cancel');
    assert.deepEqual([p.box(), p.calls()], [null, []]);
    await ask();
    await p.settle();
    await p.press('Escape');
    assert.deepEqual([p.box(), p.calls()], [null, []]);
  }
  assert.deepEqual([p.listed().length, p.selected()], [4, [1]]);
  // On a Mac there is another key for it.
  const mac = await open({ isMac: true });
  mac.mouse(0);
  await mac.press('Backspace', 'meta');
  assert.match(mac.box(), /^Delete selected items/);
});

test('what was selected is deleted, and the row that takes its place is selected', async () => {
  const p = await open();
  p.mouse(1);
  p.mouse(2, { ctrlKey: true });
  await p.press('Delete');
  await p.button('OK');
  // From the last row to the first.
  assert.deepEqual(p.calls(), [['clip_data_delete', { items: [[2, 'text'], [2, 'html']], database: 1 }]]);
  assert.deepEqual([p.listed(), p.selected(), p.box(), p.has('items')], [['1 png', '3 text'], [1], null, true]);
  assert.deepEqual(p.figures(), ['1.0 KB', '8 B', '1']);
  assert.deepEqual(p.$('format').children.map((o) => o.value), ['png', 'text']);
  await p.press('Delete');
  await p.button('OK');
  assert.deepEqual([p.listed(), p.selected()], [['1 png'], [0]]);
  await p.press('Delete');
  await p.button('OK');
  assert.deepEqual([p.listed(), p.figures()[2], p.$('message').textContent], [[], '0', 'There is no clip data to list']);
});

/** A list of many items. */
const many = (n) => ({ clips: Array.from({ length: n }, (_, i) => [i + 1, `clip ${i + 1}`, null, i, i]), formats: ['text'], items: Array.from({ length: n }, (_, i) => [i, 0, n - i]), db_bytes: 1 });

test('many items are deleted in steps, and that can be stopped', async () => {
  const waiting = [];
  const p = await open({ data: many(250), program: { clip_data_delete: () => new Promise((done) => waiting.push(() => done([{ items: 100, clips: 100, hotkeys: false }, 512]))) } });
  await p.press('a', 'ctrl');
  await p.press('Delete');
  await p.button('OK');
  assert.equal(p.box(), 'Deleting clip itemsDeleting selected itemsCancel');
  const bar = p.$('layer').querySelector('progress');
  assert.deepEqual([Number(bar.value), bar.max, p.calls('clip_data_delete').length, p.calls('clip_data_delete')[0].items.length], [0, 250, 1, 100]);
  // Meanwhile the list is off, and nothing else is deleted.
  assert.ok(p.$('items').classList.contains('off'));
  waiting.shift()();
  await p.settle();
  assert.deepEqual([Number(bar.value), p.calls('clip_data_delete').length, p.figures()[0]], [100, 2, '512 B']);
  p.$('layer').querySelectorAll('button')[0].click();
  waiting.shift()();
  await p.settle();
  // The step that was under way is done. The first fifty are left.
  assert.deepEqual([p.calls('clip_data_delete').length, p.box(), p.$('items').classList.contains('off')], [2, null, false]);
  assert.equal(p.$('items').getAttribute('aria-rowcount'), '50');
  assert.deepEqual([p.selected(), p.listed()[0]], [[0], '1 text']);
});

test('what could not be deleted stays and is said', async () => {
  let refuse = false;
  const p = await open({ data: many(150), program: { clip_data_delete: ({ items }) => { if (refuse) throw 'the history is locked'; refuse = true; return [{ items: items.length }, 1]; } } });
  await p.press('a', 'ctrl');
  await p.press('Delete');
  await p.button('OK');
  assert.deepEqual([p.toast(), p.$('items').getAttribute('aria-rowcount'), p.box()], ['the history is locked', '50', null]);
});

test('nothing is deleted of another history than the one that was listed', async () => {
  let data = DATA;
  const program = {
    clip_data_items: () => data,
    clip_data_delete: ({ items, database }) => { if (database !== data.database) throw 'This clip data is no longer in the history.'; return [{ items: items.length }, 1]; },
  };
  const p = await open({ program });
  p.mouse(1);
  await p.press('Delete');
  // While it is asked, another history is opened, with other clips of the same numbers.
  data = { ...DATA, items: [[1, 0, 300], [2, 2, 8]], database: 2 };
  p.emit('database-changed');
  await p.settle();
  await p.button('OK');
  assert.deepEqual(p.calls('clip_data_delete'), [{ items: [[2, 'html']], database: 1 }]);
  assert.deepEqual([p.toast(), p.listed()], ['This clip data is no longer in the history.', ['2 html', '3 text']]);
  // What is picked in this one is deleted in this one.
  p.mouse(1);
  await p.press('Delete');
  await p.button('OK');
  assert.deepEqual([p.calls('clip_data_delete')[1], p.listed()], [{ items: [[3, 'text']], database: 2 }, ['2 html']]);
});

test('an item is shown in full, and the next and the last one', async () => {
  const p = await open();
  await p.press('F3');
  assert.deepEqual([p.shown(), p.calls()], [null, []], 'nothing is selected');
  p.mouse(1);
  await p.press('F3');
  assert.deepEqual([p.shown(), p.calls('clip_data_item')], ['text of 2', [{ id: 2, format: 'html' }]]);
  assert.match(p.$('description-about').textContent, /^Added: .+ \| Last used: [^|]+$/);
  // It follows what is selected.
  await p.press('ArrowDown');
  await p.press('ArrowDown');
  assert.deepEqual([p.shown(), p.calls('clip_data_item').at(-1)], ['text of 3', { id: 3, format: 'text' }]);
  await p.press('p');
  assert.deepEqual([p.selected(), p.shown()], [[2], 'text of 2']);
  await p.press('N');
  await p.press('n');
  assert.deepEqual([p.selected(), p.shown()], [[3], 'text of 3'], 'there is no next one');
  // Esc closes it and never the window.
  await p.press('Escape');
  await p.press('Escape');
  assert.deepEqual([p.shown(), p.calls('clip_data_close')], [null, []]);
  await p.press('p');
  assert.equal(p.shown(), 'text of 2', 'both show it again');
  // A search closes it.
  await p.press('Enter');
  assert.equal(p.shown(), null);
});

test('an item is shown as what it is', async () => {
  let found;
  const p = await open({ program: { clip_data_item: () => found } });
  p.mouse(0);
  const show = async (item) => { found = item && { summary: summary(1), text: 'the title', text_truncated: false, html: null, image: null, ...item }; await p.press('F3'); return p.$('description-body').children[0]; };
  assert.deepEqual([(await show({ text: 'long', text_truncated: true })).tagName, p.shown()], ['PRE', 'long\n…']);
  const image = await show({ image: 'data:image/png;base64,AA' });
  assert.deepEqual([image.tagName, image.src], ['IMG', 'data:image/png;base64,AA']);
  const frame = await show({ html: '<b>x</b><script>alert(1)</script>' });
  assert.deepEqual([frame.tagName, frame.getAttribute('sandbox')], ['IFRAME', '']);
  await show({ summary: summary(1, { never_auto_delete: true, quick_paste_text: 'sig', hotkey: 'Ctrl+KeyJ', sticky: true }) });
  assert.match(p.$('description-about').textContent, / \| Never auto delete \| Quick paste text: sig \| Hot key: Ctrl\+J \| Sticky$/);
  await p.press('Escape');
  await show(null);
  assert.deepEqual([p.shown(), p.toast()], [null, 'This clip data is no longer in the history.']);
});

test('the menu of the list is Ditto\'s', async () => {
  const p = await open({ program: { clip_data_save: () => '/tmp/clip-2.txt' } });
  const menu = async (i, button = 2) => { p.menus.length = 0; if (i !== null) { p.mouse(i, { button }); p.rows()[i].fire('contextmenu', { clientX: 1, clientY: 1 }); } else p.$('items').fire('contextmenu', { clientX: 1, clientY: 1 }); await p.settle(); return p.menus[0]; };
  assert.deepEqual((await menu(null)).map((i) => i.enabled), [false, false, false]);
  const items = await menu(2);
  assert.deepEqual(items.map((i) => [i.text, i.accelerator, i.enabled]), [['View Full Description', 'F3', true], ['Save To File…', undefined, true], ['Properties…', 'Alt+Enter', true]]);
  items[0].action();
  await p.settle();
  assert.equal(p.shown(), 'text of 2');
  items[1].action();
  await p.settle();
  assert.deepEqual([p.calls('clip_data_save'), p.toast()], [[{ id: 2, format: 'text' }], 'Saved to /tmp/clip-2.txt']);
  items[2].action();
  await p.settle();
  assert.deepEqual(p.calls('clip_data_properties'), [{ id: 2 }]);
  // Of HTML, say, nothing can be saved.
  assert.deepEqual((await menu(1)).map((i) => i.enabled), [true, false, true]);
  await p.press('Enter', 'alt');
  assert.deepEqual(p.calls('clip_data_properties').length, 2);
});

test('the database is compacted when that was confirmed', async () => {
  const p = await open({ program: { clip_data_compact: () => 1048576 } });
  p.$('compact').click();
  await p.settle();
  assert.equal(p.box(), 'Warning this can take quite a long time and require up to double the hard drive space as your current database size, Continue?CancelOK');
  await p.button('Cancel');
  assert.deepEqual([p.calls(), p.figures()[0]], [[], '2.0 KB']);
  p.$('compact').click();
  await p.settle();
  await p.button('OK');
  assert.deepEqual([p.calls(), p.figures()[0], p.$('compact').disabled], [[['clip_data_compact', {}]], '1.0 MB', false]);
});

test('Close closes, and the interface size can be changed here too', async () => {
  const p = await open();
  p.$('close').click();
  assert.deepEqual(p.calls(), [['clip_data_close', {}]]);
  await p.press('=', 'ctrl');
  assert.deepEqual(p.calls().at(-1), ['set_ui_zoom', { percent: 110 }]);
});

test('the page has what it needs and the program knows its commands', () => {
  const page = read('ui/clip_data.html');
  for (const file of ['common.js', 'i18n.js', 'clip_data.js', 'common.css', 'clip_data.css']) assert.ok(page.includes(`"${file}"`), file);
  const script = read('ui/clip_data.js');
  for (const [, id] of script.matchAll(/\$\('([a-z-]+)'\)/g)) assert.ok(page.includes(`id="${id}"`), id);
  const main = read('app/src/main.rs');
  const asked = [...script.matchAll(/(?:invoke|call)\('(clip_data_[a-z]+)'/g)].map((m) => m[1]);
  assert.ok(asked.length >= 7, asked.join());
  for (const command of asked) assert.ok(main.includes(`clip_data::${command},`), command);
  assert.match(read('app/capabilities/clip-data.json'), /"windows": \["clip-data"\]/);
});
