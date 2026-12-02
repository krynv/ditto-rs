// Tests of the keyboard of the quick-paste window: ui/popup.js on a stand-in page and a stand-in
// program, with keys pressed on it:
//   node --test "tests/ui/*.test.mjs"
// What a key means is tested in shortcuts.test.mjs; here it is what the window does then.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { makePage } from './fake-page.mjs';

const clip = (id, more = {}) => ({ id, kind: 'text', description: `clip ${id}`, formats: ['text'], created_at: 1, size_bytes: 1, group_id: null, sticky: false, group_sticky: false, never_auto_delete: false, hotkey: null, quick_paste_text: null, source_app: null, has_thumbnail: false, ...more });
const tick = () => new Promise((done) => setImmediate(done));

/** The window, open on five clips unless others are given. `keys` are the shortcuts that were assigned. */
async function open({ keys = {}, isMac = false, ms = 350, clips = [clip(1), clip(2), clip(3, { kind: 'image' }), clip(4), clip(5)], groups = [], ...more } = {}) {
  const calls = [];
  const menus = [];
  const settings = {
    theme: 'light', language: 'en', font_size: 13, lines_per_clip: 2, search_mode: 'wildcard', search_scopes: {}, find_as_you_type: true, prompt_on_delete: true, show_quick_paste_numbers: true, show_thumbnails: true, keep_open_on_blur: false, ui_zoom: 100, hotkey_activate: '',
    network: { friends: [{ address: 'pc1' }], custom_friends: [] }, scripts: { on_paste: [{ active: true, name: 'Trim', guid: 'g-1' }], on_copy: [] },
    quick_paste_keyboard: { keys, double_keystroke_timeout_ms: ms }, ...more,
  };
  const program = {
    get_settings: () => settings,
    app_info: () => ({ os: isMac ? 'macos' : 'windows', can_paste: true, zoom_supported: true, capture_paused: false, hotkey_problems: [] }),
    text_transforms: () => [{ id: 'upper_case', label: 'UPPER CASE' }],
    list_groups: () => groups,
    update_clip_properties: () => [],
    list_clips: () => ({ items: clips, has_more: false, search_error: null }),
    clip_to_edit: () => ({ text: 'text', html: null }),
    new_clip: () => 9,
    clip_details: ({ id }) => ({ summary: clips.find((c) => c.id === id), text: 'text', files: [], formats: [], image: null, image_text: null, html: null, rtf_text: null }),
    save_settings: ({ settings: next }) => ({ settings: next, warnings: [] }),
    toggle_keep_open: () => true,
    set_ui_zoom: ({ percent }) => ({ ...settings, ui_zoom: percent }),
    set_capture_paused: ({ paused }) => paused,
  };
  const page = makePage(['shortcuts.js', 'qr.js', 'copy_buffers.js', 'compare-hooks.js', 'friends.js', 'scripts.js', 'editor.js', 'editor-tabs.js', 'viewer.js', 'clip-formats.js', 'popup.js'], {
    isMac,
    html: 'index.html',
    invoke: async (command, args) => { calls.push([command, args]); return program[command] ? program[command](args) : null; },
    menu: { Menu: { new: async ({ items }) => { menus.push(items); return { popup: async () => {}, close: async () => {} }; } } },
  });
  await tick();
  await tick();
  const p = {
    ...page, menus, settings,
    search: page.document.getElementById('search'),
    calls: () => calls.filter(([c]) => !['app_info', 'list_groups', 'clip_details', 'context_menu_opening', 'system_fonts'].includes(c)),
    names: () => p.calls().map(([c]) => c),
    clear: () => { calls.length = 0; menus.length = 0; },
    dialog: () => (page.document.getElementById('dialog-layer').hidden ? '' : page.document.getElementById('dialog-layer').querySelector('h2').textContent),
    preview: () => !page.document.getElementById('preview').hidden,
    selected: () => page.document.body.querySelectorAll('.clip.selected').map((r) => Number(r.dataset.index)),
    cursor: () => Number(page.document.body.querySelector('.clip.cursor').dataset.index),
    toast: () => (page.document.getElementById('toast') || { textContent: '' }).textContent,
    press: async (...key) => { const event = page.key(...key); await tick(); await tick(); return event; },
    pass: (ms) => { page.pass(ms); return tick(); },
    click: (index, init) => page.document.body.querySelectorAll('.clip')[index].fire('click', init || {}),
  };
  p.main = isMac ? 'meta' : 'ctrl';
  p.clear();
  return p;
}
const pasted = (p) => p.calls().filter(([c]) => c === 'paste_clips').map(([, { request }]) => request);

test('the window opens with the keyboard in the search box', async () => {
  const p = await open();
  assert.equal(p.document.activeElement, p.search);
  assert.equal(p.cursor(), 0);
});

