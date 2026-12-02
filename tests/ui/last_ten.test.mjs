// Tests of ui/last_ten.js, for "Use currently selected group in Ditto's UI for last ten copies": what
// the program is told of the group that the quick-paste window has open and the option itself, on a
// stand-in page and a stand-in program.
//   node --test "tests/ui/*.test.mjs"
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { makePage } from './fake-page.mjs';

const read = (path) => readFileSync(new URL(`../../${path}`, import.meta.url), 'utf8');
const clip = (id, more = {}) => ({ id, kind: 'text', description: `clip ${id}`, formats: ['text'], created_at: 1, last_used_at: 1, size_bytes: 1, group_id: null, sticky: false, group_sticky: false, never_auto_delete: false, hotkey: null, quick_paste_text: null, source_app: null, has_thumbnail: false, ...more });
const tick = () => new Promise((done) => setImmediate(done));
const settled = async () => { for (let i = 0; i < 4; i++) await tick(); };
/** As window_look.rs in ditto-core has them. */
const LOOK = {
  transparency: false, transparency_percent: 14, caption: 'top', caption_double_click: 'always_on_top', auto_roll_up: false, stay_on_deactivate: false,
  theme: '', font_family: '', font_bold: false, font_italic: false, at_caret: false, centre_below: false, ensure_visible: true, draw_swatches: false,
  always_show_scroll_bar: true, modern_scroll_bar: true, first_ten_start: 1, first_ten_font_size: 11, revert_to_top_group: false,
  maintain_search_view: false, open_to_active_group: false, show_in_taskbar: false, hide_taskbar_icon_on_close: true,
};
const GROUPS = [{ id: 7, name: 'Chrome.exe', parent_id: null, clip_count: 1 }, { id: 5, name: 'chrome.exe', parent_id: null, clip_count: 1 }, { id: 9, name: 'Work', parent_id: null, clip_count: 1 }];

/** The window, open on the list of all clips. `look` is what differs from the defaults, null for none at all. */
async function open(look = {}) {
  const calls = [];
  const menus = [];
  let settings = {
    theme: 'light', language: 'en', font_size: 13, lines_per_clip: 2, search_mode: 'wildcard', search_scopes: {}, find_as_you_type: true, prompt_on_delete: true, show_quick_paste_numbers: true, show_thumbnails: true,
    keep_open_on_blur: false, ui_zoom: 100, hotkey_activate: '', popup_position: 'at_cursor', network: { friends: [], custom_friends: [] }, scripts: { on_paste: [], on_copy: [] },
    quick_paste_keyboard: { keys: {}, double_keystroke_timeout_ms: 350 }, ...(look ? { window: { ...LOOK, ...look } } : {}),
  };
  let groups = GROUPS;
  const program = {
    get_settings: () => settings,
    app_info: () => ({ os: 'windows', can_paste: true, zoom_supported: true, capture_paused: false, hotkey_problems: [] }),
    text_transforms: () => [],
    list_groups: () => groups,
    window_hotkeys: () => [],
    list_clips: () => ({ items: [clip(1), clip(2)], has_more: false, search_error: null }),
    clip_details: ({ id }) => ({ summary: clip(id), text: 'text', files: [], formats: [], image: null, image_text: null, html: null, rtf_text: null }),
  };
  const page = makePage(['shortcuts.js', 'hotkey_extras.js', 'editor.js', 'editor-tabs.js', 'viewer.js', 'clip-formats.js', 'swatches.js', 'window_look.js', 'last_ten.js', 'popup.js'], {
    html: 'index.html',
    invoke: async (command, args) => { calls.push([command, args]); return program[command] ? program[command](args) : null; },
    menu: { Menu: { new: async ({ items }) => { menus.push(items); return { popup: async () => {}, close: async () => {} }; } } },
  });
  await settled();
  const p = {
    ...page,
    /** What the program was told, in turn: [shown, hidden], a number for a group and null for the list of all clips. */
    told: () => calls.filter(([c]) => c === 'window_group').map(([, { shown, hidden }]) => [shown, hidden]),
    group: () => page.document.getElementById('group-name').textContent,
    /** Into a group or out of it, by the menu of groups. */
    goTo: async (name) => {
      menus.length = 0;
      page.document.getElementById('group-button').click();
      await settled();
      menus[0].find((i) => i.text && i.text.trim().startsWith(name)).action();
      await settled();
    },
    /** The window is opened. */
    shown: async (payload = {}) => { await page.emit('popup-shown', payload); await settled(); page.pass(0); await settled(); },
    options: async (more) => { settings = { ...settings, window: { ...settings.window, ...more } }; await page.emit('settings-changed', settings); await settled(); page.pass(0); await settled(); },
    lose: async (id) => { groups = groups.filter((g) => g.id !== id); await page.emit('groups-changed'); await settled(); page.pass(40); await settled(); },
  };
  return p;
}

test('the program is told which group the window shows and only when that changes', async () => {
  const p = await open();
  assert.deepEqual(p.told(), [[null, null]]);
  await p.goTo('Work');
  assert.equal(p.group(), 'Work');
  assert.deepEqual(p.told().at(-1), [9, 9]);
  // The list filled again in the same group says nothing new.
  const before = p.told().length;
  await p.emit('clips-changed');
  p.pass(40);
  await settled();
  assert.equal(p.told().length, before);
  await p.goTo('All clips');
  assert.deepEqual(p.told().at(-1), [null, null]);
});

