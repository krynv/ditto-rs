// Tests of ui/hotkey_extras.js and of what the other files do with it: the hot keys of clips and
// groups in the quick-paste window, the keys that work while the hot key's modifiers are held, the
// clicks of the mouse among the shortcuts, and the list of the global hot keys.
//   node --test "tests/ui/*.test.mjs"
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { makePage } from './fake-page.mjs';

const read = (path) => readFileSync(new URL(`../../${path}`, import.meta.url), 'utf8');
const clone = (v) => JSON.parse(JSON.stringify(v));
const clip = (id, more = {}) => ({ id, kind: 'text', description: `clip ${id}`, formats: ['text'], created_at: 1, size_bytes: 1, group_id: null, sticky: false, group_sticky: false, never_auto_delete: false, hotkey: null, quick_paste_text: null, source_app: null, has_thumbnail: false, ...more });
const tick = () => new Promise((done) => setImmediate(done));
const GROUPS = [{ id: 7, name: 'Work', parent_id: null, clip_count: 2 }, { id: 8, name: 'Home', parent_id: null, clip_count: 0 }];

/** The quick-paste window, open on five clips. `hotkeys` are those of clips and groups. */
async function open({ hotkeys = [], keys = {}, mouse = {}, isMac = false, os = isMac ? 'macos' : 'windows', clips = [1, 2, 3, 4, 5].map((id) => clip(id)), found = [], ms = 350, answer = {}, tooltip = false, ...more } = {}) {
  const calls = [];
  const menus = [];
  const settings = {
    theme: 'light', language: 'en', font_size: 13, lines_per_clip: 2, search_mode: 'contains', search_scopes: {}, find_as_you_type: true, prompt_on_delete: true, show_quick_paste_numbers: true, show_thumbnails: true, keep_open_on_blur: false, ui_zoom: 100, hotkey_activate: '',
    network: { friends: [], custom_friends: [] }, scripts: { on_paste: [], on_copy: [] },
    quick_paste_keyboard: { keys, double_keystroke_timeout_ms: ms }, hotkeys_more: { mouse }, ...more,
  };
  const program = {
    get_settings: () => settings,
    app_info: () => ({ os, can_paste: true, zoom_supported: true, capture_paused: false, hotkey_problems: [] }),
    text_transforms: () => [],
    list_groups: () => GROUPS,
    window_hotkeys: () => clone(hotkeys),
    list_clips: () => ({ items: clips, groups: found, has_more: false, search_error: null }),
    clip_details: ({ id }) => ({ summary: clips.find((c) => c.id === id), text: 'text', files: [], formats: [], image: null, image_text: null, html: null, rtf_text: null }),
    update_clip_properties: () => [],
    group_properties: () => ({ hotkey: null, hotkey_global: false, move_hotkey: null, move_global: false }),
    set_group_properties: () => [],
    ...answer,
  };
  // With the tooltips of the rows, which say a clip's hot key (clip_tooltip.js), if asked for.
  const page = makePage(['shortcuts.js', 'hotkey_extras.js', 'editor.js', 'editor-tabs.js', 'viewer.js', 'clip-formats.js', ...(tooltip ? ['clip_tooltip.js'] : []), 'popup.js'], {
    isMac,
    html: 'index.html',
    invoke: async (command, args) => { calls.push([command, args]); return program[command] ? program[command](args) : null; },
    menu: { Menu: { new: async ({ items }) => { menus.push(items); return { popup: async (place) => { menus.at(-1).place = place; }, close: async () => {} }; } } },
  });
  await tick();
  await tick();
  await tick();
  const el = (id) => page.document.getElementById(id);
  const p = {
    ...page, calls, menus, settings, program,
    search: el('search'),
    row: (index) => page.document.body.querySelectorAll('.clip')[index],
    /** What a row's tooltip says under its text, as screen readers have it. */
    said: (index) => { const id = p.row(index).getAttribute('aria-describedby'); return id ? page.document.getElementById(id).textContent : null; },
    selected: () => page.document.body.querySelectorAll('.clip.selected').map((r) => Number(r.dataset.index)),
    cursor: () => Number(page.document.body.querySelector('.clip.cursor').dataset.index),
    names: () => calls.map(([c]) => c).filter((c) => !['app_info', 'list_groups', 'clip_details', 'context_menu_opening', 'window_hotkeys'].includes(c)),
    of: (command) => calls.filter(([c]) => c === command).map(([, args]) => args),
    pasted: () => calls.filter(([c]) => c === 'paste_clips').map(([, a]) => a.request.ids),
    group: () => el('group-name').textContent,
    dialog: () => (el('dialog-layer').hidden ? '' : el('dialog-layer').querySelector('h2').textContent),
    layer: () => el('dialog-layer'),
    button: (label) => el('dialog-layer').querySelectorAll('button').find((b) => b.textContent === label),
    toast: () => (el('toast') || { textContent: '' }).textContent,
    press: async (...key) => { const event = page.key(...key); await tick(); await tick(); return event; },
    tell: async (event, payload) => { await page.emit(event, payload); await tick(); await tick(); },
    clear: () => { calls.length = 0; menus.length = 0; },
    pass: async (time) => { page.pass(time); await tick(); await tick(); },
    /** What a browser makes of a click with the left button: one event, with how often it was clicked before. */
    click: async (index, init = {}) => { p.row(index).fire('click', { button: 0, detail: 1, ...init }); await tick(); await tick(); },
    double: async (index, init = {}) => {
      p.row(index).fire('click', { button: 0, detail: 1, ...init });
      p.row(index).fire('click', { button: 0, detail: 2, ...init });
      p.row(index).fire('dblclick', { button: 0, detail: 2, ...init });
      await tick();
      await tick();
    },
    right: async (index, init = {}) => { const e = p.row(index).fire('contextmenu', { button: 2, clientX: 33, clientY: 44, ...init }); await tick(); await tick(); return e; },
    middle: async (node = page.document.getElementById('list'), init = {}) => { const e = node.fire('mouseup', { button: 1, ...init }); await tick(); await tick(); return e; },
  };
  p.clear();
  return p;
}

// ---- hot keys of clips and groups in the window ----------------------------------------------

const key = (of, id, accelerator, global = false) => ({ of, id, accelerator, global });

test('an accelerator is the same however it was written', () => {
  for (const [isMac, pairs] of [
    [false, [['Alt+Ctrl+KeyV', 'Ctrl+Alt+KeyV'], ['Shift+Super+F1', 'Shift+Super+F1'], ['CmdOrCtrl+KeyC', 'Ctrl+KeyC'], ['control+option+Digit1', 'Ctrl+Alt+Digit1'], ['F9', 'F9'], [' Ctrl + F9 ', 'Ctrl+F9'], ['', ''], [undefined, '']]],
    [true, [['CmdOrCtrl+KeyC', 'Super+KeyC'], ['Cmd+Ctrl+KeyC', 'Ctrl+Super+KeyC'], ['meta+F9', 'Super+F9']]],
  ]) {
    const { canonical } = makePage(['shortcuts.js', 'hotkey_extras.js'], { isMac }).Ditto.hotkeyExtras;
    for (const [given, kept] of pairs) assert.equal(canonical(given), kept, String(given));
  }
});

test('a clip\'s hot key pastes the clip, whether it works everywhere or only here', async () => {
  const p = await open({ hotkeys: [key('clip', 42, 'Ctrl+Alt+KeyA'), key('clip', 43, 'F9', true)] });
  const e = await p.press('a', 'ctrl', 'alt');
  assert.deepEqual([e.prevented, p.pasted()], [true, [[42]]]);
  await p.press('F9');
  assert.deepEqual(p.pasted(), [[42], [43]]);
  // From the list it is in, and the selection is left alone.
  assert.deepEqual(p.of('paste_clips').map(({ request }) => [request.from_popup, request.from_group, request.plain_text]), [[true, false, false], [true, false, false]]);
  assert.deepEqual(p.selected(), [0]);
  // Other keys are what they were.
  p.clear();
  for (const other of [['a', 'ctrl', 'alt', 'shift'], ['a', 'alt'], ['F8']]) assert.equal((await p.press(...other)).prevented, false, other.join());
  assert.deepEqual(p.names(), []);
});

