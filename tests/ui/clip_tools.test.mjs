// Tests of ui/clip_tools.js, on the quick-paste window with a stand-in program behind it:
//   node --test "tests/ui/*.test.mjs"
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { makePage } from './fake-page.mjs';

const read = (path) => readFileSync(new URL(`../../${path}`, import.meta.url), 'utf8');
const clip = (id, more = {}) => ({ id, kind: 'text', description: `clip ${id}`, formats: ['text'], created_at: 1, last_used_at: 1, size_bytes: 1, group_id: null, sticky: false, group_sticky: false, never_auto_delete: false, hotkey: null, quick_paste_text: null, source_app: null, has_thumbnail: false, ...more });
const tick = () => new Promise((done) => setImmediate(done));
const GROUPS = [{ id: 7, name: 'Work', parent_id: null, clip_count: 1 }, { id: 8, name: 'Letters', parent_id: 7, clip_count: 0 }];
const DELETE_NON_USED = 'Delete all clips that are not groups, in groups, marked as never auto delete, has a shortcut key or marked as sticky.\n\nThis cannot be undone.';

/** The window, open on three clips unless others are given. `program` answers what it asks. */
async function open({ isMac = false, keys = {}, clips = [clip(1), clip(2), clip(3)], groups = GROUPS, searches = [], program = {}, scripts, ...more } = {}) {
  const calls = [];
  const menus = [];
  const settings = {
    theme: 'light', language: 'en', font_size: 13, lines_per_clip: 2, search_mode: 'wildcard', search_scopes: {}, find_as_you_type: true, prompt_on_delete: false, show_quick_paste_numbers: true, show_thumbnails: true, keep_open_on_blur: false, ui_zoom: 100, hotkey_activate: '',
    network: { friends: [], custom_friends: [] }, scripts: { on_paste: [], on_copy: [] }, quick_paste_keyboard: { keys, double_keystroke_timeout_ms: 350 }, ...more,
  };
  let past = searches;
  const answers = {
    get_settings: () => settings,
    app_info: () => ({ os: isMac ? 'macos' : 'windows', can_paste: true, zoom_supported: false, capture_paused: false, hotkey_problems: [] }),
    text_transforms: () => [],
    list_groups: () => groups,
    list_clips: () => ({ items: typeof clips === 'function' ? clips() : clips, has_more: false, search_error: null }),
    clip_details: ({ id }) => ({ summary: clip(id), text: 'text', files: [], formats: [], image: null, image_text: null, html: null, rtf_text: null }),
    past_searches: () => past,
    remember_search: ({ text }) => { past = [...past.filter((s) => s !== text), text]; return past; },
    forget_searches: () => { past = []; return null; },
    ...program,
  };
  const page = makePage(scripts || ['shortcuts.js', 'compare-hooks.js', 'import_export.js', 'clip_tools.js', 'editor.js', 'editor-tabs.js', 'viewer.js', 'clip-formats.js', 'popup.js'], {
    isMac,
    html: 'index.html',
    invoke: async (command, args) => { calls.push([command, args]); return answers[command] ? answers[command](args) : null; },
    menu: { Menu: { new: async ({ items }) => { menus.push(items); return { popup: async () => {}, close: async () => {} }; } } },
  });
  await tick();
  await tick();
  const $ = page.document.getElementById;
  const p = {
    ...page, menus, settings, answers,
    search: $('search'),
    calls: () => calls.filter(([c]) => !['app_info', 'list_groups', 'clip_details', 'context_menu_opening', 'past_searches'].includes(c)),
    names: () => p.calls().map(([c]) => c),
    asked: (command) => calls.filter(([c]) => c === command).map(([, a]) => a),
    /** What was asked for the list last. */
    listed: () => calls.filter(([c]) => c === 'list_clips').map(([, a]) => a.request).at(-1),
    clear: () => { calls.length = 0; menus.length = 0; },
    header: () => $('group-name').textContent,
    empty: () => ($('empty').hidden ? '' : $('empty').textContent),
    dialog: () => ($('dialog-layer').hidden ? '' : $('dialog-layer').querySelector('h2').textContent),
    layer: () => $('dialog-layer'),
    button: async (label) => { $('dialog-layer').querySelectorAll('button').find((b) => b.textContent === label).click(); await tick(); await tick(); },
    rows: () => page.document.body.querySelectorAll('.clip'),
    selected: () => p.rows().filter((r) => r.classList.contains('selected')).map((r) => Number(r.dataset.index)),
    toast: () => ($('toast') || { textContent: '' }).textContent,
    press: async (...key) => { const event = page.key(...key); await tick(); await tick(); await tick(); return event; },
    type: async (text) => { p.search.value = text; p.search.fire('input'); page.pass(70); await tick(); },
    click: (index, init) => p.rows()[index].fire('click', init || {}),
    /** A menu's labels, with those of its submenus. */
    labels: (items) => items.map((i) => (i.item === 'Separator' ? '-' : i.items ? [i.text, p.labels(i.items)] : i.text)),
    menu: async (...key) => { p.menus.length = 0; await p.press(...key); return p.menus[0]; },
  };
  p.clear();
  return p;
}
const find = (items, text) => items.find((i) => i.text === text);