test('the keys from before there was a choice do what they did', async () => {
  for (const isMac of [false, true]) {
    const after = async (check, ...keys) => {
      const p = await open({ isMac });
      let event;
      for (const key of keys) event = await p.press(...key.map((k) => (k === 'main' ? p.main : k)));
      assert.equal(event.prevented, true, `${keys}: the browser does nothing of its own`);
      check(p);
    };
    await after((p) => assert.deepEqual(pasted(p).map((r) => [r.ids, r.plain_text]), [[[1], false]]), ['Enter']);
    await after((p) => assert.deepEqual(pasted(p).map((r) => r.plain_text), [true]), ['Enter', 'shift']);
    await after((p) => assert.equal(p.dialog(), 'Clip Properties'), ['Enter', 'alt']);
    await after((p) => assert.deepEqual(pasted(p).map((r) => [r.ids, r.plain_text]), [[[2], false]]), ['2', 'main']);
    await after((p) => assert.deepEqual(pasted(p).map((r) => [r.ids, r.plain_text]), [[[2], true]]), ['2', 'main', 'shift']);
    await after((p) => assert.deepEqual(pasted(p).map((r) => r.ids), [[4]]), ['4', 'ctrl']);
    await after((p) => assert.deepEqual(pasted(p), []), ['9', 'main']); // there is no ninth clip
    await after((p) => assert.equal(p.dialog(), 'Edit Clip'), ['e', 'main']);
    await after((p) => assert.equal(p.dialog(), 'Edit Clip'), ['F2']);
    await after((p) => assert.equal(p.dialog(), 'New Clip'), ['n', 'main']);
    await after((p) => assert.equal(p.dialog(), 'New Group'), ['F7', 'main']);
    await after((p) => assert.equal(p.dialog(), 'New Group Selection'), ['F7']);
    await after((p) => assert.equal(p.preview(), true), ['F3']);
    await after((p) => assert.equal(p.preview(), false), ['F3'], ['F3']);
    await after((p) => assert.equal(p.preview(), true), ['F3', 'shift']);
    await after((p) => assert.deepEqual(p.names(), ['list_clips']), ['F5']);
    await after((p) => assert.equal(p.menus[0][0].text, 'All clips'), ['g', 'main']);
    await after((p) => assert.equal(p.menus[0][0].text, 'Paste'), ['F10', 'shift']);
    await after((p) => assert.equal(p.menus[0][0].text, 'Paste'), ['ContextMenu']);
    await after((p) => assert.deepEqual(p.selected(), [0, 1, 2, 3, 4]), ['a', 'main']);
    await after((p) => assert.deepEqual(p.calls().map(([c, a]) => [c, a.plain_text]), [['copy_clips', false]]), ['c', 'main']);
    await after((p) => assert.deepEqual(p.calls().map(([c, a]) => [c, a.plain_text]), [['copy_clips', true]]), ['C', 'main', 'shift']);
    await after((p) => assert.deepEqual(p.names(), ['open_settings']), [',', 'main']);
    await after((p) => assert.deepEqual(p.names(), ['toggle_keep_open']), [' ', 'ctrl']);
    await after((p) => assert.equal(p.dialog(), 'Delete selected clips?'), ['Delete']);
    await after((p) => assert.equal(p.dialog(), 'Delete selected clips?'), ['Delete', 'shift']);
    await after((p) => assert.equal(p.dialog(), 'Delete selected clips?'), ['Backspace', 'main']);
    await after((p) => assert.equal(p.toast(), 'Select two clips to compare them'), ['F2', 'main']);
    await after((p) => assert.deepEqual(p.calls().at(-1), ['compare_clips', { left_id: 1, right_id: 2 }]), ['ArrowDown', 'shift'], ['F2', 'main']);
    await after((p) => assert.deepEqual([p.cursor(), p.selected()], [1, [1]]), ['ArrowDown']);
    await after((p) => assert.deepEqual([p.cursor(), p.selected()], [1, [0, 1]]), ['ArrowDown', 'shift']);
    await after((p) => assert.equal(p.cursor(), 4), ['End']);
    await after((p) => assert.equal(p.cursor(), 4), ['PageDown']);
    await after((p) => assert.equal(p.cursor(), 0), ['End'], ['Home']);
    await after((p) => assert.deepEqual(p.names(), ['hide_popup']), ['Escape']);
    await after((p) => assert.deepEqual([p.preview(), p.names()], [false, []]), ['F3'], ['Escape']);
    await after((p) => assert.deepEqual(p.calls(), [['set_ui_zoom', { percent: 110 }]]), ['=', 'main']);
  }
});

test('what is typed goes to the search box', async () => {
  const p = await open();
  p.document.getElementById('mode-button').focus();
  for (const key of ['x', 'X', '5', ' ', 'ö', 'я']) {
    p.document.getElementById('mode-button').focus();
    const event = await p.press(key, ...(key === 'X' ? ['shift'] : []));
    assert.equal(event.prevented, false, key);
    assert.equal(p.document.activeElement, p.search, key);
  }
  assert.deepEqual(p.names(), []);
});