test('a group\'s hot key opens the group, and its other one moves the selection there', async () => {
  const p = await open({ hotkeys: [key('group', 7, 'F9'), key('move_to_group', 8, 'F11', true)] });
  p.search.value = 'abc';
  await p.press('F9');
  assert.equal(p.group(), 'Work');
  assert.equal(p.search.value, '', 'what was searched for is gone, as in Ditto');
  assert.deepEqual(p.of('list_clips').at(-1).request.scope, { kind: 'group', id: 7 });
  await p.click(1);
  await p.click(3, { shiftKey: true });
  p.clear();
  await p.press('F11');
  assert.deepEqual(p.of('move_to_group'), [{ ids: [2, 3, 4], group_id: 8 }]);
  assert.equal(p.toast(), 'Moved to Home');
  assert.equal(p.group(), 'Work', 'and it is not opened');
  // With nothing selected there is nothing to move.
  const empty = await open({ hotkeys: [key('move_to_group', 8, 'F11')], clips: [] });
  assert.equal((await empty.press('F11')).prevented, true);
  assert.deepEqual(empty.names(), []);
});

test('a key that is held down is one press', async () => {
  const p = await open({ hotkeys: [key('clip', 42, 'F9')] });
  const e = await p.press('F9', 'repeat');
  assert.deepEqual([e.prevented, p.pasted()], [true, []]);
});

test('hot keys of clips go before the shortcuts of the window', async () => {
  const p = await open({ hotkeys: [key('clip', 42, 'Ctrl+Digit1'), key('clip', 43, 'Ctrl+KeyE')] });
  await p.press('1', 'ctrl');
  await p.press('e', 'ctrl');
  assert.deepEqual([p.pasted(), p.dialog()], [[[42], [43]], '']);
});

test('of two that are the same, the one that moves goes first', async () => {
  const p = await open({ hotkeys: [key('clip', 42, 'F9'), key('move_to_group', 7, 'F9')] });
  await p.press('F9');
  assert.deepEqual([p.pasted(), p.of('move_to_group').length], [[], 1]);
});

test('a key that types is a hot key until something is searched for', async () => {
  const p = await open({ hotkeys: [key('clip', 42, 'KeyA'), key('clip', 43, 'Shift+Digit2'), key('clip', 44, 'Ctrl+Alt+KeyQ')] });
  assert.equal((await p.press('a')).prevented, true);
  await p.press('2', 'shift');
  assert.deepEqual(p.pasted(), [[42], [43]]);
  p.search.value = 'b';
  assert.equal((await p.press('a')).prevented, false, 'now it is typed');
  assert.equal((await p.press('2', 'shift')).prevented, false);
  // AltGr types as well, and is Ctrl and Alt on Windows.
  const altgr = p.search.fire('keydown', { key: '@', code: 'KeyQ', ctrlKey: true, altKey: true, getModifierState: (name) => name === 'AltGraph' });
  assert.equal(altgr.prevented, false);
  assert.deepEqual(p.pasted(), [[42], [43]]);
  // With Ctrl it is none that types.
  await p.press('q', 'ctrl', 'alt');
  assert.deepEqual(p.pasted().at(-1), [44]);
});

test('keys one must be able to rely on keep their meaning', async () => {
  const p = await open({ hotkeys: ['Enter', 'Escape', 'ArrowDown', 'Delete', 'Tab', 'Ctrl+KeyV', 'Ctrl+Equal'].map((accelerator, i) => key('clip', 40 + i, accelerator)) });
  await p.press('ArrowDown');
  assert.equal(p.cursor(), 1);
  await p.press('Enter');
  assert.deepEqual(p.pasted(), [[2]]);
  assert.equal((await p.press('v', 'ctrl')).prevented, false);
  assert.equal((await p.press('Tab')).prevented, false);
  await p.press('Escape');
  assert.deepEqual(p.names(), ['paste_clips', 'hide_popup']);
});

test('in a dialog, and while an input method is at work, they are not hot keys', async () => {
  const p = await open({ hotkeys: [key('clip', 42, 'F9')] });
  p.search.fire('keydown', { key: 'F9', code: 'F9', isComposing: true });
  await p.press('F7');
  assert.equal(p.dialog(), 'New Group Selection');
  await p.press('F9');
  await p.tell('popup-hotkey-pressed', 'F9');
  assert.deepEqual(p.pasted(), []);
});

test('they are asked for again when clips or groups change', async () => {
  const hotkeys = [];
  const p = await open({ hotkeys });
  for (const [event, accelerator, pressed] of [['clips-changed', 'F9', ['F9']], ['groups-changed', 'Alt+F11', ['F11', 'alt']]]) {
    hotkeys.push(key('clip', 42, accelerator));
    await p.tell(event);
    await p.pass(40);
    p.clear();
    await p.press(...pressed);
    assert.deepEqual(p.pasted(), [[42]], event);
  }
  // No answer, or none that can be read: there are none, and the keys are what they are.
  for (const answer of [() => null, () => 'x', () => { throw new Error('no'); }]) {
    const q = await open({ answer: { window_hotkeys: answer } });
    assert.equal((await q.press('F9')).prevented, false);
  }
});

test('a global hot key that is pressed in the window is a key of the window', async () => {
  const p = await open({ hotkeys: [key('clip', 42, 'Ctrl+Alt+KeyA', true), key('group', 7, 'F9', true)], keys: { new_clip: ['Alt+N'] } });
  await p.tell('popup-hotkey-pressed', 'Alt+Ctrl+KeyA');
  assert.deepEqual(p.pasted(), [[42]]);
  await p.tell('popup-hotkey-pressed', 'F9');
  assert.equal(p.group(), 'Work');
  // One of the options: a position's, say. What has the keys in the window is carried out.
  p.clear();
  await p.tell('popup-hotkey-pressed', 'Ctrl+Digit2');
  assert.deepEqual(p.pasted(), [[2]]);
  await p.tell('popup-hotkey-pressed', 'Alt+KeyN');
  assert.equal(p.dialog(), 'New Clip');
  await p.pass(1);
  await p.press('Escape');
  p.clear();
  for (const nothing of ['Ctrl+Alt+Digit7', 'F20', 'Ctrl+NoSuchKey', '', null]) await p.tell('popup-hotkey-pressed', nothing);
  assert.deepEqual([p.names(), p.dialog(), p.menus.length], [[], '', 0]);
  // On a Mac Control with a digit is the same as Command.
  const mac = await open({ isMac: true });
  await mac.tell('popup-hotkey-pressed', 'Ctrl+Digit3');
  assert.deepEqual(mac.pasted(), [[3]]);
});

// ---- while the hot key's modifiers are held --------------------------------------------------

test('with the hot key\'s modifiers held the arrows, Home and End move the selection, whatever is held', async () => {
  for (const mods of [['ctrl'], ['ctrl', 'shift'], ['alt'], ['shift'], ['meta']]) {
    const p = await open({ keys: { new_clip: ['Mod+ArrowDown', 'Alt+ArrowUp'] } });
    await p.tell('popup-shown', { held: true });
    p.clear();
    const at = [];
    for (const name of ['ArrowDown', 'ArrowDown', 'ArrowUp', 'End', 'ArrowDown', 'Home', 'ArrowUp']) {
      const e = await p.press(name, ...mods);
      assert.equal(e.prevented, true);
      assert.deepEqual(p.selected(), [p.cursor()], `${mods}: one clip, not several`);
      at.push(p.cursor());
    }
    assert.deepEqual(at, [1, 2, 1, 4, 4, 0, 0], mods.join());
    // They go on while a key is held down, and nothing else is done.
    await p.press('ArrowDown', ...mods, 'repeat');
    assert.deepEqual([p.cursor(), p.names(), p.dialog()], [1, [], '']);
  }
});

test('once they are let go of, the keys are what they were', async () => {
  for (const end of [(p) => p.tell('popup-keys-up'), (p) => p.tell('popup-shown', {}), (p) => p.windowListeners.filter(([type]) => type === 'blur').forEach(([, handler]) => handler())]) {
    const p = await open();
    await p.tell('popup-shown', { held: true });
    await end(p);
    await p.press('ArrowDown', 'shift');
    assert.deepEqual(p.selected(), [0, 1], 'Shift extends the selection');
    await p.press('Escape');
    assert.deepEqual(p.of('hotkeys_let_go'), []);
    assert.deepEqual(p.of('hide_popup').length, 1);
  }
});

test('Esc with the modifiers held only says that letting go is not to paste', async () => {
  const p = await open();
  await p.tell('popup-shown', { held: true });
  p.clear();
  await p.press('Escape', 'ctrl');
  assert.deepEqual(p.names(), ['hotkeys_let_go']);
  await p.press('Escape');
  assert.deepEqual(p.names(), ['hotkeys_let_go', 'hide_popup']);
});

test('letting go pastes what the keys have moved to', async () => {
  const p = await open();
  await p.tell('popup-shown', { held: true });
  await p.press('ArrowDown', 'ctrl');
  await p.press('ArrowDown', 'ctrl');
  await p.tell('popup-keys-released');
  assert.deepEqual(p.pasted(), [[3]]);
});