test('"Revert to top level group on close": once hidden it is the list of all clips', async () => {
  const p = await open({ revert_to_top_group: true });
  await p.goTo('Work');
  assert.deepEqual(p.told().at(-1), [9, null]);
  // The option changes what it will be.
  await p.options({ revert_to_top_group: false });
  assert.deepEqual(p.told().at(-1), [9, 9]);
  // Opened again, it is where the option took it.
  await p.options({ revert_to_top_group: true });
  await p.shown({ by_hotkey: true });
  assert.equal(p.group(), 'All clips');
  assert.deepEqual(p.told().at(-1), [null, null]);
});

test('a group\'s hot key opened it: once hidden it is back where it was', async () => {
  const p = await open();
  await p.goTo('Work');
  await p.shown({ group: 7 });
  assert.equal(p.group(), 'Chrome.exe');
  assert.deepEqual(p.told().at(-1), [7, 9]);
  // Opened again, there it is.
  await p.shown({});
  assert.equal(p.group(), 'Work');
  assert.deepEqual(p.told().at(-1), [9, 9]);
  // Unless somebody went into another group meanwhile: then that is where it stays.
  await p.shown({ group: 7 });
  await p.goTo('All clips');
  assert.deepEqual(p.told().at(-1), [null, null]);
});

test('"Open to group same as active exe": once hidden it is back where it was', async () => {
  const p = await open({ open_to_active_group: true });
  await p.goTo('Work');
  await p.shown({ by_hotkey: true, target_app: 'CHROME.EXE' });
  // Of two groups of that name the older one.
  assert.equal(p.group(), 'chrome.exe');
  assert.deepEqual(p.told().at(-1), [5, 9]);
  // A group that is gone is not gone back to.
  await p.lose(9);
  assert.deepEqual(p.told().at(-1), [5, null]);
});

test('without the options of the window\'s look it is the group shown', async () => {
  const p = await open(null);
  await p.goTo('Work');
  assert.deepEqual(p.told().at(-1), [9, 9]);
});

test('the window works without it', () => {
  const index = [...read('ui/index.html').matchAll(/<script src="([^"]+)"/g)].map((m) => m[1]);
  assert.ok(index.indexOf('last_ten.js') > index.indexOf('window_look.js') && index.indexOf('last_ten.js') < index.indexOf('popup.js'));
  assert.match(read('ui/popup.js'), /if \(D\.lastTen\) lastTen = D\.lastTen\.attach\(/);
});

// ---- the option -------------------------------------------------------------------------------------

/** The options window on its Keyboard page. `lastTen` is what the program has of the option. */
async function keyboard(lastTen) {
  const calls = [];
  const settings = {
    theme: 'light', language: 'en', font_size: 13, lines_per_clip: 2, ui_zoom: 100, allow_duplicates: false, max_entries: 500, expire_days: 5, max_clip_bytes: 0, description_chars: 500,
    capture: { text: true, html: true, rtf: true, images: true, files: true }, copy_app_include: '*', copy_app_exclude: '', position_hotkeys: Array(10).fill(''), hotkey_activate: '', hotkey_text_only_paste: '',
    position_hotkeys_send_paste: true, position_hotkeys_move_to_top: false, popup_position: 'at_cursor', paste_delay_ms: 120, multi_paste_separator: '[LF]', search_mode: 'contains', search_scopes: {},
    quick_paste_keyboard: { keys: {}, double_keystroke_timeout_ms: 350 }, ...(lastTen ? { last_ten: lastTen } : {}),
  };
  const page = makePage(['shortcuts.js', 'shortcuts-options.js', 'copy_paste.js', 'database.js', 'external-editors.js', 'settings.js'], {
    html: 'settings.html',
    invoke: async (command, args) => {
      calls.push([command, args]);
      return {
        get_settings: () => settings,
        app_info: () => ({ os: 'windows', can_paste: true, zoom_supported: false, capture_paused: false, hotkey_problems: [] }),
        save_settings: ({ settings: next }) => ({ settings: next, warnings: [] }),
      }[command]?.(args) ?? null;
    },
  });
  for (let i = 0; i < 6; i++) await tick();
  page.document.body.querySelectorAll('button').find((b) => b.dataset.page === 'keyboard').fire('click');
  for (let i = 0; i < 6; i++) await tick();
  const root = page.document.getElementById('page');
  return {
    rows: () => root.querySelectorAll('.row').map((row) => row.textContent),
    box: (label) => root.querySelectorAll('.row').find((row) => row.textContent === label).querySelector('input'),
    save: async () => {
      page.document.getElementById('save').fire('click');
      for (let i = 0; i < 6; i++) await tick();
      return calls.filter(([c]) => c === 'save_settings').at(-1)[1].settings;
    },
  };
}

test('the option is on the Keyboard page under Ditto\'s words after those of the paste positions and off', async () => {
  const label = "Use currently selected group in Ditto's UI for last ten copies";
  const o = await keyboard({ use_ui_group: false });
  const rows = o.rows();
  assert.equal(rows.indexOf(label), rows.indexOf('Move clips to the top of the list on paste', rows.indexOf('Paste right away (otherwise only put the clip on the clipboard)')) + 1);
  assert.equal(o.box(label).checked, false);
  o.box(label).click();
  assert.deepEqual((await o.save()).last_ten, { use_ui_group: true });
  // A program that knows nothing of it does not show it.
  assert.ok(!(await keyboard(null)).rows().includes(label));
});