test('in the search box the keys of a text are for the text', async () => {
  for (const isMac of [false, true]) {
    const p = await open({ isMac });
    p.search.value = 'the';
    // At the end of the text Del deletes clips, anywhere else a character.
    p.search.setSelectionRange(1, 1);
    for (const key of [['Delete'], ['Backspace', p.main], ['a', p.main], ['Home'], ['End'], ['ArrowLeft'], ['v', p.main], ['x', p.main], ['z', p.main]]) assert.equal((await p.press(...key)).prevented, false, key.join('+'));
    p.search.setSelectionRange(0, 3);
    for (const key of [['c', p.main], ['C', p.main, 'shift']]) assert.equal((await p.press(...key)).prevented, false, key.join('+'));
    assert.deepEqual([p.names(), p.dialog(), p.selected()], [[], '', [0]]);
    // With the caret somewhere else they are the window's.
    p.document.getElementById('mode-button').focus();
    await p.press('c', p.main);
    assert.deepEqual(p.names(), ['copy_clips']);
    await p.press('a', p.main);
    assert.equal(p.selected().length, 5);
    p.search.focus();
    await p.press('Escape');
    assert.equal(p.search.value, '', 'Esc clears the text first');
    p.search.value = 'the';
    await p.press('Delete', 'shift');
    assert.equal(p.dialog(), 'Delete selected clips?', 'Shift+Del has always been for the clips');
  }
});

test('Ctrl+C copies text that is selected in the preview, whatever it is assigned to', async () => {
  for (const keys of [{}, { copy_selection: [], new_clip: ['Mod+C'] }]) {
    const p = await open({ keys });
    await p.press('F3');
    p.clear();
    p.search.page.selection = { isCollapsed: false, anchorNode: p.document.getElementById('preview-body'), toString: () => 'picked' };
    assert.equal((await p.press('c', 'ctrl')).prevented, true);
    assert.deepEqual(p.commands, ['copy']);
    assert.deepEqual([p.names(), p.dialog()], [[], '']);
  }
});

test('assigned keys do what they were assigned to, and their old ones nothing', async () => {
  const p = await open({ keys: { edit_clip: ['F8'], new_clip: ['Alt+N', 'Mod+Shift+N'], view_groups: [], toggle_show_persistent: ['F9'], paste_upper_case: ['Mod+U'], 'paste_script:g-1': ['Mod+T'], send_to_friend_1: ['F11'], paste_selected: ['F12'], close_window: ['F6'], force_close_window: ['F4'], set_drag_file_name: [] } });
  for (const key of [['e', 'ctrl'], ['F2'], ['n', 'ctrl'], [' ', 'ctrl']]) {
    const event = await p.press(...key);
    assert.deepEqual([event.prevented, p.names(), p.dialog(), p.menus.length], [false, [], '', 0], key.join('+'));
  }
  for (const [key, title] of [[['F8'], 'Edit Clip'], [['n', 'alt'], 'New Clip'], [['N', 'ctrl', 'shift'], 'New Clip']]) {
    await p.press(...key);
    assert.equal(p.dialog(), title);
    await p.pass(1); // the dialog takes the keyboard
    await p.press('Escape');
    assert.equal(p.dialog(), '');
  }
  p.clear();
  await p.press('u', 'ctrl');
  await p.press('t', 'ctrl');
  await p.press('F12');
  assert.deepEqual(pasted(p).map((r) => [r.transform, r.script, r.plain_text]), [['upper_case', null, false], [null, 'g-1', false], [null, null, false]]);
  p.clear();
  await p.press('F11');
  assert.deepEqual(p.calls(), [['network_send', { ids: [1], to: 'pc1', description: '', remember: false }]]);
  await p.press('F9');
  // Close Window goes step by step like Esc, Force Close Window does not.
  p.clear();
  await p.press('F3');
  await p.press('F6');
  assert.deepEqual([p.preview(), p.names()], [false, []]);
  await p.press('F3');
  await p.press('F4');
  assert.deepEqual([p.preview(), p.names()], [true, ['hide_popup']]);
});

test('a key that was taken away from its command does not become the browser\'s', async () => {
  const p = await open({ keys: { refresh_list: [], view_full_description: ['F8'], new_group_selection: [], go_to_search: [], view_groups: [] } });
  for (const key of [['F5'], ['F3'], ['F3', 'shift'], ['F7'], ['f', 'ctrl'], ['g', 'ctrl']]) {
    const event = await p.press(...key);
    assert.deepEqual([event.prevented, p.names(), p.dialog(), p.menus.length, p.preview()], [true, [], '', 0, false], key.join('+'));
  }
});

test('with Shift or Alt Enter is nobody\'s key when its commands have others', async () => {
  const p = await open({ keys: { paste_selected_plain_text: ['F8'], clip_properties: [] } });
  for (const mods of [['shift'], ['alt'], ['shift', 'ctrl']]) assert.equal((await p.press('Enter', ...mods)).prevented, false);
  assert.deepEqual([pasted(p), p.dialog()], [[], '']);
  await p.press('Enter');
  await p.press('Enter', 'ctrl');
  assert.equal(pasted(p).length, 2);
});