// ---- a group's hot key opens the window ------------------------------------------------------

test('the window opens with the group, and goes back to where it was', async () => {
  const p = await open();
  await p.tell('popup-shown', { group: 7 });
  assert.equal(p.group(), 'Work');
  assert.deepEqual(p.of('list_clips').at(-1).request.scope, { kind: 'group', id: 7 });
  // It was hidden in between: the group was for that once.
  await p.tell('popup-shown', {});
  assert.equal(p.group(), 'All clips');
  // Another group's hot key while it is still there behind another window.
  await p.tell('popup-shown', { group: 7 });
  await p.tell('popup-shown', { group: 8, again: true });
  assert.equal(p.group(), 'Home');
  await p.tell('popup-shown', {});
  assert.equal(p.group(), 'Work', 'as Ditto, which only remembers the last place');
  await p.tell('popup-shown', { again: true });
  assert.equal(p.group(), 'Work');
});

test('it goes back once, and to where it was before the group that is already there', async () => {
  const p = await open({ hotkeys: [key('group', 8, 'F11')] });
  await p.tell('popup-shown', { group: 7 });
  await p.tell('popup-shown', { group: 7, again: true });
  await p.tell('popup-open-group', 7);
  await p.tell('popup-shown', {});
  assert.equal(p.group(), 'All clips');
  await p.press('F11');
  await p.tell('popup-shown', {});
  assert.equal(p.group(), 'Home', 'that was its place now');
});

test('it stays in the group that a selection was put into', async () => {
  const p = await open({ answer: { create_group: () => 8 } });
  await p.tell('popup-shown', { group: 7 });
  await p.press('F7');
  assert.equal(p.dialog(), 'New Group Selection');
  p.layer().querySelector('input').value = 'Home';
  p.button('Create').click();
  await tick();
  await p.pass(1);
  assert.equal(p.group(), 'Home');
  await p.tell('popup-shown', {});
  assert.equal(p.group(), 'Home');
});

test('it stays in the group when that is where it was', async () => {
  const p = await open({ hotkeys: [key('group', 7, 'F9')] });
  await p.press('F9');
  await p.tell('popup-shown', { group: 7 });
  await p.tell('popup-shown', {});
  assert.equal(p.group(), 'Work');
});

test('it stays where somebody went with All clips, and still goes back after another group', async () => {
  const p = await open({ hotkeys: [key('group', 7, 'F9'), key('group', 8, 'F11')] });
  await p.press('F9');
  await p.tell('popup-shown', { group: 8 });
  await p.press('g', 'ctrl');
  p.menus.at(-1).find((item) => item.text === 'All clips').action();
  await tick();
  await p.tell('popup-shown', {});
  assert.equal(p.group(), 'All clips');
  // Into a group by its row, its hot key or the menu: that is no place to stay in Ditto.
  await p.tell('popup-shown', { group: 8 });
  await p.press('F9');
  assert.equal(p.group(), 'Work');
  await p.tell('popup-shown', {});
  assert.equal(p.group(), 'All clips');
});

test('it does not go back to a group that is gone', async () => {
  const p = await open({ hotkeys: [key('group', 7, 'F9')] });
  await p.press('F9');
  await p.tell('popup-shown', { group: 8 });
  p.program.list_groups = () => [GROUPS[1]];
  await p.tell('groups-changed');
  await p.tell('popup-shown', {});
  assert.equal(p.group(), 'Home');
});

test('a group\'s hot key can come once the window is in front', async () => {
  const p = await open();
  p.search.value = 'abc';
  await p.tell('popup-open-group', 7);
  assert.deepEqual([p.group(), p.search.value], ['Work', '']);
  // It is there already: nothing is searched for again.
  p.search.value = 'abc';
  p.clear();
  await p.tell('popup-open-group', 7);
  assert.deepEqual([p.group(), p.search.value, p.names()], ['Work', 'abc', []]);
  await p.tell('popup-shown', {});
  assert.equal(p.group(), 'All clips');
  await p.press('F7');
  await p.tell('popup-open-group', 7);
  assert.equal(p.group(), 'All clips', 'not behind a dialog');
});

test('what was saved straight into a group is said, and said again when nobody was looking', async () => {
  const text = 'Saved new clip "Best regards" directly to the group "Work"';
  const p = await open();
  await p.tell('hotkey-message', text);
  assert.equal(p.toast(), text);
  const unsaid = () => { p.document.getElementById('toast').textContent = ''; };
  unsaid();
  await p.tell('popup-shown', {});
  await p.pass(400);
  assert.equal(p.toast(), '', 'it has been seen');
  p.document.hasFocus = () => false;
  await p.tell('hotkey-message', text);
  unsaid();
  await p.tell('popup-shown', {});
  await p.pass(400);
  assert.equal(p.toast(), text);
  unsaid();
  await p.tell('popup-shown', {});
  await p.pass(400);
  assert.equal(p.toast(), '', 'and not a third time');
  await p.tell('hotkey-message', text);
  for (const nothing of [null, '', undefined]) await p.tell('hotkey-message', nothing);
  assert.equal(p.toast(), text);
});

// ---- properties ------------------------------------------------------------------------------

const boxes = (p) => p.layer().querySelectorAll('input').filter((i) => i.type === 'checkbox');
const fields = (p) => p.layer().querySelectorAll('.hotkey-input');
const everywhere = (p, n = 0) => p.layer().querySelectorAll('.hotkey-field')[n].querySelector('input');
/** Record a key in a field of the dialog, by keyboard. */
const record = async (p, field, ...keys) => { field.focus(); await p.press('Enter'); await p.press(...keys); };

test('a clip\'s hot key is for the window unless it is made available globally', async () => {
  const p = await open({ hotkeys: [key('clip', 2, 'F9', true), key('clip', 3, 'F8')], clips: [clip(1), clip(2, { hotkey: 'F9' }), clip(3, { hotkey: 'F8' })] });
  const properties = async (index) => { await p.click(index); await p.press('Enter', 'alt'); await tick(); await p.pass(1); };
  await properties(0);
  assert.equal(p.dialog(), 'Clip Properties');
  assert.match(p.layer().textContent, /Hot Key.*Not set.*Hotkey available globally/);
  assert.equal(everywhere(p).checked, false, 'as in Ditto');
  await record(p, fields(p)[0], 'F11');
  p.button('Save').click();
  await tick();
  assert.deepEqual(p.of('update_clip_properties').at(-1).properties, { description: 'clip 1', quick_paste_text: null, never_auto_delete: false, hotkey: 'F11', hotkey_global: false });
  await properties(0);
  await record(p, fields(p)[0], 'F11');
  everywhere(p).click();
  p.button('Save').click();
  await tick();
  assert.equal(p.of('update_clip_properties').at(-1).properties.hotkey_global, true);
  for (const [index, global] of [[1, true], [2, false]]) {
    await properties(index);
    assert.equal(everywhere(p).checked, global);
    p.button('Cancel').click();
  }
  // "Never auto delete" is a tick box of its own.
  await properties(0);
  assert.equal(boxes(p).length, 2);
});

test('whether a hot key works everywhere is not changed when it could not be asked for', async () => {
  for (const answer of [() => null, () => { throw new Error('no'); }]) {
    const p = await open({ clips: [clip(1, { hotkey: 'F9' })], answer: { window_hotkeys: answer } });
    await p.press('Enter', 'alt');
    await tick();
    p.button('Save').click();
    await tick();
    assert.ok(!('hotkey_global' in p.of('update_clip_properties')[0].properties));
  }
});

test('the list and the Info tab say which hot keys work everywhere', async () => {
  // A group may have the number of a clip.
  const hotkeys = [key('clip', 1, 'Ctrl+F9'), key('clip', 2, 'F8'), key('group', 2, 'F7', true)];
  const p = await open({ tooltip: true, hotkeys, clips: [clip(1, { hotkey: 'Ctrl+F9' }), clip(2, { hotkey: 'F8' }), clip(3)] });
  assert.match(p.said(0), /, Ctrl\+F9$/);
  // The rows are drawn again when it has changed.
  hotkeys[0] = { ...hotkeys[0], global: true };
  await p.tell('clips-changed');
  await p.pass(40);
  assert.match(p.said(0), /, Ctrl\+F9 - Global Shortcut Key$/);
  assert.match(p.said(1), /, F8$/);
  assert.doesNotMatch(p.said(1), /Global/);
  assert.doesNotMatch(p.said(2), /F8|F9/);
  await p.press('F3');
  await tick();
  p.document.getElementById('preview-tabs').querySelectorAll('button').find((b) => b.textContent === 'Info').click();
  await tick();
  assert.match(p.document.getElementById('preview-body').textContent, /Hot key.*Ctrl\+F9 - Global Shortcut Key/);
});