// ---- searching ----------------------------------------------------------------------------------

test('the list is filtered on the selected clip, with all its lines', async () => {
  const clips = [clip(1), clip(2, { description: 'first line\r\nsecond line' }), clip(3)];
  for (const find_as_you_type of [true, false]) {
    const p = await open({ clips, keys: { filter_on_selected_clip: ['F8'] }, find_as_you_type });
    p.click(1);
    p.clear();
    assert.equal((await p.press('F8')).prevented, true);
    assert.deepEqual([p.listed().query, p.listed().offset], ['first line\r\nsecond line', 0]);
    assert.ok(p.document.activeElement === p.search);
    assert.equal(p.search.selectionStart, p.search.value.length, 'the caret is at its end');
    // It has been searched for: what the box shows of it is not searched for again, and Enter pastes.
    p.search.content = 'first linesecond line';
    p.clear();
    await p.press('Enter');
    assert.deepEqual(p.names().filter((c) => c !== 'remember_search'), ['paste_clips']);
  }
  // Of several it is the first one of the list.
  const p = await open({ clips, keys: { filter_on_selected_clip: ['F8'] } });
  p.click(2);
  p.click(1, { shiftKey: true });
  await p.press('F8');
  assert.equal(p.listed().query, 'first line\r\nsecond line');
});

test('from a search it is one step to where the clip is in the list', async () => {
  const all = Array.from({ length: 250 }, (_, i) => clip(i + 1, i === 180 ? { group_id: 7 } : {}));
  const program = {
    list_clips: ({ request: r }) => {
      const found = r.query ? [all[180], all[3]] : all;
      return { items: found.slice(r.offset, r.offset + r.limit), has_more: r.offset + r.limit < found.length, search_error: null };
    },
    clip_position: ({ id, scope }) => (scope.kind === 'main' ? id - 1 : 0),
  };
  const go = async (p) => { find(await p.menu('F10', 'shift'), 'Go to Entry').action(); for (let i = 0; i < 12; i++) await tick(); };
  const p = await open({ program });
  // As in Ditto there has to be something that is searched for.
  assert.equal(find(await p.menu('F10', 'shift'), 'Go to Entry').enabled, false);
  await p.type('abc');
  assert.notEqual(find(await p.menu('F10', 'shift'), 'Go to Entry').enabled, false);
  p.clear();
  await go(p);
  assert.deepEqual(p.asked('clip_position'), [{ id: 181, scope: { kind: 'main' } }]);
  // It is further down than what is read at first.
  assert.deepEqual([p.search.value, p.listed().query, p.selected(), p.rows().length], ['', '', [180], 250]);
  // One that is in the group that is open is shown there, another one in the list of all.
  for (const [row, scope, at] of [[0, { kind: 'group', id: 7 }, 0], [1, { kind: 'main' }, 3]]) {
    const g = await open({ program });
    (await g.menu('g', 'ctrl')).find((item) => /^Work/.test(item.text)).action();
    await tick();
    await g.type('abc');
    g.click(row);
    g.clear();
    await go(g);
    assert.deepEqual([g.asked('clip_position')[0].scope, g.listed().scope, g.selected()], [scope, scope, [at]]);
  }
  // One that is not in the list is not looked for in it.
  const gone = await open({ program: { ...program, clip_position: () => null } });
  await gone.type('abc');
  await go(gone);
  assert.deepEqual([gone.search.value, gone.selected()], ['', [0]]);
});

