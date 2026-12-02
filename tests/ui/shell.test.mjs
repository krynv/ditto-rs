// Tests of what the pages have of Ditto's tray and start-up (app/src/shell.rs, tray.rs, balloon.rs): the
// menu of the quick-paste window in Ditto's order with "Show Startup Message" and "Help", "Connect To
// Clipboard" named after what it does, the editor opened by the tray and the command line, the option of
// the message at start-up and the message beside the tray icon (ui/balloon.js).
//   node --test "tests/ui/*.test.mjs"
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { makePage } from './fake-page.mjs';
import { clip, openPopup, tick } from './popup-page.mjs';

const read = (path) => readFileSync(new URL(`../../${path}`, import.meta.url), 'utf8');
const SHELL = { connected_to_clipboard: true, show_startup_message: true, balloon_timeout_ms: 2500 };

/** The quick-paste window with every script that puts something into its menu. */
async function open({ shell = SHELL, paused = false } = {}) {
  const calls = [];
  const menus = [];
  const settings = {
    theme: 'light', language: 'en', font_size: 13, lines_per_clip: 2, search_mode: 'contains', search_scopes: {}, find_as_you_type: true, prompt_on_delete: true, show_quick_paste_numbers: true, show_thumbnails: true, keep_open_on_blur: false, ui_zoom: 100, hotkey_activate: '',
    network: { friends: [], custom_friends: [] }, scripts: { on_paste: [], on_copy: [] }, quick_paste_keyboard: { keys: {}, double_keystroke_timeout_ms: 350 }, hotkeys_more: { mouse: {} },
    ...(shell ? { shell: { ...shell } } : {}),
  };
  const answers = {
    get_settings: () => settings,
    app_info: () => ({ os: 'windows', can_paste: true, zoom_supported: true, capture_paused: paused, hotkey_problems: [], db_path: '/data/history.db', database_problem: null }),
    text_transforms: () => [],
    list_groups: () => [],
    window_hotkeys: () => [],
    past_searches: () => [],
    list_clips: () => ({ items: [clip(1), clip(2)], has_more: false, search_error: null }),
    save_settings: ({ settings: next }) => { Object.assign(settings, next); return { settings: next, warnings: [] }; },
    set_capture_paused: ({ paused: now }) => now,
  };
  const page = makePage(['shortcuts.js', 'compare-hooks.js', 'import_export.js', 'clip_tools.js', 'hotkey_extras.js', 'database.js', 'editor.js', 'editor-tabs.js', 'viewer.js', 'clip-formats.js', 'popup.js'], {
    html: 'index.html',
    invoke: async (command, args) => { calls.push([command, args]); return answers[command] ? answers[command](args) : null; },
    menu: { Menu: { new: async ({ items }) => { menus.push(items); return { popup: async () => {}, close: async () => {} }; } } },
  });
  await tick(4);
  const button = page.document.getElementById('menu-button');
  return Object.assign(page, {
    settings,
    asked: (command) => calls.filter(([c]) => c === command).map(([, args]) => args),
    /** The menu of the window, as the menu button opens it. */
    menu: async () => { button.click(); await tick(); return menus.at(-1); },
  });
}

const names = (items) => items.map((i) => (i.item === 'Separator' ? '-' : i.text));
const entry = (items, text) => items.find((i) => i.text === text);

test('the menu of the window is in the order of Ditto\'s', async () => {
  const p = await open();
  const all = names(await p.menu());
  // Ditto's IDR_QUICK_PASTE_SYSTEM_MENU, with "Import Ditto Database…" beside "Import Clip(s)".
  assert.deepEqual(all, [
    'Options…', '-', 'Search Options', 'Quick Options', '-',
    'Show Startup Message', 'Global Hot Keys', 'Delete Clip Data', '-',
    'Delete All Non Used Clips', '-',
    'Backup Database', 'Restore Database', '-',
    'Import Ditto Database…', 'Import Clip(s)', 'New Clip', '-',
    'Help', '-',
    'Disconnect from Clipboard', 'Save Current Clipboard', '-',
    'Exit',
  ]);
});