test('a group has properties: its name, and two hot keys', async () => {
  const keys = { hotkey: 'Ctrl+F9', hotkey_global: true, move_hotkey: null, move_global: false };
  const p = await open({ answer: { group_properties: () => keys, set_group_properties: () => ['Group: Work: could not register Ctrl+F9 (another program is using it)'] } });
  await p.press('g', 'ctrl');
  assert.equal(p.menus.at(-1).find((i) => i.text === 'Properties…').enabled, false, 'in no group there is none');
  await p.tell('popup-open-group', 7);
  await p.press('g', 'ctrl');
  p.menus.at(-1).find((i) => i.text === 'Properties…').action();
  await tick();
  await p.pass(1);
  assert.equal(p.dialog(), 'Properties');
  assert.deepEqual(p.of('group_properties'), [{ id: 7 }]);
  const name = p.layer().querySelector('input');
  assert.equal(name.value, 'Work');
  assert.deepEqual(fields(p).map((f) => f.textContent), ['Ctrl+F9', 'Not set']);
  assert.deepEqual(fields(p).map((f) => f.getAttribute('aria-label')), ['Hot Key: Ctrl+F9', 'Save/Move To Group: Not set']);
  assert.deepEqual([everywhere(p, 0).checked, everywhere(p, 1).checked], [true, false]);
  await record(p, fields(p)[1], 'F11', 'alt');
  everywhere(p, 1).click();
  name.value = ' ';
  p.button('Save').click();
  await tick();
  assert.equal(p.dialog(), 'Properties', 'a group needs a name');
  name.value = 'Office';
  p.button('Save').click();
  await tick();
  assert.deepEqual(p.of('set_group_properties'), [{ id: 7, properties: { name: 'Office', hotkey: 'Ctrl+F9', hotkey_global: true, move_hotkey: 'Alt+F11', move_global: true } }]);
  assert.equal(p.dialog(), '');
  assert.match(p.toast(), /^Group: Work: could not register Ctrl\+F9/);
  const properties = async () => { p.menus.at(-1).find((i) => i.text === 'Properties…').action(); await tick(); };
  await properties();
  everywhere(p, 0).click();
  everywhere(p, 1).click();
  await record(p, fields(p)[0], 'F8');
  p.button('Save').click();
  await tick();
  assert.deepEqual(p.of('set_group_properties')[1].properties, { name: 'Work', hotkey: 'F8', hotkey_global: false, move_hotkey: null, move_global: true });
});

test('what has no key works nowhere', () => {
  const { Ditto: D } = makePage([]);
  assert.deepEqual([D.hotkeyField('Hot Key', '', true), D.hotkeyField('Hot Key', null, true), D.hotkeyField('Hot Key', 'F9', true)].map((f) => [f.value, f.global]), [['', false], ['', false], ['F9', true]]);
});

test('the properties of a group that a search has found, by its menu and by Alt+Enter', async () => {
  const p = await open({ clips: [], found: [GROUPS[1]] });
  await p.right(0);
  assert.deepEqual(p.menus.at(-1).map((i) => [i.text, i.enabled !== false]), [['Home', true], [undefined, true], ['Rename Group…', true], ['Delete Group…', true], ['Remove Hot Key', false], ['Properties…', true]]);
  p.menus.at(-1).at(-1).action();
  await tick();
  assert.deepEqual([p.dialog(), p.of('group_properties')], ['Properties', [{ id: 8 }]]);
  p.button('Cancel').click();
  await p.press('Enter', 'alt');
  await tick();
  assert.deepEqual([p.dialog(), p.of('group_properties').length], ['Properties', 2]);
});

test('a group that was found shows its hot key, and Remove Hot Key takes both from it', async () => {
  const hotkeys = [key('group', 8, 'Ctrl+F9', true), key('move_to_group', 7, 'F8')];
  const p = await open({ tooltip: true, hotkeys, keys: { remove_hot_key: ['Alt+F9'] }, clips: [], found: GROUPS });
  const icons = (index) => p.row(index).querySelectorAll('svg').length;
  assert.deepEqual([p.said(0), p.said(1)], ['Database ID: 7', 'Database ID: 8, Ctrl+F9 - Global Shortcut Key']);
  assert.deepEqual([icons(0), icons(1)], [2, 2], 'one that only moves counts as well');
  await p.right(1);
  p.menus.at(-1).find((i) => i.text === 'Remove Hot Key').action();
  await tick();
  const none = { hotkey: null, hotkey_global: false, move_hotkey: null, move_global: false };
  assert.deepEqual(p.of('set_group_properties'), [{ id: 8, properties: { name: 'Home', ...none } }]);
  await p.right(0);
  await p.press('F9', 'alt');
  assert.deepEqual(p.of('set_group_properties')[1], { id: 7, properties: { name: 'Work', ...none } });
  // Without one it is nothing, and the rows follow. (A clip may have the number of a group.)
  hotkeys.splice(0, 2, key('clip', 8, 'Ctrl+F9', true));
  await p.tell('groups-changed');
  await p.pass(40);
  assert.deepEqual([icons(0), icons(1), p.said(1)], [1, 1, 'Database ID: 8']);
  p.clear();
  await p.press('F9', 'alt');
  assert.deepEqual(p.names(), []);
});

test('what is wrong with a group\'s hot keys is said, and the dialog stays', async () => {
  const p = await open({ answer: { set_group_properties: () => { throw 'Hot Key: that is no key'; } } });
  await p.tell('popup-open-group', 7);
  await p.press('g', 'ctrl');
  p.menus.at(-1).find((i) => i.text === 'Properties…').action();
  await tick();
  p.button('Save').click();
  await tick();
  assert.deepEqual([p.dialog(), p.toast()], ['Properties', 'Hot Key: that is no key']);
});

// ---- the list of global hot keys ---------------------------------------------------------------

test('the global hot keys are listed from the menu and by a command', async () => {
  const p = await open({ keys: { global_hotkeys: ['Alt+F9'] } });
  p.document.getElementById('menu-button').click();
  await tick();
  const labels = p.menus.at(-1).map((i) => (i.item ? '-' : i.text));
  assert.equal(labels[labels.indexOf('Global Hot Keys') - 1], '-');
  const entry = p.menus.at(-1).find((i) => i.text === 'Global Hot Keys');
  assert.equal(entry.accelerator, 'Alt+F9');
  entry.action();
  await p.press('F9', 'alt');
  assert.deepEqual(p.names(), ['global_hotkeys_show', 'global_hotkeys_show']);
});

/** The window that lists them. */
async function list(hotkeys, { answer = {}, ...options } = {}) {
  const calls = [];
  const program = { get_settings: () => ({ theme: 'light', language: 'en' }), global_hotkeys_list: () => hotkeys, ...answer };
  const page = makePage(['global_hotkeys.js'], { html: 'global_hotkeys.html', invoke: async (command, args) => { calls.push(command); return program[command] ? program[command](args) : null; }, ...options });
  await tick();
  await tick();
  await tick();
  return { ...page, calls, rows: () => page.document.body.querySelectorAll('tr').map((r) => r.children.map((c) => c.textContent)) };
}

test('the list says what each is for, its keys and whether it could be registered', async () => {
  const hotkeys = [{ description: 'Open Ditto-RS', accelerator: 'Ctrl+Backquote', registered: true }, { description: '(Clip) Best regards', accelerator: 'Ctrl+Alt+Digit1', registered: false }];
  const p = await list(hotkeys);
  assert.deepEqual(p.rows(), [['Description', 'Hot Key', 'Registered'], ['Open Ditto-RS', 'Ctrl+`', 'Yes'], ['(Clip) Best regards', 'Ctrl+Alt+1', 'Error']]);
  assert.deepEqual(p.document.body.querySelectorAll('th').map((h) => h.scope), ['col', 'col', 'col']);
  assert.equal(p.document.activeElement, p.document.getElementById('close'));
  // It follows what is changed elsewhere.
  for (const event of ['clips-changed', 'groups-changed', 'hotkeys-changed']) {
    hotkeys.push({ description: event, accelerator: 'F9', registered: true });
    await p.emit(event);
    await tick();
    assert.equal(p.rows().at(-1)[0], event);
  }
  // None: the headings are there all the same.
  assert.deepEqual((await list([])).rows().length, 1);
  assert.deepEqual((await list(null)).rows().length, 1);
  assert.deepEqual((await list([], { answer: { global_hotkeys_list: () => { throw new Error('no'); }, get_settings: () => { throw new Error('no'); } } })).rows().length, 1);
});