test('starred clips are shown until that is turned off', async () => {
  const p = await open({ keys: { show_starred_clips: ['F8'] } });
  await p.type('abc');
  assert.deepEqual([p.listed().starred, p.listed().query], [false, 'abc']);
  await p.press('F8');
  // What has been typed is searched for among them.
  assert.deepEqual([p.listed().starred, p.listed().query, p.header(), p.search.value], [true, 'abc', '[Starred clips]', 'abc']);
  await p.press('F8');
  assert.deepEqual([p.listed().starred, p.listed().query, p.header()], [false, 'abc', 'All clips']);
});

test('what ends a search ends the starred clips, and so does opening a list', async () => {
  for (const [end, query] of [[(p) => p.press('Escape'), ''], [(p) => p.press('F9'), ''], [(p) => p.emit('popup-shown', {}), ''], [(p) => p.press('F7', 'alt'), '']]) {
    for (const text of ['', 'abc']) {
      const p = await open({ keys: { show_starred_clips: ['F8'], cancel_filter: ['F9'], all_clips: ['Alt+F7'] } });
      await p.press('F8');
      if (text) await p.type(text);
      assert.deepEqual([p.listed().starred, p.listed().query], [true, text]);
      p.clear();
      await end(p);
      await tick();
      assert.deepEqual([p.listed().starred, p.header()], [false, 'All clips']);
      assert.ok(!p.names().includes('hide_popup'), 'Esc ends it before it hides the window');
      if (end.toString().includes('Escape') || end.toString().includes('F9')) assert.deepEqual([p.listed().query, p.search.value], [query, '']);
    }
  }
  const p = await open({ keys: { show_starred_clips: ['F8'] } });
  await p.press('F8');
  (await p.menu('g', 'ctrl')).find((item) => /^Work/.test(item.text)).action();
  await tick();
  assert.deepEqual([p.listed().starred, p.listed().scope, p.header()], [false, { kind: 'group', id: 7 }, 'Work']);
});

test('where there are no starred clips that is said', async () => {
  const p = await open({ clips: [], keys: { show_starred_clips: ['F8'] } });
  await p.press('F8');
  assert.equal(p.empty(), 'There are no starred clips');
  await p.type('abc');
  assert.match(p.empty(), /^No clips match “abc”/);
});

test('in the starred clips a clip is marked as in the main list', async () => {
  const p = await open({ clips: [clip(1, { group_id: 7, group_sticky: true }), clip(2, { sticky: true })], keys: { show_starred_clips: ['F8'] } });
  const pins = () => p.rows().map((row) => !!row.querySelector('.sticky'));
  (await p.menu('g', 'ctrl')).find((item) => /^Work/.test(item.text)).action();
  await tick();
  assert.deepEqual(pins(), [true, false]);
  await p.press('F8');
  assert.deepEqual(pins(), [false, true]);
});