test('"Show Startup Message" is ticked while it is on, and turns it off and on', async () => {
  const p = await open();
  let item = entry(await p.menu(), 'Show Startup Message');
  assert.equal(item.checked, true);
  item.action();
  await tick();
  assert.deepEqual(p.asked('save_settings').at(-1).settings.shell, { ...SHELL, show_startup_message: false });
  item = entry(await p.menu(), 'Show Startup Message');
  assert.equal(item.checked, false);
  item.action();
  await tick();
  assert.equal(p.asked('save_settings').at(-1).settings.shell.show_startup_message, true);
  // Where the settings have none of it, as on the website, it is not there.
  const site = await open({ shell: null });
  const all = names(await site.menu());
  assert.equal(all.includes('Show Startup Message'), false);
  assert.deepEqual(all.slice(all.indexOf('Quick Options'), all.indexOf('Quick Options') + 4), ['Quick Options', '-', 'Global Hot Keys', 'Delete Clip Data']);
});

test('"Connect To Clipboard" says what it does, as Ditto\'s does', async () => {
  const p = await open();
  const items = await p.menu();
  assert.equal(entry(items, 'Connect to Clipboard'), undefined);
  const disconnect = entry(items, 'Disconnect from Clipboard');
  assert.equal(disconnect.checked, undefined, 'a command, not a tick box');
  disconnect.action();
  await tick();
  assert.deepEqual(p.asked('set_capture_paused'), [{ paused: true }]);
  assert.ok(entry(await p.menu(), 'Connect to Clipboard'));
  const status = p.document.getElementById('status');
  assert.equal(status.title, 'Copies are not being saved. Choose "Connect to Clipboard" in the menu.');
  // As it is when the window opens.
  const off = await open({ paused: true });
  assert.ok(entry(await off.menu(), 'Connect to Clipboard'));
});

test('"Help" opens the help, which the demo of the website stands in for', async () => {
  const p = await open();
  entry(await p.menu(), 'Help').action();
  await tick();
  assert.deepEqual(p.asked('open_help'), [{}]);
  assert.ok(read('site/demo/mock.js').includes(' open_help: '));
});

test('the tray and the command line open a clip, or a new one, in the editor', async () => {
  const p = await openPopup({ clips: [clip(1), clip(2), clip(3)] });
  await p.emit('popup-shown', {});
  // A clip that is not among those in the list: its name comes with it.
  await p.emit('edit-clips', { clips: [{ id: 7, name: 'far down' }], new_clip: false });
  await tick();
  assert.deepEqual(p.all('clip_to_edit'), [{ id: 7 }]);
  assert.equal(p.dialog(), 'Edit Clip');
  assert.deepEqual(p.layer.querySelectorAll('.editor-tab').map((tab) => tab.textContent), ['far down']);
  assert.equal(p.layer.querySelectorAll('textarea').find((a) => !a.closest('.editor').classList.contains('away')).value, 'the text of 7');

  // "New Clip" of the tray.
  const q = await openPopup();
  await q.emit('edit-clips', { clips: [], new_clip: true });
  await tick();
  assert.equal(q.dialog(), 'New Clip');
  assert.deepEqual(q.all('edit_new_clip'), [], 'the program has already been asked whether another program edits it');

  // One that cannot be edited is said and nothing opens.
  const r = await openPopup({ program: { clip_to_edit: () => { throw 'the clip is too long to edit'; } } });
  await r.emit('edit-clips', { clips: [{ id: 2, name: 'clip 2' }], new_clip: false });
  await tick();
  assert.deepEqual([r.dialog(), r.toast()], ['', 'the clip is too long to edit']);
});

// ---- the options --------------------------------------------------------------------------------