test('Close, Esc and the keys that close a window close the list', async () => {
  for (const [isMac, way] of [[false, (p) => p.document.getElementById('close').click()], [false, (p) => p.key('Escape')], [false, (p) => p.key('w', 'ctrl')], [true, (p) => p.key('w', 'meta')]]) {
    const p = await list([], { isMac });
    way(p);
    assert.equal(p.calls.filter((c) => c === 'global_hotkeys_close').length, 1);
  }
  const p = await list([]);
  for (const other of [['w'], ['w', 'ctrl', 'alt'], ['F4']]) p.key(...other);
  assert.ok(!p.calls.includes('global_hotkeys_close'));
});

// ---- clicks among the shortcuts ----------------------------------------------------------------

const shortcuts = (isMac = false) => makePage(['shortcuts.js'], { isMac }).Ditto.shortcuts;
const command = (K, id) => K.commands({}).find((c) => c.id === id);
const withMouse = (mouse, keys = {}) => ({ quick_paste_keyboard: { keys, double_keystroke_timeout_ms: 350 }, hotkeys_more: { mouse } });

test('Ditto\'s clicks are the defaults, and no others', () => {
  for (const isMac of [false, true]) {
    const K = shortcuts(isMac);
    const defaults = K.commands({}).filter((c) => K.defaultClicks(c).length).map((c) => [c.id, K.defaultClicks(c)]);
    assert.deepEqual(defaults, [['show_context_menu', ['RightClick']], ['paste_selected', ['DoubleClick']]]);
    assert.deepEqual([...K.conflicts({})], []);
    assert.equal(K.nameOf(command(K, 'global_hotkeys')), 'Global HotKeys');
  }
});

test('a click is written, read and shown', () => {
  for (const [keys, onMac, elsewhere, spoken] of [
    ['Click', 'Click', 'Click', 'Click'], ['DoubleClick', 'Double Click', 'Double Click', 'Double Click'], ['Shift+RightClick', '⇧ Right Click', 'Shift+Right Click', 'Shift Right Click'],
    ['Mod+Alt+MiddleClick', '⌥⌘ Middle Click', 'Ctrl+Alt+Middle Click', 'Ctrl Alt Middle Click'], ['Mod+K Click', '⌘K - Click', 'Ctrl+K - Click', 'Ctrl K, Click'], ['Click X', 'Click - X', 'Click - X', 'Click, X'],
  ]) {
    const [mac, win] = [shortcuts(true), shortcuts(false)];
    for (const K of [mac, win]) {
      assert.equal(K.clean(keys), keys);
      assert.equal(K.accelerator(keys), '', 'no menu can show it');
      assert.equal(K.problem(keys.split(' ')[0]), '', 'it can be assigned');
    }
    assert.deepEqual([mac.display(keys), win.display(keys), win.spoken(keys)], [onMac, elsewhere, spoken]);
    assert.deepEqual(win.menuEntry('A', keys, 'windows'), { text: `A\t${elsewhere}` });
  }
  const K = shortcuts();
  for (const no of ['TripleClick', 'click', 'Mod+', 'Click+Mod', 'Click Click Click']) assert.equal(K.clean(no), '', no);
  assert.deepEqual([['Click', true], ['Mod+K Click', false], ['Shift+MiddleClick X', true], ['F9', false], ['', false]].map(([k]) => K.beginsWithClick(k)), [true, false, true, false, false]);
  assert.deepEqual(['Click', 'Shift+DoubleClick', 'Mod+K', 'Enter', ''].map(K.isClick), [true, true, false, false, false]);
});

test('what a click is, from the event', () => {
  const [mac, win] = [shortcuts(true), shortcuts(false)];
  assert.equal(win.clickOf({}, 'Click'), 'Click');
  assert.equal(win.clickOf({ ctrlKey: true, shiftKey: true, altKey: true, metaKey: true }, 'DoubleClick'), 'Mod+Alt+Shift+Super+DoubleClick');
  assert.equal(mac.clickOf({ metaKey: true }, 'MiddleClick'), 'Mod+MiddleClick');
  // On a Mac the right button is also the left one with the Control key.
  assert.equal(mac.clickOf({ ctrlKey: true, button: 0 }, 'RightClick'), 'RightClick');
  assert.equal(mac.clickOf({ ctrlKey: true, button: 2 }, 'RightClick'), 'Ctrl+RightClick');
  assert.equal(win.clickOf({ ctrlKey: true, button: 0 }, 'RightClick'), 'Mod+RightClick');
});

test('a command\'s clicks are kept apart from its keys', () => {
  const K = shortcuts();
  const paste = command(K, 'paste_selected');
  // Keys from before there were clicks take nothing away from them.
  const old = { quick_paste_keyboard: { keys: { paste_selected: ['F8'], show_context_menu: ['F9', 'F11'] } } };
  assert.deepEqual([K.keysOf(old, paste), K.clicksOf(old, paste), K.allOf(old, paste)], [['F8'], ['DoubleClick'], ['F8', 'DoubleClick']]);
  assert.deepEqual(K.bindings(old).get('show_context_menu'), ['F9', 'F11', 'RightClick']);
  // Neither can be in the other's place.
  assert.deepEqual(K.keysOf({ quick_paste_keyboard: { keys: { paste_selected: ['Click'] } } }, paste), []);
  assert.deepEqual(K.clicksOf(withMouse({ paste_selected: ['F8'] }), paste), ['DoubleClick']);
  // What is damaged is as if it were not there, and more than fit are too many.
  for (const broken of [1, 'Click', null, {}, [1], ['nonsense'], ['Click', 'x'], [['Click']]]) assert.deepEqual(K.clicksOf(withMouse({ paste_selected: broken }), paste), ['DoubleClick'], JSON.stringify(broken));
  for (const mouse of [1, 'x', [], null]) assert.deepEqual(K.clicksOf(withMouse(mouse), paste), ['DoubleClick']);
  assert.deepEqual(K.clicksOf(withMouse({ paste_selected: ['Click', 'MiddleClick', 'RightClick'] }), paste), ['Click', 'MiddleClick']);
  assert.deepEqual(K.clicksOf(withMouse({ paste_selected: [] }), paste), []);
  assert.deepEqual([K.clicksOf({}, command(K, 'edit_clip')), K.clicksOf(undefined, paste)], [[], ['DoubleClick']]);
});

test('assigning clicks keeps what differs from the defaults and nothing else', () => {
  const K = shortcuts();
  const [paste, edit] = [command(K, 'paste_selected'), command(K, 'edit_clip')];
  let settings = withMouse({});
  const assign = (c, clicks) => { settings = { ...settings, hotkeys_more: { mouse: K.assignClicks(settings, c, clicks) } }; };
  assign(paste, ['Click', '']);
  assign(edit, ['MiddleClick']);
  assert.deepEqual(settings.hotkeys_more.mouse, { edit_clip: ['MiddleClick'], paste_selected: ['Click'] });
  assert.deepEqual([K.isDefault(settings, paste), K.isDefault(settings, command(K, 'new_clip'))], [false, true]);
  assign(paste, ['DoubleClick']);
  assign(edit, []);
  assert.deepEqual(settings.hotkeys_more.mouse, {});
  assert.ok(K.isDefault(settings, paste));
  assign(paste, []);
  assert.deepEqual(settings.hotkeys_more.mouse, { paste_selected: [] });
  // What a later version has kept is not lost.
  assert.deepEqual(K.assignClicks(withMouse({ command_of_the_future: ['Click'] }), edit, ['MiddleClick']), { command_of_the_future: ['Click'], edit_clip: ['MiddleClick'] });
});

test('the limits are those of ditto-core', () => {
  const rust = read('crates/ditto-core/src/hotkey_extras.rs');
  assert.equal(Number(/pub const MAX_CLICKS: usize = (\d+);/.exec(rust)[1]), shortcuts().MAX_CLICKS);
  assert.match(read('crates/ditto-core/src/settings.rs'), /pub hotkeys_more: crate::hotkey_extras::HotkeyExtras,/);
  for (const field of ['activate_2', 'activate_3', 'save_clipboard', 'copy_and_save_clipboard', 'copy_and_save_delay_ms', 'mouse']) assert.match(rust, new RegExp(`pub ${field}: `));
  // The names the window's hot keys go by.
  const names = rust.slice(rust.indexOf('pub enum HotkeyOf'));
  for (const name of ['Clip', 'Group', 'MoveToGroup']) assert.match(names, new RegExp(`^\\s+${name},$`, 'm'));
  // What is said between the app and the window.
  const app = read('app/src/hotkey_extras.rs');
  for (const event of ['popup-hotkey-pressed', 'popup-open-group', 'popup-keys-up', 'hotkey-message']) {
    assert.ok(app.includes(`"${event}"`) && read('ui/hotkey_extras.js').includes(`'${event}'`), event);
  }
  for (const name of ['window_hotkeys', 'group_properties', 'set_group_properties', 'hotkeys_let_go', 'global_hotkeys_show', 'global_hotkeys_list', 'global_hotkeys_close']) {
    assert.ok(app.includes(`pub fn ${name}(`) || app.includes(`pub async fn ${name}(`), name);
    assert.ok(read('app/src/main.rs').includes(`hotkey_extras::${name},`), name);
  }
});