test('a search is remembered when it is over', async () => {
  const p = await open();
  const told = () => p.asked('remember_search').map((a) => a.text);
  await p.type('one');
  await p.press('Enter');
  assert.deepEqual(told(), ['one']);
  // Not twice, however often the box is left with it.
  p.document.getElementById('menu-button').focus();
  p.search.focus();
  assert.deepEqual(told(), ['one']);
  await p.type('two');
  p.document.getElementById('menu-button').focus();
  assert.deepEqual(told(), ['one', 'two']);
  await tick();
  p.search.focus();
  await p.type('three');
  await p.press('F3');
  assert.deepEqual(told(), ['one', 'two', 'three']);
  await p.press('F3');
  await p.press('Escape');
  await p.press('Enter');
  assert.deepEqual(told(), ['one', 'two', 'three'], 'nothing is no search');
});

test('the last search is fetched back', async () => {
  for (const [find_as_you_type, isMac] of [[true, false], [false, true]]) {
    const p = await open({ searches: ['one', 'two'], keys: { apply_last_search: ['F8'] }, find_as_you_type, isMac });
    assert.equal((await p.press('F8')).prevented, true);
    assert.deepEqual([p.search.value, p.document.activeElement === p.search, p.search.selectionStart], ['two', true, 3]);
    // As in Ditto it is only looked for at once if that is so while typing.
    assert.deepEqual(p.names(), find_as_you_type ? ['list_clips'] : []);
    if (find_as_you_type) assert.equal(p.listed().query, 'two');
  }
  const p = await open({ keys: { apply_last_search: ['F8'] } });
  assert.equal((await p.press('F8')).prevented, false, 'there is none');
});

test('the past searches are a menu, the last one first', async () => {
  for (const isMac of [false, true]) {
    const p = await open({ searches: ['one', 'two', 'x'.repeat(70)], keys: { apply_last_search: ['F8'] }, isMac });
    const items = await p.menu('ArrowDown', isMac ? 'meta' : 'ctrl');
    assert.deepEqual(p.labels(items), [`${'x'.repeat(59)}…`, 'two', 'one', '-', 'Clear List']);
    assert.deepEqual(items.map((i) => i.accelerator), ['F8', undefined, undefined, undefined, undefined]);
    assert.deepEqual(p.selected(), [0], 'the selection stays where it is');
    find(items, 'two').action();
    await tick();
    assert.deepEqual([p.search.value, p.listed().query, p.asked('remember_search').at(-1)], ['two', 'two', { text: 'two' }]);
    await tick();
    const again = await p.menu('ArrowDown', isMac ? 'meta' : 'ctrl');
    assert.deepEqual(p.labels(again).slice(0, 2), ['two', `${'x'.repeat(59)}…`]);
    find(again, 'Clear List').action();
    await tick();
    assert.deepEqual(p.asked('forget_searches').length, 1);
    // Without one the key is what it was.
    assert.equal(await p.menu('ArrowDown', isMac ? 'meta' : 'ctrl'), undefined);
    assert.deepEqual(p.selected(), [1]);
  }
  // With the mouse it is a button in the search bar.
  const p = await open({ searches: ['one'] });
  p.document.getElementById('past-searches').click();
  await tick();
  assert.deepEqual(p.labels(p.menus[0]), ['one', '-', 'Clear List']);
});

// ---- groups ---------------------------------------------------------------------------------------