test('without "Find as you type" Enter looks first and pastes then', async () => {
  for (const [key, plain] of [[['Enter'], false], [['Enter', 'shift'], true]]) {
    const p = await open({ find_as_you_type: false, keys: { paste_selected: ['F8'], paste_selected_plain_text: ['Shift+Enter', 'F9'] } });
    p.search.value = 'the';
    await p.press(...key);
    assert.deepEqual(p.names(), ['list_clips']);
    await p.press(...key);
    assert.deepEqual(pasted(p).map((r) => r.plain_text), [plain]);
    // Other keys of the same commands paste: there is nothing to enter.
    p.search.value = 'then';
    await p.press('F8');
    await p.press('F9');
    assert.deepEqual(pasted(p).map((r) => r.plain_text), [plain, false, true]);
  }
});

test('Shift+Del is nobody\'s key when it is taken away, and Del still is what it was', async () => {
  const p = await open({ keys: { delete_selected: [] } });
  for (const key of [['Delete', 'shift'], ['Backspace', 'ctrl']]) assert.equal((await p.press(...key)).prevented, false, key.join('+'));
  assert.equal(p.dialog(), '');
  await p.press('Delete');
  assert.equal(p.dialog(), 'Delete selected clips?');
});

test('commands for several clips go through them as Ditto does', async () => {
  const keys = { move_clip_up: ['F1'], move_clip_down: ['F4'], move_clip_top: ['F6'], move_clip_last: ['F8'], make_top_sticky: ['F9'], make_last_sticky: ['F11'], remove_sticky: ['F12'], replace_top_sticky_clip: ['Alt+F1'], set_drag_file_name: [] };
  const p = await open({ keys });
  p.click(1);
  p.click(2, { shiftKey: true });
  for (const [key, command, expected] of [
    [['F1'], 'move_clip', [[2, 'up'], [3, 'up']]], [['F4'], 'move_clip', [[3, 'down'], [2, 'down']]], [['F6'], 'move_clip', [[2, 'top'], [3, 'top']]], [['F8'], 'move_clip', [[2, 'last'], [3, 'last']]],
    [['F9'], 'set_sticky', [[3, 'top'], [2, 'top']]], [['F11'], 'set_sticky', [[3, 'last'], [2, 'last']]], [['F12'], 'set_sticky', [[3, 'remove'], [2, 'remove']]], [['F1', 'alt'], 'set_sticky', [[3, 'replace_top'], [2, 'top']]],
  ]) {
    p.clear();
    await p.press(...key);
    await tick();
    assert.deepEqual(p.calls().map(([c, a]) => [c, a.id, a.op, a.scope.kind]), expected.map(([id, op]) => [command, id, op, 'main']));
  }
});

test('commands Ditto has in its menus only', async () => {
  const ids = ['all_clips', 'remove_from_group', 'rename_group', 'delete_group', 'never_auto_delete', 'auto_delete', 'remove_hot_key', 'remove_quick_paste', 'search_description', 'search_full_text', 'search_quick_paste', 'contains_text_search', 'regular_expression_search', 'wildcard_search', 'show_thumbnails', 'import_ditto_database', 'exit'];
  const keys = Object.fromEntries(ids.map((id, i) => [id, [`Alt+Shift+F${i + 1}`]]));
  const clips = [clip(1, { hotkey: 'F9', quick_paste_text: 'one' }), clip(2, { never_auto_delete: true, group_id: 7 }), clip(3)];
  const p = await open({ keys, clips, groups: [{ id: 7, name: 'Work', parent_id: null, clip_count: 1 }] });
  const press = async (id) => { p.clear(); const event = await p.press(`F${ids.indexOf(id) + 1}`, 'alt', 'shift'); await tick(); return event; };
  /** What was changed of which clip. */
  const properties = () => p.calls().filter(([c]) => c === 'update_clip_properties').map(([, a]) => [a.id, a.properties.never_auto_delete, a.properties.hotkey, a.properties.quick_paste_text]);
  const settings = () => p.calls().filter(([c]) => c === 'save_settings').map(([, a]) => a.settings);

  p.click(0);
  p.click(2, { shiftKey: true });
  // Only the clips that do not have it yet, and nothing else about them.
  await press('never_auto_delete');
  assert.deepEqual(properties(), [[1, true, 'F9', 'one'], [3, true, null, null]]);
  await press('auto_delete');
  assert.deepEqual(properties(), [[2, false, null, null]]);
  await press('remove_hot_key');
  assert.deepEqual(properties(), [[1, false, null, 'one']]);
  await press('remove_quick_paste');
  assert.deepEqual(properties(), [[1, false, 'F9', null]]);
  await press('remove_from_group');
  assert.deepEqual(p.calls(), [['move_to_group', { ids: [1, 2, 3], group_id: null }]]);
  p.click(0);
  assert.equal((await press('remove_from_group')).prevented, false, 'it is in no group');
  assert.deepEqual(p.calls(), []);

  for (const [id, name] of [['search_description', 'description'], ['search_full_text', 'full_text'], ['search_quick_paste', 'quick_paste']]) {
    await press(id);
    assert.deepEqual(settings().map((s) => s.search_scopes[name]), [true], id);
  }
  for (const [id, mode] of [['contains_text_search', 'contains'], ['regular_expression_search', 'regex'], ['wildcard_search', 'wildcard']]) {
    await press(id);
    assert.deepEqual([settings().map((s) => s.search_mode), p.names().includes('list_clips')], [[mode], true], id);
  }
  await press('show_thumbnails');
  assert.deepEqual(settings().map((s) => s.show_thumbnails), [false]);
  await press('import_ditto_database');
  assert.deepEqual(p.names(), ['import_ditto_database']);
  await press('exit');
  assert.deepEqual(p.names(), ['quit']);

  // Outside a group there is none to rename or delete.
  await press('rename_group');
  await press('delete_group');
  assert.equal(p.dialog(), '');
  await p.press('g', 'ctrl');
  p.menus[0].find((item) => /^Work/.test(item.text)).action();
  await tick();
  assert.equal(p.document.getElementById('group-name').textContent, 'Work');
  await press('rename_group');
  assert.equal(p.dialog(), 'Rename Group');
  await p.pass(1);
  await p.press('Escape');
  await press('all_clips');
  assert.equal(p.document.getElementById('group-name').textContent, 'All clips');
});