test('a menu and a button show the click of a command that has no key', () => {
  const K = shortcuts();
  const settings = withMouse({ new_clip: ['MiddleClick'], edit_clip: ['Shift+Click'] }, { new_clip: [] });
  assert.deepEqual(['new_clip', 'edit_clip', 'paste_selected'].map((id) => K.menuKeys(settings, command(K, id))), ['MiddleClick', 'Mod+E', 'Enter']);
  assert.equal(K.titleWithKeys(settings, command(K, 'new_clip'), 'New Clip'), 'New Clip (Middle Click)');
  assert.equal(K.titleWithKeys(settings, command(K, 'edit_clip'), 'Edit Clip'), 'Edit Clip (Ctrl+E, F2, Shift+Click)');
});

test('two commands with the same click are a conflict', () => {
  const K = shortcuts();
  const found = K.conflicts(withMouse({ edit_clip: ['DoubleClick'], new_clip: ['MiddleClick X'], refresh_list: ['MiddleClick'] }));
  assert.deepEqual(found.get('edit_clip'), [{ keys: 'DoubleClick', kind: 'same', other: 'paste_selected', winner: 'paste_selected' }]);
  assert.deepEqual(found.get('refresh_list').map((c) => [c.kind, c.longer]), [['waits', 'MiddleClick X']]);
});

test('a click that is not the second press does not end the wait for one', () => {
  const K = shortcuts();
  const m = K.createMatcher();
  m.load(withMouse({ new_clip: ['MiddleClick'] }, { edit_clip: ['Mod+E', 'Mod+K Click'], refresh_list: ['Mod+E X'] }));
  assert.deepEqual(m.press('Mod+K'), { wait: 350 });
  assert.equal(m.press('MiddleClick'), null, 'not even one that has a command of its own');
  assert.equal(m.waiting, 'Mod+K');
  assert.deepEqual(m.press('Click'), { run: 'edit_clip' });
  assert.deepEqual(m.press('MiddleClick'), { run: 'new_clip' });
  m.press('Mod+E');
  assert.equal(m.press('Click'), null);
  assert.equal(m.expire(), 'edit_clip');
  assert.equal(m.press('Click'), null);
});

test('a double click pastes and the right button opens the menu where it is, as ever', async () => {
  const p = await open();
  await p.double(2);
  assert.deepEqual(p.pasted(), [[3]]);
  const e = await p.right(1);
  assert.equal(e.prevented, true, 'the browser shows no menu of its own');
  assert.deepEqual([p.menus.length, p.menus[0][0].text, p.menus[0].place.x, p.menus[0].place.y], [1, 'Paste', 33, 44]);
  assert.deepEqual(p.selected(), [1], 'the clip under it is selected');
  // One of several selected clips does not end the selection.
  await p.click(0);
  await p.click(2, { shiftKey: true });
  await p.right(1);
  assert.deepEqual(p.selected(), [0, 1, 2]);
  // With another key held they are other clicks, which have no command.
  p.clear();
  for (const mods of [{ shiftKey: true }, { ctrlKey: true }, { altKey: true }]) {
    await p.double(3, mods);
    await p.right(3, mods);
  }
  await p.middle();
  assert.deepEqual([p.names(), p.menus.length], [[], 0]);
  // Beside the clips there is nothing to paste, but a menu all the same.
  const list = p.document.getElementById('list');
  list.fire('click', { button: 0, detail: 1 });
  list.fire('dblclick', { button: 0, detail: 2 });
  list.fire('contextmenu', { button: 2, clientX: 5, clientY: 6 });
  await tick();
  assert.deepEqual([p.pasted(), p.menus.length], [[], 1]);
  // The keyboard stays in the search, and the middle button does not scroll.
  assert.deepEqual([0, 1, 2, 3].map((button) => list.fire('mousedown', { button }).prevented), [true, true, true, false]);
  // A double click on a group that was found opens it.
  const q = await open({ clips: [], found: [GROUPS[1]] });
  await q.double(0);
  assert.equal(q.group(), 'Home');
});

test('clicks do what they were assigned to, and their old ones nothing', async () => {
  const p = await open({ mouse: { paste_selected: ['Click'], show_context_menu: ['MiddleClick'], new_clip: ['Shift+RightClick'], paste_selected_plain_text: ['Mod+DoubleClick'] } });
  await p.click(2);
  assert.deepEqual(p.pasted(), [[3]], 'what is clicked is selected first');
  p.clear();
  await p.right(1);
  assert.equal(p.menus.length, 0);
  // The middle button is for the whole window, and for what is selected.
  const e = await p.middle(p.document.getElementById('mode-button'));
  assert.deepEqual([e.prevented, p.menus.length], [true, 1]);
  // The two clicks with Ctrl have added it to the selection and taken it out again.
  await p.double(3, { ctrlKey: true });
  assert.deepEqual(p.of('paste_clips').map(({ request }) => [request.ids, request.plain_text]), [[[4], true]]);
  await p.right(0, { shiftKey: true });
  assert.equal(p.dialog(), 'New Clip');
  // In a dialog the clicks are the dialog's.
  p.clear();
  await p.middle();
  await p.click(0);
  assert.deepEqual([p.pasted(), p.menus.length], [[], 0]);
});

test('the second click of a double one is not another click', async () => {
  const p = await open({ mouse: { refresh_list: ['Click'], paste_selected: [], new_clip: ['DoubleClick'] } });
  await p.double(1);
  assert.deepEqual([p.of('list_clips').length, p.dialog()], [1, 'New Clip']);
  const q = await open({ mouse: { refresh_list: ['Click'] } });
  for (const detail of [1, 2, 3]) await q.click(1, { detail });
  assert.equal(q.of('list_clips').length, 2);
});

test('a click can be one of the two presses of a shortcut', async () => {
  const p = await open({ keys: { new_clip: ['Mod+K Click'] }, mouse: { view_full_description: ['MiddleClick X'], refresh_list: ['MiddleClick'] } });
  await p.press('k', 'ctrl');
  await p.click(1);
  assert.equal(p.dialog(), 'New Clip');
  await p.pass(1);
  await p.press('Escape');
  // The first one is a click: it waits for the key.
  p.clear();
  await p.middle();
  assert.deepEqual(p.names(), []);
  await p.press('x');
  assert.equal(p.document.getElementById('preview').hidden, false);
  await p.press('Escape');
  p.clear();
  await p.middle();
  await p.pass(351);
  assert.deepEqual(p.names(), ['list_clips'], 'no key came');
});

test('in a text of Linux the middle button pastes, elsewhere it is the window\'s', async () => {
  for (const [os, done] of [['linux', 0], ['windows', 1], ['macos', 1]]) {
    const p = await open({ os, mouse: { refresh_list: ['MiddleClick'] } });
    await p.middle(p.search);
    assert.equal(p.of('list_clips').length, done, os);
    await p.middle();
    assert.equal(p.of('list_clips').length, done + 1, os);
    // The other buttons are no middle one.
    for (const button of [0, 2, 3, 4]) await p.middle(p.document.getElementById('list'), { button });
    assert.equal(p.of('list_clips').length, done + 1, os);
  }
});

// ---- the options ---------------------------------------------------------------------------------