test('Backspace leads out of a group when there is nothing to delete', async () => {
  const p = await open({ keys: { back_group: ['F8'] } });
  const back = p.document.getElementById('back-button');
  const here = () => [p.listed() && p.listed().scope, p.header(), back.hidden];
  assert.equal(back.hidden, true);
  assert.equal((await p.press('Backspace')).prevented, false, 'in no group there is nowhere to go');
  const enter = async (name) => { (await p.menu('g', 'ctrl')).find((item) => item.text && item.text.trim().startsWith(name)).action(); await tick(); };
  await enter('Letters');
  assert.deepEqual(here(), [{ kind: 'group', id: 8 }, 'Letters', false]);
  assert.deepEqual([back.title, back.getAttribute('aria-label')], ['Back Group (F8, Backspace)', 'Back Group']);
  p.search.value = 'x';
  assert.equal((await p.press('Backspace')).prevented, false);
  p.search.value = '';
  // Neither while the key is still held down that has emptied the box, nor with another key.
  for (const mod of ['repeat', 'shift', 'alt']) assert.equal((await p.press('Backspace', mod)).prevented, false, mod);
  assert.equal((await p.press('Backspace')).prevented, true);
  assert.deepEqual(here(), [{ kind: 'group', id: 7 }, 'Work', false]);
  back.click();
  await tick();
  assert.deepEqual(here(), [{ kind: 'main' }, 'All clips', true]);
  // Its own key works with a search in the box, which goes.
  await enter('Work');
  await p.type('abc');
  await p.press('F8');
  assert.deepEqual([...here(), p.listed().query, p.search.value], [{ kind: 'main' }, 'All clips', true, '', '']);
});

test('the last group is left and entered again', async () => {
  const answers = [{ kind: 'group', id: 7 }, { kind: 'main' }, null];
  const p = await open({ keys: { toggle_last_group: ['F8'] }, program: { toggle_last_group: () => answers.shift() } });
  await p.type('abc');
  await p.press('F8');
  assert.deepEqual([p.asked('toggle_last_group').at(-1), p.listed().scope, p.listed().query, p.header()], [{ scope: { kind: 'main' } }, { kind: 'group', id: 7 }, '', 'Work']);
  await p.press('F8');
  assert.deepEqual([p.asked('toggle_last_group').at(-1), p.header()], [{ scope: { kind: 'group', id: 7 } }, 'All clips']);
  p.clear();
  await p.press('F8');
  assert.deepEqual(p.names(), ['toggle_last_group'], 'there is no such group any more');
});

// ---- clips ----------------------------------------------------------------------------------------

test('every clip that is not used is deleted when that was confirmed, whatever the options say', async () => {
  for (const prompt_on_delete of [true, false]) {
    const p = await open({ prompt_on_delete, keys: { delete_all_non_used_clips: ['F8'] }, program: { clear_history: () => 2 } });
    await p.press('F8');
    assert.deepEqual([p.dialog(), p.layer().querySelector('p').textContent], ['Delete All Non Used Clips', DELETE_NON_USED]);
    await p.button('Cancel');
    assert.deepEqual([p.dialog(), p.names()], ['', []]);
    await p.press('F8');
    await p.button('OK');
    assert.deepEqual([p.dialog(), p.names()], ['', ['clear_history']]);
  }
});

test('the files of the selected clips are imported, and what could not be is said', async () => {
  let problems = [];
  const p = await open({ keys: { import_file_contents: ['F8'] }, program: { import_file_contents: () => problems } });
  p.click(0);
  p.click(2, { shiftKey: true });
  await p.press('F8');
  assert.deepEqual([p.asked('import_file_contents'), p.toast()], [[{ ids: [1, 2, 3] }], '']);
  problems = ['No CF_HDROP formats to convert', 'File is too large: /tmp/a, Size: 70.0 MB, Max Size: 61.0 MB'];
  await p.press('F8');
  assert.equal(p.toast(), problems.join('\n'));
  const none = await open({ clips: [], keys: { import_file_contents: ['F8'] } });
  assert.equal((await none.press('F8')).prevented, false);
});

test('files that are kept in the history are listed as files', async () => {
  const kept = clip(1, { kind: 'files', formats: ['Ditto File Data', 'files'], description: 'File Contents - /tmp/a.txt\n/home/b.png\n' });
  const p = await open({ clips: [kept, clip(2, { ...kept, id: 2, description: 'my files' }), clip(3, { kind: 'files', formats: ['files'], description: '/tmp/c.txt' })] });
  const lines = p.rows().map((row) => row.querySelectorAll('.name').map((name) => name.textContent));
  assert.deepEqual(lines, [['a.txt', 'b.png'], ['my files'], ['c.txt']]);
  assert.deepEqual(p.rows().map((row) => row.querySelectorAll('.more').map((more) => more.textContent)), [['File Contents'], [], []]);
  for (const other of [null, undefined, {}, clip(1), clip(1, { formats: ['Ditto File Data'] })]) assert.equal(p.Ditto.clipTools.fileContents(other), null);
});

