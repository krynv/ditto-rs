// Tests of "Reset Clip Order" in the options window (ui/clip_order.js on the Database page of
// ui/settings.js): Ditto's button of its Advanced options and the group that it is for.
//   node --test "tests/ui/*.test.mjs"
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { makePage } from './fake-page.mjs';
import { tick } from './popup-page.mjs';

const GROUPS = [
  { id: 2, name: 'Home', parent_id: null, clip_count: 1 },
  { id: 3, name: 'Projects', parent_id: 1, clip_count: 4 },
  { id: 1, name: 'Work', parent_id: null, clip_count: 2 },
];

/** The Database page of the options window. `program` answers what the window asks for. */
async function options({ advanced = { show_tray_icon: true }, program = {} } = {}) {
  const calls = [];
  const settings = {
    language: 'en', theme: 'light', font_size: 13, ui_zoom: 100, window_width: 420, window_height: 520, last_position: null, max_entries: 500, limit_entries: true, expire_entries: true, expire_days: 5,
    hotkey_activate: '', position_hotkeys: [], search_scopes: {}, quick_paste_keyboard: { keys: {}, double_keystroke_timeout_ms: 350 },
    viewer: { database_path: '', position: null, size: [300, 300], text_editor: '', rtf_editor: '', image_editor: '', save_delay_after_load_seconds: 3, save_delay_after_save_seconds: 3, update_description: true },
    ...(advanced ? { advanced } : {}),
  };
  const answers = {
    get_settings: () => JSON.parse(JSON.stringify(settings)),
    app_info: () => ({ os: 'windows', version: '1', data_dir: 'C:\\Users\\me\\AppData\\Roaming\\Ditto-RS', db_path: 'C:\\Users\\me\\AppData\\Roaming\\Ditto-RS\\history.db', database_problem: null, hotkey_problems: [], portable: false, can_paste: true, zoom_supported: true }),
    stats: () => ({ clips: 7, groups: 3, data_bytes: 1, db_bytes: 1, total_copies: 1, total_pastes: 1, since: 1, oldest_clip: 1 }),
    database_look: ({ path }) => ({ path, found: 'history', current: true, can_copy: true }),
    list_groups: () => GROUPS,
    ...program,
  };
  const page = makePage(['shortcuts.js', 'shortcuts-options.js', 'copy_paste.js', 'database.js', 'clip_order.js', 'external-editors.js', 'settings.js'], {
    html: 'settings.html',
    invoke: async (command, args) => { calls.push([command, args]); return answers[command] ? answers[command](args) : null; },
  });
  await tick(6);
  page.document.getElementById('nav').querySelectorAll('button').find((b) => b.dataset.page === 'database').click();
  await tick(8);
  const button = () => page.document.body.querySelectorAll('button').find((b) => b.textContent === 'Reset Clip Order');
  const list = () => page.document.body.querySelectorAll('select').find((s) => s.getAttribute('aria-labelledby') === 'reset-clip-order-label');
  return {
    page, button, list,
    all: (command) => calls.filter(([c]) => c === command).map(([, args]) => args),
    label: () => page.document.getElementById('reset-clip-order-label').textContent,
    press: async () => { button().click(); await tick(4); },
    dirty: () => !page.document.getElementById('save').disabled,
    toast: () => (page.document.getElementById('toast') || { textContent: '' }).textContent,
  };
}

test("it is on the Database page with Ditto's labels, the main list first and then the groups", async () => {
  const o = await options();
  assert.equal(o.label(), 'Select group to reset clip order');
  assert.ok(o.button(), 'the button is there');
  // As the window's group menu has them: the main list, then each group with the ones in it below it.
  assert.deepEqual(o.list().options.map((option) => [option.text, option.value]), [['All clips', ''], ['Home', '2'], ['Work', '1'], ['\u00a0\u00a0\u00a0Projects', '3']]);
  // A backend that knows nothing of Ditto's Advanced options shows none of them.
  const older = await options({ advanced: null });
  assert.equal(older.button(), undefined);
});

test('the list that is chosen is numbered again and nothing is changed in the options', async () => {
  const o = await options();
  await o.press();
  o.list().value = '3';
  await o.press();
  o.list().value = '';
  await o.press();
  assert.deepEqual(o.all('reset_clip_order'), [{ group_id: null }, { group_id: 3 }, { group_id: null }]);
  // As in Ditto nothing is said when it is done.
  assert.deepEqual([o.toast(), o.dirty()], ['', false]);
});

test('the button waits for it and what went wrong is said', async () => {
  let done;
  const o = await options({ program: { reset_clip_order: () => new Promise((resolve) => { done = resolve; }) } });
  await o.press();
  assert.equal(o.button().disabled, true, 'pressed once');
  done();
  await tick(4);
  assert.equal(o.button().disabled, false);
  // A command that fails answers with its message, here the database's own (Ditto: e.errorMessage()).
  const broken = await options({ program: { reset_clip_order: () => Promise.reject('database is locked') } });
  await broken.press();
  assert.equal(broken.toast(), 'database is locked');
  assert.equal(broken.button().disabled, false);
});

test('the groups are put in a tree that a loop of parents cannot hang', async () => {
  const { tree } = makePage(['clip_order.js']).Ditto.clipOrder;
  const names = (groups) => tree(groups).map(({ group, depth }) => `${depth}:${group.name}`);
  assert.deepEqual(names(GROUPS), ['0:Home', '0:Work', '1:Projects']);
  assert.deepEqual(names([]), []);
  // Groups that are each other's parents are never at the top, so they are not reached at all.
  assert.deepEqual(names([{ id: 1, name: 'a', parent_id: 2 }, { id: 2, name: 'b', parent_id: 1 }, { id: 3, name: 'c', parent_id: null }]), ['0:c']);
});