/** The Quick Paste Keyboard page with these settings. */
function options(settings = {}, { isMac = false } = {}) {
  const page = makePage(['shortcuts.js', 'hotkey_extras.js', 'shortcuts-options.js'], { isMac });
  const D = page.Ditto;
  const base = { quick_paste_keyboard: { keys: {}, double_keystroke_timeout_ms: 350 }, hotkeys_more: { mouse: {} }, ...settings };
  const changes = [];
  const p = { ...page, D, saved: clone(base), draft: clone(base), changes };
  const section = (title, ...children) => { const box = D.el('section', 'section'); box.append(...children.filter(Boolean)); return box; };
  const changed = (path, value) => {
    changes.push(path);
    const parts = path.split('.');
    const last = parts.pop();
    parts.reduce((o, k) => o[k], p.draft)[last] = value;
  };
  p.draw = () => { page.document.body.replaceChildren(...D.shortcutOptions.sections({ saved: p.saved, draft: p.draft, changed, section, number: () => D.el('div') })); p.settle(); };
  p.find = (name) => page.document.body.querySelector(`[data-shortcut="${name}"]`);
  p.all = (selector) => page.document.body.querySelectorAll(selector);
  p.row = (name) => p.all('.shortcut-row').find((r) => r.querySelector('.shortcut-name').textContent === name);
  p.select = (name) => p.row(name).click();
  p.keysOf = (name) => p.row(name).querySelectorAll('kbd').map((k) => k.textContent);
  p.choose = (name, value) => { p.find(name).focus(); p.find(name).value = value; p.find(name).fire('change'); };
  p.tick = (name) => p.find(name).click();
  p.mouse = () => p.draft.hotkeys_more.mouse;
  p.keys = () => p.draft.quick_paste_keyboard.keys;
  p.record = (which, ...keys) => { p.find(which).focus(); page.key('Enter'); page.key(...keys); };
  p.status = () => p.all('.shortcut-status')[0].textContent;
  p.draw();
  return p;
}

test('opening the page changes nothing, whatever is in the settings', () => {
  for (const hotkeys_more of [{ mouse: {} }, { mouse: { edit_clip: ['MiddleClick'] }, activate_2: 'F9' }, undefined, null, 5, { mouse: 5 }]) {
    const p = options({ hotkeys_more });
    assert.deepEqual(p.changes, []);
    assert.equal(JSON.stringify(p.draft), JSON.stringify(p.saved));
    // And a click can be chosen all the same.
    p.select('New Clip');
    p.choose('click-0', 'MiddleClick');
    assert.deepEqual(p.draft.hotkeys_more.mouse.new_clip, ['MiddleClick']);
  }
});

const shownKey = (p, name) => { const field = p.find(name).closest('.press-field').querySelector('.hotkey-input'); return field.hidden ? null : field.textContent; };
const held = (p, name) => ['shift', 'mod', 'alt'].map((m) => p.find(`${name}-${m}`).checked);

test('what is stored is shown', () => {
  const p = options({ quick_paste_keyboard: { keys: { new_clip: ['Mod+N Alt+DoubleClick', 'Mod+M X'] }, double_keystroke_timeout_ms: 350 }, hotkeys_more: { mouse: { new_clip: ['Mod+Shift+Click X', 'RightClick Alt+MiddleClick'], edit_clip: [] } } });
  p.select('New Clip');
  assert.deepEqual([p.find('click-0').value, held(p, 'click-0')], ['Click', [true, true, false]]);
  assert.deepEqual([p.find('click-check-0').checked, p.find('click-second-0').value, shownKey(p, 'click-second-0')], [true, '', 'X']);
  assert.deepEqual([p.find('click-1').value, held(p, 'click-1')], ['RightClick', [false, false, false]]);
  assert.deepEqual([p.find('click-check-1').checked, p.find('click-second-1').value, held(p, 'click-second-1'), shownKey(p, 'click-second-1')], [true, 'MiddleClick', [false, false, true], null]);
  assert.deepEqual([p.find('second-click-0').value, held(p, 'second-click-0'), shownKey(p, 'second-click-0')], ['DoubleClick', [false, false, true], null]);
  assert.deepEqual([p.find('second-click-1').value, shownKey(p, 'second-click-1')], ['', 'X']);
  assert.deepEqual([0, 1].map((i) => p.find(`click-second-${i}`).closest('.press-field').hidden), [false, false]);
  // A command without any has one row, with nothing but the list in it.
  p.select('Edit Clip');
  const rows = p.all('.click-editor')[0].children;
  assert.deepEqual([rows.map((r) => r.hidden), rows[0].querySelector('.second').hidden, p.find('click-0').closest('.press-field').querySelector('.click-modifiers').hidden], [[false, true], true, true]);
  p.select('Paste Selected');
  assert.match(p.all('.hint').map((n) => n.textContent).join(), /Default: Double Click/);
  assert.equal(rows[0].querySelector('.second').hidden, false);
});

test('Enable Second Keypress is that of one shortcut of one command', () => {
  const p = options({ hotkeys_more: { mouse: { new_clip: ['MiddleClick X', 'RightClick'], edit_clip: ['Click', 'RightClick'] } } });
  p.select('New Clip');
  p.find('click-check-0').click();
  assert.deepEqual(p.mouse().new_clip, ['MiddleClick', 'RightClick'], 'without it there is no second press');
  p.find('click-check-0').click();
  p.select('Paste Selected');
  assert.equal(p.find('click-check-0').checked, false, 'another command');
  p.select('Edit Clip');
  // The first one is taken away: the second takes its place, without what was ticked for the first.
  p.find('click-check-0').click();
  p.choose('click-0', '');
  assert.deepEqual([p.mouse().edit_clip, p.find('click-0').value, p.find('click-check-0').checked], [['RightClick'], 'RightClick', false]);
  // And what was ticked for the second does not wait in its place for the next.
  p.choose('click-1', 'Click');
  p.find('click-check-1').click();
  p.choose('click-0', '');
  assert.deepEqual(p.mouse().edit_clip, ['Click']);
  p.choose('click-1', 'MiddleClick');
  assert.deepEqual([p.mouse().edit_clip, p.find('click-check-1').checked], [['Click', 'MiddleClick'], false]);
});

test('a command\'s click is chosen in a list, with what is held down', () => {
  const p = options();
  p.select('Paste Selected');
  assert.equal(p.find('click-0').value, 'DoubleClick');
  assert.deepEqual(p.find('click-0').options.map((o) => o.textContent), ['No shortcut', 'Click', 'Double Click', 'Right Click', 'Middle Click']);
  assert.deepEqual(p.keysOf('Paste Selected'), ['Double Click']);
  p.choose('click-0', 'Click');
  assert.deepEqual([p.mouse(), p.changes], [{ paste_selected: ['Click'] }, ['hotkeys_more.mouse']]);
  p.tick('click-0-shift');
  p.tick('click-0-mod');
  assert.deepEqual(p.mouse(), { paste_selected: ['Mod+Shift+Click'] });
  assert.deepEqual(p.keysOf('Paste Selected'), ['Ctrl+Shift+Click']);
  assert.match(p.row('Paste Selected').textContent, /changed/);
  p.tick('click-0-mod');
  p.tick('click-0-alt');
  assert.deepEqual(p.mouse(), { paste_selected: ['Alt+Shift+Click'] });
  // None at all, and then the one it had.
  p.choose('click-0', '');
  assert.deepEqual(p.mouse(), { paste_selected: [] });
  assert.deepEqual([p.find('click-0-shift').checked, p.find('click-0-shift').closest('.click-modifiers').hidden], [false, true]);
  p.choose('click-0', 'DoubleClick');
  assert.equal(JSON.stringify(p.draft), JSON.stringify(p.saved));
});

test('a command can have two clicks, and the second comes after the first', () => {
  const p = options();
  p.select('Edit Clip');
  const second = () => p.all('.click-editor')[0].children[1];
  assert.equal(second().hidden, true);
  p.choose('click-0', 'MiddleClick');
  assert.equal(second().hidden, false);
  p.choose('click-1', 'MiddleClick');
  assert.equal(p.status(), 'Middle Click is already a shortcut of this command.');
  assert.equal(p.find('click-1').value, '', 'it is not taken');
  p.choose('click-1', 'MiddleClick');
  p.choose('click-1', 'RightClick');
  assert.deepEqual(p.mouse(), { edit_clip: ['MiddleClick', 'RightClick'] });
  p.choose('click-0', '');
  assert.deepEqual(p.mouse(), { edit_clip: ['RightClick'] });
  assert.equal(p.find('click-0').value, 'RightClick');
  // Its keys are its keys.
  assert.deepEqual([p.keys(), p.keysOf('Edit Clip')], [{}, ['Ctrl+E', 'F2', 'Right Click']]);
});