test('the name of dragged files is asked for', async () => {
  for (const end of ['button', 'Enter']) {
    const p = await open();
    await p.press('F4');
    assert.equal(p.dialog(), 'Set Drag File Name');
    const name = p.layer().querySelector('input');
    name.value = 'report';
    if (end === 'button') await p.button('OK');
    else { p.pass(1); await p.press('Enter'); }
    assert.deepEqual([p.dialog(), p.calls()], ['', [['set_drag_file_name', { name: 'report' }]]]);
  }
  const p = await open();
  await p.press('F4');
  await p.button('Cancel');
  assert.deepEqual([p.dialog(), p.names()], ['', []]);
});

test('the window of the clip data is opened', async () => {
  const p = await open({ keys: { delete_clip_data: ['F8'] } });
  await p.press('F8');
  assert.deepEqual(p.calls(), [['clip_data_open', undefined]].map(([c]) => [c, {}]));
});

test('the properties of a clip can be asked for from elsewhere', async () => {
  const p = await open();
  p.emit('popup-shown', {});
  p.emit('show-clip-properties', 3);
  for (let i = 0; i < 6; i += 1) await tick();
  assert.equal(p.dialog(), 'Clip Properties');
  assert.equal(p.layer().querySelector('input').value, 'clip 3');
});

// ---- dragging -------------------------------------------------------------------------------------

/** Press the button on a row and move the pointer, step by step. */
function dragRow(p, index, moves, init = {}) {
  p.rows()[index].fire('mousedown', { button: 0, buttons: 1, clientX: 50, clientY: 60, ...init });
  for (const [x, y, more] of moves) p.rows()[index].fire('mousemove', { buttons: 1, clientX: 50 + x, clientY: 60 + y, ...more });
}

test('a clip is dragged once the pointer has moved', async () => {
  const p = await open();
  dragRow(p, 0, [[4, 4]]);
  assert.deepEqual(p.names(), []);
  dragRow(p, 0, [[2, 0], [5, 0], [40, 0]]);
  assert.deepEqual(p.calls(), [['drag_clips', { ids: [1], files_only: false, from_group: false }]]);
  // One that was not selected is selected first.
  p.clear();
  dragRow(p, 2, [[0, -6]]);
  assert.deepEqual([p.calls(), p.selected()], [[['drag_clips', { ids: [3], files_only: false, from_group: false }]], [2]]);
  // Of several that are, all of them.
  p.click(1, { shiftKey: true });
  p.clear();
  dragRow(p, 1, [[0, 9]]);
  assert.deepEqual([p.calls()[0][1].ids, p.selected()], [[2, 3], [1, 2]]);
  // Once the button is up it is none.
  p.clear();
  p.rows()[1].fire('mousedown', { button: 0, buttons: 1, clientX: 0, clientY: 0 });
  p.rows()[1].fire('mouseup', { button: 0 });
  p.rows()[1].fire('mousemove', { buttons: 0, clientX: 50, clientY: 50 });
  dragRow(p, 1, [[30, 0, { buttons: 0 }], [40, 0]]);
  // Nor with another button.
  dragRow(p, 1, [[30, 0]], { button: 2 });
  assert.deepEqual(p.names(), []);
});