test('the next description is shown while one is shown, and otherwise the key is free', async () => {
  const p = await open({ keys: { next_full_description: ['Alt+F2'], previous_full_description: ['Alt+F1'] } });
  assert.equal((await p.press('F2', 'alt')).prevented, false);
  assert.equal(p.cursor(), 0);
  await p.press('F3');
  await p.press('F2', 'alt');
  await p.press('F2', 'alt');
  await p.press('F1', 'alt');
  assert.deepEqual([p.cursor(), p.preview()], [1, true]);
  await p.press('F3');
  // Of several selected clips it is the next one of those, and round.
  p.click(1);
  p.click(3, { shiftKey: true });
  await p.press('F3');
  const walk = [];
  for (let i = 0; i < 3; i += 1) { await p.press('F2', 'alt'); walk.push(p.cursor()); }
  assert.deepEqual([walk, p.selected()], [[1, 2, 3], [1, 2, 3]]);
});

test('a key that is held down does its command once, unless it is one that repeats', async () => {
  const p = await open({ keys: { move_selection_down: ['Alt+F2'] } });
  for (const key of [['n', 'ctrl'], ['1', 'ctrl'], [' ', 'ctrl'], ['F3'], ['c', 'ctrl']]) assert.equal((await p.press(...key, 'repeat')).prevented, true, 'and the browser does nothing either');
  assert.deepEqual([p.names(), p.dialog(), p.preview()], [[], '', false]);
  await p.press('F2', 'alt', 'repeat');
  await p.press('F2', 'alt', 'repeat');
  await p.press('ArrowDown', 'repeat');
  assert.equal(p.cursor(), 3);
});

test('shortcuts of two keys', async () => {
  const keys = { new_clip: ['Mod+K N'], edit_clip: ['Mod+E', 'Mod+E X'], refresh_list: ['Mod+K Enter'] };
  const fresh = () => open({ keys });
  let p = await fresh();
  assert.equal((await p.press('k', 'ctrl')).prevented, true);
  p.key('Shift');
  assert.equal((await p.press('n')).prevented, true, 'it is not typed');
  assert.equal(p.dialog(), 'New Clip');
  // Too late: the second key is typed.
  p = await fresh();
  await p.press('k', 'ctrl');
  await p.pass(351);
  assert.equal((await p.press('n')).prevented, false);
  assert.equal(p.dialog(), '');
  // A fixed key as the second one.
  p = await fresh();
  await p.press('k', 'ctrl');
  await p.press('Enter');
  assert.deepEqual(p.names(), ['list_clips']);
  // The first key alone, once no second one has come.
  p = await fresh();
  await p.press('e', 'ctrl');
  await p.pass(349);
  assert.equal(p.dialog(), '');
  await p.pass(2);
  assert.equal(p.dialog(), 'Edit Clip');
  // Another key ends the wait and is used up.
  p = await fresh();
  await p.press('e', 'ctrl');
  assert.equal((await p.press('Enter')).prevented, true);
  assert.deepEqual([p.dialog(), pasted(p)], ['Edit Clip', []]);
  // Holding the first key down does not.
  p = await fresh();
  await p.press('e', 'ctrl');
  await p.press('e', 'ctrl', 'repeat');
  await p.pass(351);
  assert.equal(p.dialog(), 'Edit Clip');
});

test('the wait for a second key is called off', async () => {
  const keys = { edit_clip: ['Mod+E', 'Mod+E X'] };
  for (const off of [(p) => p.press('Escape'), (p) => p.windowListeners.filter(([type]) => type === 'blur').forEach(([, handler]) => handler()), (p) => p.emit('popup-shown', {}), (p) => p.emit('settings-changed', p.settings)]) {
    const p = await open({ keys });
    await p.press('e', 'ctrl');
    await off(p);
    p.clear();
    await p.pass(1000);
    assert.equal(p.dialog(), '');
    assert.equal((await p.press('x')).prevented, false, 'the second key alone is nothing');
    assert.deepEqual(p.names(), []);
  }
  const p = await open({ keys });
  await p.press('e', 'ctrl');
  await p.press('Escape');
  assert.deepEqual(p.names(), [], 'Esc only called it off');
  await p.press('Escape');
  assert.deepEqual(p.names(), ['hide_popup']);
});