test('after a click a key can follow, or another click', () => {
  const p = options();
  p.select('New Clip');
  p.choose('click-0', 'MiddleClick');
  const more = p.find('click-check-0');
  assert.equal(p.find('click-second-0').closest('.press-field').hidden, true);
  more.click();
  assert.equal(p.find('click-second-0').closest('.press-field').hidden, false);
  assert.deepEqual(p.mouse(), { new_clip: ['MiddleClick'] }, 'nothing has changed yet');
  const field = p.find('click-second-0').closest('.press-field').querySelector('.hotkey-input');
  field.focus();
  p.key('Enter');
  p.key('x');
  assert.deepEqual(p.mouse(), { new_clip: ['MiddleClick X'] });
  assert.deepEqual(p.keysOf('New Clip'), ['Ctrl+N', 'Middle Click - X']);
  p.choose('click-second-0', 'Click');
  assert.deepEqual([p.mouse(), field.hidden], [{ new_clip: ['MiddleClick Click'] }, true]);
  p.tick('click-second-0-shift');
  assert.deepEqual(p.mouse(), { new_clip: ['MiddleClick Shift+Click'] });
  p.choose('click-0', 'RightClick');
  assert.deepEqual(p.mouse(), { new_clip: ['RightClick Shift+Click'] }, 'the second press stays');
  p.choose('click-second-0', '');
  assert.deepEqual([p.mouse(), field.hidden, more.checked], [{ new_clip: ['RightClick'] }, false, true]);
  more.click();
  assert.equal(p.find('click-second-0').closest('.press-field').hidden, true);
  // Esc calls the wait off, so it cannot follow.
  more.click();
  field.focus();
  p.key('Enter');
  p.key('Tab', 'ctrl');
  assert.match(p.status(), /fixed/);
  p.key('Escape');
  // It does not stay for the next command.
  p.select('Edit Clip');
  p.select('New Clip');
  assert.equal(p.find('click-check-0').checked, false);
});

test('the second press of a key\'s shortcut can be a click', () => {
  const p = options();
  p.select('New Clip');
  p.tick('check-0');
  p.choose('second-click-0', 'DoubleClick');
  assert.deepEqual([p.keys(), p.mouse()], [{ new_clip: ['Mod+N DoubleClick'] }, {}], 'it begins with a key');
  assert.deepEqual(p.keysOf('New Clip'), ['Ctrl+N - Double Click']);
  assert.equal(p.find('second-0').hidden, true);
  p.tick('second-click-0-alt');
  assert.deepEqual(p.keys(), { new_clip: ['Mod+N Alt+DoubleClick'] });
  p.choose('second-click-0', '');
  assert.deepEqual([p.keys(), p.find('second-0').hidden], [{}, false]);
  p.record('second-0', 'x');
  assert.deepEqual(p.keys(), { new_clip: ['Mod+N X'] });
  // Not twice for the same command.
  p.choose('second-click-0', 'Click');
  p.record('first-1', 'n', 'ctrl');
  assert.deepEqual(p.keys(), { new_clip: ['Mod+N Click', 'Mod+N'] });
  p.tick('check-1');
  p.choose('second-click-1', 'Click');
  assert.equal(p.status(), 'Ctrl+N - Click is already a shortcut of this command.');
  assert.deepEqual([p.keys(), p.find('second-click-1').value], [{ new_clip: ['Mod+N Click', 'Mod+N'] }, '']);
  p.choose('second-click-1', 'MiddleClick');
  assert.deepEqual([p.keys(), p.status()], [{ new_clip: ['Mod+N Click', 'Mod+N MiddleClick'] }, '']);
});

test('a conflict of clicks is shown and can be put right', () => {
  const p = options();
  p.select('Edit Clip');
  p.choose('click-0', 'DoubleClick');
  assert.equal(p.said(), 'Double Click is also a shortcut of “Paste Selected”. Only “Paste Selected” gets it.', 'also told to those who cannot see it');
  const problem = p.all('.shortcut-problem')[0];
  assert.match(problem.textContent, /^Double Click is also a shortcut of “Paste Selected”/);
  problem.querySelector('button').click();
  assert.deepEqual(p.mouse(), { edit_clip: ['DoubleClick'], paste_selected: [] });
  assert.equal(p.all('.shortcut-problem').length, 0);
  assert.equal(p.status(), 'Double Click has been removed from “Paste Selected”.');
  assert.equal(p.document.activeElement, p.find('click-0'));
});

test('Reset and Reset All give the clicks back as well', () => {
  const p = options({ hotkeys_more: { mouse: { paste_selected: [], edit_clip: ['MiddleClick'] } }, quick_paste_keyboard: { keys: { edit_clip: ['F8'] }, double_keystroke_timeout_ms: 350 } });
  p.select('Edit Clip');
  assert.equal(p.find('reset').disabled, false);
  p.find('reset').click();
  assert.deepEqual([p.mouse(), p.keys()], [{ paste_selected: [] }, {}]);
  assert.equal(p.find('reset').disabled, true);
  assert.equal(p.find('reset-all').disabled, false);
  p.find('reset-all').click();
  assert.deepEqual([p.mouse(), p.find('reset-all').disabled], [{}, true]);
});

test('a command is found by a click, and the table has the clicks', () => {
  const p = options({ hotkeys_more: { mouse: { refresh_list: ['MiddleClick'] } } });
  p.find('find').value = 'middle click';
  p.find('find').fire('input');
  assert.deepEqual(p.all('.shortcut-row').filter((r) => !r.hidden).map((r) => r.querySelector('.shortcut-name').textContent), ['Refresh List']);
  const table = p.all('tr').filter((r) => r.children.length === 3 && r.children[0].tagName === 'TD').map((r) => r.children.map((c) => c.textContent));
  assert.deepEqual(table.filter((r) => r[1] === 'Paste the selected clip(s)'), [['Enter', 'Paste the selected clip(s)', 'fixed'], ['Double Click', 'Paste the selected clip(s)', '']]);
  assert.deepEqual(table.filter((r) => r[1] === 'Show Context Menu'), [['Shift+F10 Right Click', 'Show Context Menu', ''], ['Menu', 'Show Context Menu', 'fixed']]);
});

test('every control for a click says what it is', () => {
  for (const [isMac, held] of [[false, ['Shift', 'Ctrl', 'Alt']], [true, ['Shift', 'Command', 'Option']]]) {
    const p = options({}, { isMac });
    assert.equal(p.find('click-0').getAttribute('aria-label'), 'Mouse Click, First Keypress');
    assert.equal(p.find('click-second-1').getAttribute('aria-label'), 'Mouse Click 2, Second Keypress');
    assert.equal(p.find('second-click-0').getAttribute('aria-label'), 'Shortcut 1, Second Keypress');
    assert.deepEqual(['shift', 'mod', 'alt'].map((m) => p.find(`click-0-${m}`).getAttribute('aria-label')), held.map((h) => `Mouse Click, First Keypress: ${h}`));
    const ids = p.document.body.all().map((n) => n.id).filter(Boolean);
    assert.equal(new Set(ids).size, ids.length, 'no id twice');
  }
});

test('the rows of the Keyboard page are in Ditto\'s order', () => {
  const { hotkeyExtras } = makePage(['shortcuts.js', 'hotkey_extras.js']).Ditto;
  for (const given of [undefined, null, { activate_2: 'F9', show_saved_to_group: false }]) {
    const [saved, draft] = [{ hotkeys_more: given }, { hotkeys_more: clone(given ?? null) }];
    const rows = hotkeyExtras.optionRows({ saved, draft, hotkey: (path, label) => `${label} | ${path}`, number: (path, label, options) => `${label} | ${path} | ${options.min} ${options.max}` });
    assert.deepEqual(rows, {
      activate: ['Open Ditto-RS | hotkeys_more.activate_2', 'Open Ditto-RS | hotkeys_more.activate_3'],
      save: ['Save Current Clipboard | hotkeys_more.save_clipboard', 'Copy And Save Current Clipboard | hotkeys_more.copy_and_save_clipboard', 'Copy and save clipboard delay (ms) | hotkeys_more.copy_and_save_delay_ms | 0 60000'],
    });
    assert.deepEqual(saved, draft);
    // What is not edited here is kept.
    assert.equal(draft.hotkeys_more.show_saved_to_group, given ? false : undefined);
    assert.equal(draft.hotkeys_more.activate_2, given ? 'F9' : '');
  }
});

test('the pages load the files in an order in which each finds what it needs', () => {
  const order = (page) => [...read(`ui/${page}`).matchAll(/<script src="([^"]+)"/g)].map((m) => m[1]);
  const index = order('index.html');
  assert.ok(index.indexOf('hotkey_extras.js') > index.indexOf('shortcuts.js') && index.indexOf('hotkey_extras.js') < index.indexOf('popup.js'));
  const settings = order('settings.html');
  assert.ok(settings.indexOf('hotkey_extras.js') > settings.indexOf('shortcuts.js') && settings.indexOf('hotkey_extras.js') < settings.indexOf('shortcuts-options.js'));
  assert.deepEqual(order('global_hotkeys.html'), ['common.js', 'i18n.js', 'global_hotkeys.js']);
});