test('with Ctrl, or ⌘, only files are dragged', async () => {
  for (const isMac of [false, true]) {
    const p = await open({ isMac });
    const mod = isMac ? { metaKey: true } : { ctrlKey: true };
    dragRow(p, 0, [[9, 0]], mod);
    assert.deepEqual(p.calls(), [['drag_clips', { ids: [1], files_only: true, from_group: false }]]);
    // One that was not selected comes to those that are, as with a click.
    dragRow(p, 2, [[9, 0]], mod);
    assert.deepEqual([p.calls().at(-1)[1].ids, p.selected()], [[1, 3], [0, 2]]);
    // With Shift those up to it.
    p.click(0);
    dragRow(p, 2, [[9, 0]], { shiftKey: true });
    assert.deepEqual([p.calls().at(-1)[1], p.selected()], [{ ids: [1, 2, 3], files_only: false, from_group: false }, [0, 1, 2]]);
  }
  // On a Mac Ctrl and the button open the menu.
  const p = await open({ isMac: true });
  dragRow(p, 0, [[9, 0]], { ctrlKey: true });
  assert.deepEqual(p.names(), []);
});

test('it is known whether a clip was dragged out of a group, and a group is not dragged', async () => {
  const p = await open({ program: { list_clips: () => ({ items: [clip(1)], groups: [GROUPS[0]], has_more: false, search_error: null }) } });
  (await p.menu('g', 'ctrl')).find((item) => /^Work/.test(item.text)).action();
  await tick();
  p.clear();
  dragRow(p, 0, [[9, 0]]);
  assert.deepEqual(p.calls(), [['drag_clips', { ids: [1], files_only: false, from_group: true }]]);
  dragRow(p, 1, [[9, 0]]);
  assert.equal(p.calls().length, 1);
});

test('what cannot be dragged is said, and what is dragged is not dropped in the window', async () => {
  let refuse = true;
  const p = await open({ program: { drag_clips: () => { if (refuse) throw 'There is nothing in the selected clips that can be dragged.'; return null; } } });
  const over = () => { const transfer = {}; const event = p.rows()[0].fire('dragover', { dataTransfer: transfer }); return [event.prevented, transfer.dropEffect]; };
  dragRow(p, 0, [[9, 0]]);
  await tick();
  assert.equal(p.toast(), 'There is nothing in the selected clips that can be dragged.');
  assert.deepEqual(over(), [false, undefined]);
  refuse = false;
  dragRow(p, 0, [[9, 0]]);
  assert.deepEqual(over(), [true, 'none']);
  await p.emit('clips-drag-ended', null);
  assert.deepEqual(over(), [false, undefined]);
});

// ---- menus ----------------------------------------------------------------------------------------

test('the entries are in the menus Ditto has them in', async () => {
  const p = await open({ keys: { show_system_context_menu: ['F9'], filter_on_selected_clip: ['F8'] } });
  const items = await p.menu('F10', 'shift');
  const labels = p.labels(items);
  const at = labels.findIndex((l) => Array.isArray(l) && l[0] === 'Compare');
  assert.deepEqual(labels.slice(at + 1, at + 3), ['Filter On Selected Clip', 'Show Starred Clips']);
  assert.deepEqual([find(items, 'Filter On Selected Clip').accelerator, find(items, 'Show Starred Clips').checked], ['F8', false]);
  assert.equal(labels.find((l) => l[0] === 'Groups')[1].at(-1), 'Toggle Last Group Toggle');
  assert.deepEqual(labels.find((l) => l[0] === 'Import/Export')[1], ['Import Clip(s)', 'Export Clip(s)', 'Import File Contents From CF_HDROP', '-', 'Set Drag File Name']);
  assert.equal(find(find(items, 'Import/Export').items, 'Set Drag File Name').accelerator, 'F4');
  find(items, 'Show Starred Clips').action();
  await tick();
  assert.equal(p.header(), '[Starred clips]');
  assert.equal(find(await p.menu('F10', 'shift'), 'Show Starred Clips').checked, true);

  const system = await p.menu('F9');
  const names = p.labels(system);
  const options = names.findIndex((l) => l[0] === 'Quick Options');
  assert.deepEqual(names.slice(options + 1, options + 7), ['-', 'Delete Clip Data', '-', 'Delete All Non Used Clips', '-', 'Import Ditto Database…']);
  const search = find(system, 'Search Options').items;
  const starred = search.findIndex((i) => i.text === 'Show Starred Clips');
  assert.deepEqual([search[starred - 1].text, search[starred].checked, search[starred + 1].item], ['Search Quick Paste', true, 'Separator']);
  find(system, 'Delete All Non Used Clips').action();
  assert.equal(p.dialog(), 'Delete All Non Used Clips');
});