test('who has given himself time sees what is waited for', async () => {
  let p = await open({ keys: { new_clip: ['Mod+K N'] } });
  await p.press('k', 'ctrl');
  assert.equal(p.toast(), '');
  p = await open({ keys: { new_clip: ['Mod+K N'] }, ms: 2000 });
  await p.press('k', 'ctrl');
  assert.equal(p.toast(), 'Ctrl+K - …');
  await p.pass(1900);
  await p.press('n');
  assert.equal(p.dialog(), 'New Clip');
});

test('while a dialog is open the keys are the dialog\'s', async () => {
  const p = await open({ keys: { refresh_list: ['F8'] } });
  await p.press('n', 'ctrl');
  p.clear();
  for (const key of [['F8'], ['F3'], ['a', 'ctrl'], ['1', 'ctrl'], ['Delete', 'shift'], ['ArrowDown']]) await p.press(...key);
  assert.deepEqual([p.names(), p.preview(), p.cursor(), p.dialog()], [[], false, 0, 'New Clip']);
  // The interface size works there too.
  await p.press('-', 'ctrl');
  assert.deepEqual(p.calls(), [['set_ui_zoom', { percent: 90 }]]);
});

test('menus and tooltips show the assigned keys, and follow when they change', async () => {
  const flat = (items, path = '') => items.flatMap((i) => [[`${path}${i.text}`, i.accelerator], ...(i.items ? flat(i.items, `${path}${i.text} > `) : [])]);
  const titles = (p) => ['group-button', 'pin-button', 'menu-button', 'mode-button', 'preview-close'].map((id) => p.document.getElementById(id).title);
  for (const isMac of [false, true]) {
    const p = await open({ isMac });
    const [main, shown] = isMac ? ['Cmd', '⌘'] : ['Ctrl', 'Ctrl+'];
    await p.press('F10', 'shift');
    let items = new Map(flat(p.menus[0]));
    for (const [text, accelerator] of [['Paste', 'Enter'], ['Edit Clip', `${main}+E`], ['Delete', isMac ? 'Cmd+Backspace' : 'Delete'], ['Special Paste > UPPER CASE', undefined], ['Save To File…', undefined]]) assert.equal(items.get(text), accelerator, text);
    assert.deepEqual(titles(p), [`Groups (${shown}G)`, 'Keep this window open (Ctrl+Space)', 'Menu', 'Search mode (click to change)', 'Close (F3 or Esc)']);

    p.clear();
    await p.emit('settings-changed', { ...p.settings, quick_paste_keyboard: { keys: { edit_clip: ['F8', 'F2'], new_clip: ['Mod+K N'], paste_upper_case: ['Alt+F6'], view_groups: [], toggle_show_persistent: [], show_system_context_menu: ['F9'], view_full_description: ['F4'] }, double_keystroke_timeout_ms: 350 } });
    await p.press('F10', 'shift');
    items = new Map(flat(p.menus[0]));
    assert.equal(items.get('Edit Clip'), 'F8');
    assert.equal(items.get('Special Paste > UPPER CASE'), 'Alt+F6');
    const chord = isMac ? 'New Clip  (⌘K - N)' : 'New Clip\tCtrl+K - N';
    assert.ok(items.has(chord) && items.get(chord) === undefined, [...items.keys()].join());
    assert.deepEqual(titles(p), ['Groups', 'Keep this window open', 'Menu (F9)', 'Search mode (click to change)', 'Close (F4, Esc)']);
  }
});

test('damaged settings, or none from a program that knows nothing of them, leave the keys as they were', async () => {
  for (const quick_paste_keyboard of [undefined, null, 5, 'x', [], {}, { keys: 5 }, { keys: { edit_clip: 'F8', new_clip: ['Enter'] }, double_keystroke_timeout_ms: 'x' }]) {
    const p = await open({ quick_paste_keyboard });
    await p.press('e', 'ctrl');
    assert.equal(p.dialog(), 'Edit Clip', JSON.stringify(quick_paste_keyboard));
  }
});

/** The editor, with what is in it and the buttons that can be pressed in its dialog. */
const editor = (p) => {
  const layer = p.document.getElementById('dialog-layer');
  const row = () => layer.querySelectorAll('.actions').find((a) => !a.hidden);
  return {
    area: () => layer.querySelector('textarea'),
    write: (text) => { layer.querySelector('textarea').value = text; },
    asks: () => (row() && row().querySelector('.question') ? row().querySelector('.question').textContent : ''),
    press: async (label) => { row().querySelectorAll('button').find((b) => b.textContent === label).click(); await tick(); await tick(); },
    bar: (label) => layer.querySelectorAll('button').find((b) => b.getAttribute('aria-label') === label),
    did: () => p.calls().filter(([c]) => ['set_editing', 'update_clip_text', 'update_clip_rich', 'new_clip', 'copy_clips'].includes(c)),
  };
};