test('the options have Ditto\'s Advanced option of the message at start-up', async () => {
  const calls = [];
  let settings = { language: 'en', theme: 'light', font_size: 13, ui_zoom: 100, window_width: 420, window_height: 520, max_entries: 500, limit_entries: true, expire_days: 5, hotkey_activate: '', position_hotkeys: [], search_scopes: {}, quick_paste_keyboard: { keys: {}, double_keystroke_timeout_ms: 350 }, shell: { ...SHELL } };
  const answers = {
    get_settings: () => JSON.parse(JSON.stringify(settings)),
    app_info: () => ({ os: 'linux', version: '1', data_dir: '/d', db_path: '/d/history.db', database_problem: null, hotkey_problems: [], portable: false, can_paste: true, zoom_supported: true }),
    save_settings: ({ settings: next }) => { settings = next; return { settings: JSON.parse(JSON.stringify(next)), warnings: [] }; },
  };
  const page = makePage(['shortcuts.js', 'shortcuts-options.js', 'copy_paste.js', 'database.js', 'external-editors.js', 'settings.js'], {
    html: 'settings.html',
    invoke: async (command, args) => { calls.push([command, args]); return answers[command] ? answers[command](args) : null; },
  });
  await tick(6);
  const box = () => page.document.getElementById('page').querySelectorAll('label').find((l) => l.textContent === 'Show startup tooltip message').querySelector('input');
  assert.equal(box().checked, true);
  box().click();
  page.document.getElementById('save').click();
  await tick(10);
  const saved = calls.filter(([c]) => c === 'save_settings').map(([, args]) => args.settings.shell);
  assert.deepEqual(saved, [{ ...SHELL, show_startup_message: false }]);
});

// ---- the message beside the tray icon ---------------------------------------------------------------

const STARTUP = 'Ditto-RS is running minimised, Ditto-RS can be opened by hot keys or by clicking the task tray icon';

async function balloon(message) {
  const calls = [];
  const page = makePage(['balloon.js'], {
    html: 'balloon.html',
    invoke: async (command, args) => { calls.push([command, args]); return { get_settings: { theme: 'dark', language: 'en' }, balloon_message: message }[command] ?? null; },
  });
  await tick(4);
  const $ = (id) => page.document.getElementById(id);
  return Object.assign(page, { $, calls: () => calls.filter(([c]) => c.startsWith('balloon_') && c !== 'balloon_message'), clear: () => { calls.length = 0; } });
}

test('the message at start-up says what Ditto\'s says, is as high as it is and opens the window when clicked', async () => {
  const p = await balloon({ number: 3, text: STARTUP, detail: null, opens_window: true });
  assert.equal(p.$('balloon-message').textContent, STARTUP);
  assert.ok(p.$('balloon').classList.contains('opens'));
  assert.equal(p.document.documentElement.dataset.theme, 'dark');
  // The fake page has every element 20 pixels high.
  assert.deepEqual(p.calls(), [['balloon_fit', { number: 3, height: 20 }]]);
  p.clear();
  p.$('balloon').fire('mouseenter', {}, false);
  p.$('balloon').fire('mouseleave', {}, false);
  p.$('balloon-message').click();
  await tick();
  assert.deepEqual(p.calls(), [['balloon_hover', { number: 3, on: true }], ['balloon_hover', { number: 3, on: false }], ['balloon_clicked', { number: 3 }]]);
  // Its close button closes it and opens nothing.
  p.clear();
  p.$('balloon-close').click();
  await tick();
  assert.deepEqual(p.calls(), [['balloon_close', { number: 3 }]]);
  // It never has the keyboard: it says what it says to screen readers.
  assert.match(read('ui/balloon.html'), /<main id="balloon" class="balloon" role="status">/);
  assert.match(read('ui/balloon.html'), /translate="no">Ditto-RS</);
});

test('another message takes the place of the one there is, with a path after its text', async () => {
  const p = await balloon({ number: 1, text: STARTUP, detail: null, opens_window: true });
  p.clear();
  const NO_DB = 'Ditto-RS was unable to open its database, waiting until it can be opened. Update the path in Options if needed. Path:';
  await p.emit('balloon-show', { number: 2, text: NO_DB, detail: '/media/disk/history.db', opens_window: false });
  await tick();
  assert.equal(p.$('balloon-message').textContent, `${NO_DB} /media/disk/history.db`);
  assert.equal(p.$('balloon').classList.contains('opens'), false);
  assert.deepEqual(p.calls(), [['balloon_fit', { number: 2, height: 20 }]]);
  // Nothing is said about a message that is not there.
  const none = await balloon(null);
  assert.deepEqual([none.calls(), none.$('balloon-message').textContent], [[], '']);
});