test('the menus ask for commands that exist', () => {
  const win = makePage(['shortcuts.js']).Ditto.shortcuts;
  const known = new Set(win.commands({}).map((c) => c.id));
  const asked = [...read('ui/clip_tools.js').matchAll(/(?:menuKeys\(|titleWithKeys\(|item\(t\('[^']+'\), )'([a-z_]+)'/g)].map((m) => m[1]);
  assert.ok(asked.length >= 9, asked.join());
  for (const id of asked) assert.ok(known.has(id), id);
});

test('the commands are where Ditto has them, with its keys', () => {
  const S = makePage(['shortcuts.js']).Ditto.shortcuts;
  const all = S.commands({});
  const order = all.map((c) => c.id);
  for (const [id, before] of [['back_group', 'cancel_filter'], ['filter_on_selected_clip', 'move_clip_top'], ['toggle_last_group', 'show_clip_was_pasted'], ['delete_clip_data', 'global_hotkeys'], ['import_file_contents', 'prompt_send_to_friend'], ['apply_last_search', 'toggle_description_word_wrap'], ['delete_all_non_used_clips', 'refresh_list'], ['set_drag_file_name', 'show_system_context_menu']]) assert.equal(order[order.indexOf(id) - 1], before, id);
  assert.equal(order.at(-1), 'show_starred_clips');
  const keys = Object.fromEntries(all.map((c) => [c.id, S.keysOf({}, c)]));
  assert.deepEqual(keys.set_drag_file_name, ['F4']);
  for (const id of ['back_group', 'filter_on_selected_clip', 'toggle_last_group', 'delete_clip_data', 'import_file_contents', 'apply_last_search', 'delete_all_non_used_clips', 'show_starred_clips']) assert.deepEqual(keys[id], [], id);
});

test('the window works without it', async () => {
  const keys = { filter_on_selected_clip: ['F8'], show_starred_clips: ['F9'], apply_last_search: ['F1'], set_drag_file_name: ['F4'], delete_all_non_used_clips: ['Alt+F5'], import_file_contents: ['Alt+F6'] };
  const p = await open({ keys, scripts: ['shortcuts.js', 'import_export.js', 'editor.js', 'editor-tabs.js', 'viewer.js', 'clip-formats.js', 'popup.js'] });
  for (const key of [['F8'], ['F9'], ['F1'], ['F4'], ['F5', 'alt'], ['F6', 'alt'], ['Backspace']]) assert.equal((await p.press(...key)).prevented, false, key.join());
  await p.press('ArrowDown', 'ctrl');
  assert.deepEqual([p.names(), p.selected()], [[], [1]]);
  assert.deepEqual(p.labels(await p.menu('F10', 'shift')).find((l) => l[0] === 'Import/Export')[1], ['Import Clip(s)', 'Export Clip(s)']);
});

test('the page loads it before the script that uses it, and the demo answers its commands', () => {
  const page = read('ui/index.html');
  assert.ok(page.indexOf('src="import_export.js"') < page.indexOf('src="clip_tools.js"') && page.indexOf('src="clip_tools.js"') < page.indexOf('src="popup.js"'));
  assert.ok(page.includes('href="clip_tools.css"'));
  const demo = read('site/demo/mock.js');
  for (const [, command] of read('ui/clip_tools.js').matchAll(/(?:invoke|call)\('([a-z_]+)'/g)) assert.ok(demo.includes(` ${command}: `), command);
});