/** The keyboard goes to the text once the dialog is there. */
const edit = async (p, ...key) => {
  await p.press(...(key.length ? key : ['F2']));
  await p.pass(0);
};

test('a clip that was not changed in the editor is not saved', async () => {
  const p = await open();
  const e = editor(p);
  await edit(p);
  assert.equal(e.area().value, 'text');
  await p.press('Enter', 'ctrl');
  assert.deepEqual([p.dialog(), e.did()], ['', [['set_editing', { on: true }], ['set_editing', { on: false }]]]);
  p.clear();
  await edit(p);
  e.write('other');
  await p.press('Enter', 'ctrl');
  assert.deepEqual([p.dialog(), e.did()], ['', [['set_editing', { on: true }], ['update_clip_text', { id: 1, text: 'other' }], ['set_editing', { on: false }]]]);
});

test('what was written is not thrown away unasked', async () => {
  for (const leave of [(p) => p.press('Escape'), async (p) => { editor(p).bar('Close Current Tab').click(); await tick(); }]) {
    const p = await open();
    const e = editor(p);
    await edit(p);
    await leave(p);
    assert.equal(p.dialog(), '', 'nothing was written');
    await edit(p);
    e.write('other');
    await leave(p);
    assert.equal(e.asks(), "Do you want to save changes to 'clip 1'");
    await e.press('Cancel');
    assert.deepEqual([p.dialog(), e.asks(), e.area().value, p.document.activeElement], ['Edit Clip', '', 'other', e.area()]);
    await leave(p);
    await p.press('Escape');
    assert.deepEqual([p.dialog(), e.asks()], ['Edit Clip', ''], 'Esc is no answer');
    p.clear();
    await leave(p);
    await e.press('No');
    assert.deepEqual([p.dialog(), e.did()], ['', [['set_editing', { on: false }]]]);
    await edit(p);
    e.write('third');
    await leave(p);
    await e.press('Yes');
    assert.deepEqual([p.dialog(), e.did().slice(-2)], ['', [['update_clip_text', { id: 1, text: 'third' }], ['set_editing', { on: false }]]]);
  }
});

test('what is being edited is still there when the window comes back', async () => {
  const p = await open();
  const e = editor(p);
  await edit(p);
  e.write('half');
  p.search.focus();
  await p.emit('popup-shown', {});
  await tick();
  assert.deepEqual([p.dialog(), e.area().value, p.document.activeElement], ['Edit Clip', 'half', e.area()]);
  // Other dialogs go, as ever.
  await p.press('Escape');
  await e.press('No');
  await p.press('F7');
  assert.equal(p.dialog(), 'New Group Selection');
  await p.emit('popup-shown', {});
  await tick();
  assert.equal(p.dialog(), '');
});

test('Shift+Esc saves, closes and puts the clip on the clipboard', async () => {
  const p = await open();
  const e = editor(p);
  await edit(p);
  e.write('other');
  await p.press('Escape', 'shift');
  assert.deepEqual([p.dialog(), e.did().slice(1, 3)], ['', [['update_clip_text', { id: 1, text: 'other' }], ['copy_clips', { ids: [1], plain_text: false }]]]);
  // Of a clip that was not changed, only the second.
  p.clear();
  await edit(p);
  e.bar('Save, Close and place on clipboard').click();
  await tick();
  await tick();
  assert.deepEqual([p.dialog(), e.did().slice(1, 2)], ['', [['copy_clips', { ids: [1], plain_text: false }]]]);
  p.clear();
  await edit(p, 'n', 'ctrl');
  e.write('a new one');
  await p.press('Escape', 'shift');
  assert.deepEqual(e.did().slice(1), [], 'the properties of a new clip are asked for first');
  await p.press('Enter');
  assert.deepEqual(e.did().slice(1, 3), [['new_clip', { text: 'a new one', html: null, group_id: null }], ['copy_clips', { ids: [9], plain_text: false }]]);
});

test('long lines wrap in the editor until they are told not to', async () => {
  const p = await open({ edit_word_wrap: false });
  const e = editor(p);
  await edit(p);
  const button = () => e.bar('Wrap Text').getAttribute('aria-pressed');
  assert.deepEqual([e.area().wrap, button()], ['off', 'false']);
  await p.press('w', 'ctrl');
  assert.deepEqual([e.area().wrap, button()], ['soft', 'true']);
  e.bar('Wrap Text').click();
  assert.deepEqual([e.area().wrap, button()], ['off', 'false']);
  assert.deepEqual(p.calls().filter(([c]) => c === 'save_settings').map(([, a]) => a.settings.edit_word_wrap), [true, false]);
  // Enter presses a button of the toolbar, and does not save.
  e.bar('Bold').focus();
  await p.press('Enter');
  assert.equal(p.dialog(), 'Edit Clip');
});

test('a clip that has been pasted is marked, unless that is turned off', async () => {
  const marked = (p) => p.document.body.querySelectorAll('.clip').map((r) => r.classList.contains('pasted'));
  const clips = [clip(1, { last_used_at: 1 }), clip(2, { last_used_at: Date.now() }), clip(3, { last_used_at: 1 })];
  const p = await open({ clips, show_pasted_indicator: true, keys: { show_clip_was_pasted: ['Ctrl+I'] } });
  assert.deepEqual(marked(p), [false, true, false]);
  assert.match(p.document.body.querySelectorAll('.clip')[1].title, / - Last used: just now - /);
  assert.doesNotMatch(p.document.body.querySelectorAll('.clip')[0].title, /Last used/);
  await p.press('i', 'ctrl');
  assert.deepEqual(p.calls().filter(([c]) => c === 'save_settings').map(([, a]) => a.settings.show_pasted_indicator), [false]);
  await p.emit('settings-changed', { ...p.settings, show_pasted_indicator: false });
  assert.deepEqual(marked(p), [false, false, false]);
});

test('a problem with a hotkey names it as the options do', async () => {
  const p = await open();
  await p.emit('settings-changed', p.settings);
  assert.equal(p.Ditto.prettyProblem('Open Ditto-RS: could not register Ctrl+Backquote (another program is using it)'), 'Open Ditto-RS: could not register Ctrl+` (another program is using it)');
  assert.equal(p.Ditto.prettyProblem('Position 1: could not register Ctrl+Alt+Digit1, Super+KeyV'), 'Position 1: could not register Ctrl+Alt+1, Win+V');
  assert.equal(p.Ditto.prettyProblem('1 + 1 is 2, and C++ is C++'), '1 + 1 is 2, and C++ is C++');
});

test('what is said about a hotkey goes once it can be had', async () => {
  const p = await open();
  const banner = () => { const b = p.document.getElementById('banner'); return b.hidden ? '' : b.textContent; };
  assert.equal(banner(), '');
  await p.emit('hotkeys-changed', ['Open Ditto-RS: could not register Ctrl+Backquote (another program is using it)']);
  assert.match(banner(), /could not register Ctrl\+` \(another program is using it\)/);
  await p.emit('hotkeys-changed', []);
  assert.equal(banner(), '');
});

test('RTF is drawn in the list when that is turned on, and only RTF', async () => {
  const clips = [clip(1, { formats: ['rtf', 'text'] }), clip(2, { formats: ['html', 'text'] }), clip(3)];
  const waiting = (p) => p.document.body.querySelectorAll('.text').map((t) => t.dataset.formatted || '');
  assert.deepEqual(waiting(await open({ clips, draw_rtf: true })), ['1', '', '']);
  const p = await open({ clips });
  assert.deepEqual(waiting(p), ['', '', ''], 'off, as in Ditto');
  p.document.getElementById('menu-button').click();
  await tick();
  const item = p.menus[0].flatMap((i) => i.items || []).find((i) => i.text === 'Draw RTF Text');
  assert.equal(item.checked, false);
  item.action();
  await tick();
  assert.deepEqual(p.calls().filter(([c]) => c === 'save_settings').map(([, a]) => a.settings.draw_rtf), [true]);
});

test('what is searched for is marked in the rows, and a long text is shown from there', async () => {
  const long = 'one\ntwo\nthree\nfour with Needle in it\nfive';
  const p = await open({ clips: [clip(1, { description: 'a needle, a NEEDLE' }), clip(2, { description: long }), clip(3, { description: 'needle\nsecond' })] });
  const texts = () => p.document.body.querySelectorAll('.text');
  const marks = () => texts().map((node) => node.querySelectorAll('mark').map((m) => m.textContent));
  assert.deepEqual(marks(), [[], [], []], 'nothing is searched for');
  const search = p.document.getElementById('search');
  search.value = 'needle';
  search.fire('input');
  p.pass(80);
  await tick();
  await tick();
  assert.deepEqual(marks(), [['needle', 'NEEDLE'], ['Needle'], ['needle']]);
  // Two lines for each clip: the line before it and the one it is in.
  assert.deepEqual(texts().map((node) => node.textContent), ['a needle, a NEEDLE', '... three\nfour with Needle in it\nfive', 'needle\nsecond']);
});

test('the list opens with the row that the options name', async () => {
  const clips = [clip(1), clip(2), clip(3)];
  const selected = (p) => p.document.body.querySelectorAll('.clip').map((row) => row.classList.contains('selected'));
  assert.deepEqual(selected(await open({ clips, advanced: { selected_index: 1 } })), [false, true, false]);
  assert.deepEqual(selected(await open({ clips, advanced: { selected_index: 9 } })), [false, false, true], 'there are no more');
  assert.deepEqual(selected(await open({ clips })), [true, false, false]);
});

test('while a description is shown N and P go to the next and the previous clip, and otherwise they are typed', async () => {
  const p = await open({ clips: [clip(1), clip(2), clip(3)] });
  const selected = () => p.document.body.querySelectorAll('.clip').map((row) => row.classList.contains('selected'));
  assert.equal((await p.press('n')).prevented, false, 'typed into the search');
  p.document.getElementById('search').value = '';
  await p.press('F3');
  assert.equal((await p.press('n')).prevented, true);
  assert.deepEqual(selected(), [false, true, false]);
  await p.press('p');
  assert.deepEqual(selected(), [true, false, false]);
});
