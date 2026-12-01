// Tests of ui/window_look.js: how the quick-paste window looks and behaves as a window, on a
// stand-in page and a stand-in program.
//   node --test "tests/ui/*.test.mjs"
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { makePage } from './fake-page.mjs';

const clip = (id, more = {}) => ({ id, kind: 'text', description: `clip ${id}`, formats: ['text'], created_at: 1, last_used_at: 1, size_bytes: 1, group_id: null, sticky: false, group_sticky: false, never_auto_delete: false, hotkey: null, quick_paste_text: null, source_app: null, has_thumbnail: false, ...more });
const tick = () => new Promise((done) => setImmediate(done));
const settled = async () => { for (let i = 0; i < 4; i++) await tick(); };

/** As window_look.rs in ditto-core has them. The field names are read out of it below. */
const DEFAULTS = {
  transparency: false, transparency_percent: 14, caption: 'top', caption_double_click: 'always_on_top', auto_roll_up: false, stay_on_deactivate: false,
  theme: '', font_family: '', font_bold: false, font_italic: false, at_caret: false, centre_below: false, ensure_visible: true, draw_swatches: true,
  always_show_scroll_bar: true, modern_scroll_bar: true, first_ten_start: 1, first_ten_font_size: 11, revert_to_top_group: false,
  maintain_search_view: false, open_to_active_group: false, show_in_taskbar: false, hide_taskbar_icon_on_close: true,
};
const THEMES = {
  Night: { caption_right: '#101010', caption_right_top_most: '#f0f0f0', odd_rows_bg: '#222222', dark: true, caption_size: 18, caption_font_size: 15 },
  Day: { caption_right: '#cccccc', odd_rows_bg: '#ffffff', dark: false, caption_size: 25, caption_font_size: 19 },
};
const GROUPS = [{ id: 7, name: 'Chrome.exe', parent_id: null, clip_count: 1 }, { id: 5, name: 'chrome.exe', parent_id: null, clip_count: 1 }, { id: 9, name: 'Work', parent_id: null, clip_count: 1 }];

/** The window, open. `look` is what differs from the defaults, null for settings that know nothing of it. */
async function open(look = {}, { isMac = false, clips = [clip(1), clip(2), clip(3)], more_clips = [], groups = GROUPS, keys = {}, ...more } = {}) {
  const calls = [];
  const menus = [];
  let settings = {
    theme: 'light', language: 'en', font_size: 13, lines_per_clip: 2, search_mode: 'wildcard', search_scopes: {}, find_as_you_type: true, prompt_on_delete: true, show_quick_paste_numbers: true, show_thumbnails: true,
    keep_open_on_blur: false, ui_zoom: 100, hotkey_activate: '', popup_position: 'at_cursor', network: { friends: [], custom_friends: [] }, scripts: { on_paste: [], on_copy: [] },
    quick_paste_keyboard: { keys, double_keystroke_timeout_ms: 350 }, ...more, ...(look ? { window: { ...DEFAULTS, draw_swatches: false, ...look } } : {}),
  };
  const themes = { ...THEMES };
  const program = {
    get_settings: () => settings,
    app_info: () => ({ os: isMac ? 'macos' : 'windows', can_paste: true, zoom_supported: true, capture_paused: false, hotkey_problems: [] }),
    text_transforms: () => [],
    list_groups: () => groups,
    // As long a list as `more_clips` makes it, which are asked for when the end comes near.
    list_clips: ({ request }) => ({ items: request.query === 'nothing' ? [] : request.offset ? more_clips : clips, has_more: !request.offset && more_clips.length > 0, search_error: null }),
    clip_to_edit: () => ({ text: 'text', html: null }),
    clip_details: ({ id }) => ({ summary: clips.find((c) => c.id === id), text: 'text', files: [], formats: [], image: null, image_text: null, html: null, rtf_text: null }),
    save_settings: ({ settings: next }) => {
      settings = next;
      page.emit('settings-changed', settings);
      return { settings, warnings: [] };
    },
    toggle_keep_open: () => { settings = { ...settings, keep_open_on_blur: !settings.keep_open_on_blur }; return settings.keep_open_on_blur; },
    set_capture_paused: ({ paused }) => paused,
    system_fonts: () => ['Arial', 'Georgia'],
    window_theme: ({ name }) => themes[name] || null,
  };
  const page = makePage(['shortcuts.js', 'qr.js', 'copy_buffers.js', 'compare-hooks.js', 'friends.js', 'scripts.js', 'editor.js', 'editor-tabs.js', 'viewer.js', 'clip-formats.js', 'swatches.js', 'window_look.js', 'popup.js'], {
    isMac,
    html: 'index.html',
    invoke: async (command, args) => { calls.push([command, args]); return program[command] ? program[command](args) : null; },
    menu: { Menu: { new: async ({ items }) => { menus.push(items); return { popup: async () => {}, close: async () => {} }; } } },
  });
  // What is put on the page for the style sheet.
  const root = page.document.documentElement;
  const vars = {};
  root.style.setProperty = (name, value) => { vars[name] = value; };
  root.style.removeProperty = (name) => { delete vars[name]; };
  await settled();
  const p = {
    ...page, root, vars, themes,
    search: page.document.getElementById('search'),
    roll: () => page.document.getElementById('roll-button'),
    settings: () => settings,
    look: () => settings.window,
    calls: (...names) => calls.filter(([c]) => names.includes(c)),
    clear: () => { calls.length = 0; menus.length = 0; },
    attribute: (name) => root.getAttribute(`data-${name}`),
    press: async (...key) => { const event = page.key(...key); await settled(); return event; },
    type: async (text) => { p.search.value = text; p.search.fire('input'); page.pass(100); await settled(); },
    shown: async (payload = {}) => { await page.emit('popup-shown', payload); await settled(); },
    /** The list as it is asked for: its group and the search. */
    asked: () => p.calls('list_clips').map(([, { request }]) => [request.scope.kind === 'main' ? 'main' : request.scope.id, request.query]),
    /** An event of the mouse on a part of the window, as the window itself hears it. */
    mouse: (type, target, init = {}) => {
      const event = { type, target, button: 0, detail: 2, prevented: false, stopped: false, preventDefault() { event.prevented = true; }, stopPropagation() { event.stopped = true; }, ...init };
      page.windowListeners.filter(([t]) => t === type).forEach(([, handler]) => handler(event));
      return event;
    },
    lastMenu: () => menus.at(-1),
    /** The menu behind the dots. */
    menu: async () => {
      menus.length = 0;
      page.document.getElementById('menu-button').click();
      await settled();
      return menus[0];
    },
    /** One of its submenus. */
    submenu: async (...path) => path.reduce((items, label) => items.find((i) => i.text === label).items, await p.menu()),
    choose: async (...path) => {
      const items = await p.submenu(...path.slice(0, -1));
      items.find((i) => i.text === path.at(-1)).action();
      await settled();
    },
    numbers: () => page.document.body.querySelectorAll('.num').map((n) => n.textContent),
    rows: () => page.document.body.querySelectorAll('.clip'),
    group: () => page.document.getElementById('group-name').textContent,
  };
  p.titlebar = page.document.body.querySelector('.titlebar');
  p.clear();
  return p;
}
const labels = (items) => items.map((i) => (i.item ? '-' : i.text));
/** As far as it is the window's. */
const beginning = (list) => list.slice(0, list.indexOf('Show Thumbnails') + 1);
const checked = (items) => items.filter((i) => i.checked).map((i) => i.text);

test('the defaults here are those of ditto-core', () => {
  const rust = readFileSync(new URL('../../crates/ditto-core/src/window_look.rs', import.meta.url), 'utf8');
  const fields = [...rust.slice(rust.indexOf('impl Default for WindowSettings')).split('\n        }')[0].matchAll(/^ +(\w+): (.+),$/gm)].map(([, name, value]) => [name, value]);
  assert.deepEqual(fields.map(([name]) => name), Object.keys(DEFAULTS));
  for (const [name, value] of fields) {
    const said = { 'String::new()': '', 'CaptionSide::Top': 'top', 'CaptionDoubleClick::AlwaysOnTop': 'always_on_top' }[value] ?? JSON.parse(value);
    assert.equal(DEFAULTS[name], said, name);
  }
});

test('without these settings nothing of it is there', async () => {
  const p = await open(null);
  assert.equal(p.roll(), null);
  assert.deepEqual(Object.keys(p.root.attributes).filter((name) => name.startsWith('data-')), []);
  assert.deepEqual(beginning(labels(await p.submenu('Quick Options'))), ['Interface Size', 'Lines Per Clip', 'Positioning', '-', 'Keep Window Open', 'Show Thumbnails']);
  assert.deepEqual(labels(await p.submenu('Quick Options', 'Positioning')), ['At Cursor', 'At Previous Position', 'Centre of Screen']);
  await p.choose('Quick Options', 'Positioning', 'At Previous Position');
  assert.equal('window' in p.settings(), false);
  // A double click on the caption is what it always was, and so is Esc.
  assert.equal(p.mouse('mousedown', p.titlebar).prevented, false);
  await p.type('clip');
  p.clear();
  await p.shown({ again: true });
  assert.deepEqual(p.asked(), [['main', '']]);
  p.clear();
  await p.press('Escape');
  assert.deepEqual(p.calls('roll_window', 'hide_popup').map(([c]) => c), ['hide_popup']);
  const q = await open(null, { keys: { transparency_toggle: ['F9'], show_in_taskbar: ['F8'] } });
  for (const key of ['F9', 'F8']) await q.press(key);
  assert.deepEqual(q.calls('save_settings'), []);
});

test('with the defaults the window looks as without them', async () => {
  const p = await open();
  assert.deepEqual(Object.keys(p.root.attributes).filter((name) => name.startsWith('data-')).sort(), []);
  assert.equal(p.roll().hidden, true);
  assert.deepEqual(p.numbers(), ['1', '2', '3']);
  assert.equal(p.document.body.querySelectorAll('.swatch').length, 0);
  assert.deepEqual(p.calls('window_theme'), []);
});

test('the menu has what Ditto has in it, in its places', async () => {
  const p = await open();
  assert.deepEqual(beginning(labels(await p.submenu('Quick Options'))), ['Interface Size', 'Lines Per Clip', 'Transparency', 'Positioning', 'View Caption Bar On', '-', 'Keep Window Open', 'Auto Roll-up', 'Select Font', '-', 'Show Thumbnails']);
  assert.deepEqual(labels(await p.submenu('Quick Options', 'Transparency')), ['None', '5 %', '10 %', '15 %', '20 %', '25 %', '30 %', '35 %', '40 %', '-', 'Increase', 'Decrease', 'Toggle Enabled']);
  assert.deepEqual(labels(await p.submenu('Quick Options', 'Positioning')), ['At Caret', 'At Cursor', 'At Previous Position', 'Centre of Screen']);
  assert.deepEqual(labels(await p.submenu('Quick Options', 'View Caption Bar On')), ['Top', 'Right', 'Bottom', 'Left']);
});

test('transparency: the menu', async () => {
  const p = await open();
  const ticked = async () => checked(await p.submenu('Quick Options', 'Transparency'));
  assert.deepEqual(await ticked(), ['None']);
  await p.choose('Quick Options', 'Transparency', '25 %');
  assert.deepEqual([p.look().transparency, p.look().transparency_percent, await ticked()], [true, 25, ['25 %']]);
  await p.choose('Quick Options', 'Transparency', 'Increase');
  await p.choose('Quick Options', 'Transparency', 'Increase');
  assert.deepEqual([p.look().transparency_percent, await ticked()], [35, ['35 %']]);
  // None switches it off and does not forget how much it was.
  await p.choose('Quick Options', 'Transparency', 'None');
  assert.deepEqual([p.look().transparency, p.look().transparency_percent, await ticked()], [false, 35, ['None']]);
  await p.choose('Quick Options', 'Transparency', 'Toggle Enabled');
  assert.deepEqual([p.look().transparency, p.look().transparency_percent], [true, 35]);
  await p.choose('Quick Options', 'Transparency', 'Toggle Enabled');
  assert.equal(p.look().transparency, false);
  // One that is none of them has no tick. More than everything is not possible.
  const q = await open({ transparency: true, transparency_percent: 98 });
  assert.deepEqual(checked(await q.submenu('Quick Options', 'Transparency')), []);
  await q.choose('Quick Options', 'Transparency', 'Increase');
  assert.equal(q.look().transparency_percent, 100);
});

test('transparency: the commands that can be given keys', async () => {
  const ids = ['none', '5', '10', '15', '20', '25', '30', '35', '40', 'toggle', 'increase', 'decrease'].map((name) => `transparency_${name}`);
  const keys = Object.fromEntries(ids.map((id, i) => [id, [`Ctrl+F${i + 1}`]]));
  const after = async (id, look) => {
    const p = await open(look, { keys });
    const event = await p.press(`F${ids.indexOf(id) + 1}`, 'ctrl');
    assert.equal(event.prevented, true, id);
    return [p.look().transparency, p.look().transparency_percent];
  };
  for (const percent of [5, 10, 15, 20, 25, 30, 35, 40]) assert.deepEqual(await after(`transparency_${percent}`, {}), [true, percent]);
  assert.deepEqual(await after('transparency_none', { transparency: true, transparency_percent: 30 }), [false, 30]);
  assert.deepEqual(await after('transparency_toggle', { transparency_percent: 30 }), [true, 30]);
  // Ditto: up from where it was, even if it was switched off, and off at nothing.
  assert.deepEqual(await after('transparency_increase', {}), [true, 19]);
  assert.deepEqual(await after('transparency_decrease', { transparency: true, transparency_percent: 30 }), [true, 25]);
  assert.deepEqual(await after('transparency_decrease', { transparency: true, transparency_percent: 3 }), [false, 3]);
  // Their names are Ditto's.
  const p = await open();
  const names = p.Ditto.shortcuts.commands(p.settings()).filter((c) => ids.includes(c.id)).map((c) => c.name);
  assert.deepEqual(names, ['Set Transparency None', ...[5, 10, 15, 20, 25, 30, 35, 40].map((n) => `Set Transparency ${n}%`), 'Toggle Transparency Enabled', 'Increase Transparency %', 'Decrease Transparency %']);
});

test('"Show In TaskBar" is a command where there is a taskbar', async () => {
  const p = await open({}, { keys: { show_in_taskbar: ['F9'] } });
  await p.press('F9');
  assert.equal(p.look().show_in_taskbar, true);
  const mac = await open({}, { isMac: true, keys: { show_in_taskbar: ['F9'] } });
  await mac.press('F9');
  assert.equal(mac.look().show_in_taskbar, false);
  assert.equal(mac.Ditto.shortcuts.commands(mac.settings()).some((c) => c.id === 'show_in_taskbar'), false);
});

test('the caption goes to the side it is sent to', async () => {
  const p = await open();
  for (const [label, side] of [['Right', 'right'], ['Bottom', 'bottom'], ['Left', 'left']]) {
    await p.choose('Quick Options', 'View Caption Bar On', label);
    assert.deepEqual([p.look().caption, p.attribute('caption')], [side, side]);
    assert.deepEqual(checked(await p.submenu('Quick Options', 'View Caption Bar On')), [label]);
  }
  await p.choose('Quick Options', 'View Caption Bar On', 'Top');
  assert.deepEqual([p.look().caption, p.attribute('caption')], ['top', null]);
});

test('at the caret goes before the other places', async () => {
  const p = await open();
  const ticked = async () => checked(await p.submenu('Quick Options', 'Positioning'));
  assert.deepEqual(await ticked(), ['At Cursor']);
  await p.choose('Quick Options', 'Positioning', 'At Caret');
  assert.deepEqual([p.look().at_caret, p.settings().popup_position, await ticked()], [true, 'at_cursor', ['At Caret']]);
  await p.choose('Quick Options', 'Positioning', 'Centre of Screen');
  assert.deepEqual([p.look().at_caret, p.settings().popup_position, await ticked()], [false, 'center_of_screen', ['Centre of Screen']]);
});

test('rolling up: the button is there for those who use it', async () => {
  assert.equal((await open()).roll().hidden, true);
  assert.equal((await open({ caption_double_click: 'roll_up' })).roll().hidden, false);
  const p = await open();
  await p.choose('Quick Options', 'Auto Roll-up');
  assert.deepEqual([p.look().auto_roll_up, p.roll().hidden], [true, false]);
  p.roll().click();
  await settled();
  assert.deepEqual(p.calls('roll_window').map(([, args]) => args), [{ up: null, leave: false }]);
  await p.emit('window-rolled', true);
  assert.deepEqual([p.attribute('rolled'), p.roll().getAttribute('aria-pressed')], ['', 'true']);
  p.roll().focus();
  await p.emit('window-rolled', false);
  assert.deepEqual([p.attribute('rolled'), p.roll().getAttribute('aria-pressed'), p.document.activeElement === p.search], [null, 'false', true]);
  // One that is rolled up can always be opened again.
  const q = await open();
  await q.emit('window-rolled', true);
  assert.equal(q.roll().hidden, false);
});

test('Esc rolls a window that is kept open up, and the next time it hides it', async () => {
  const p = await open({}, { keep_open_on_blur: true });
  await p.type('clip');
  await p.press('Escape');
  assert.deepEqual([p.search.value, p.calls('roll_window', 'hide_popup').length], ['', 0], 'the search goes first');
  await p.press('Escape');
  assert.deepEqual(p.calls('roll_window', 'hide_popup'), [['roll_window', { up: true, leave: true }]]);
  await p.emit('window-rolled', true);
  p.clear();
  await p.press('Escape');
  assert.deepEqual(p.calls('roll_window', 'hide_popup').map(([c]) => c), ['hide_popup']);
  // One that is not kept open is hidden at once, and a command that hides it does.
  for (const [look, more, key] of [[{ stay_on_deactivate: true }, {}, 'Escape'], [{}, { keep_open_on_blur: true, keys: { force_close_window: ['F9'] } }, 'F9']]) {
    const q = await open(look, more);
    await q.press(key);
    assert.deepEqual(q.calls('roll_window', 'hide_popup').map(([c]) => c), ['hide_popup']);
  }
});

test('a double click on the caption does what was chosen', async () => {
  const done = async (look) => {
    const p = await open(look);
    const event = p.mouse('mousedown', p.titlebar);
    await settled();
    return [event.prevented && event.stopped, p.calls('toggle_keep_open', 'roll_window').map(([c]) => c), !p.document.getElementById('preview').hidden];
  };
  assert.deepEqual(await done({}), [true, ['toggle_keep_open'], false]);
  assert.deepEqual(await done({ caption_double_click: 'roll_up' }), [true, ['roll_window'], false]);
  assert.deepEqual(await done({ caption_double_click: 'description' }), [true, [], true]);
  const p = await open();
  // The release of it would make the window as large as the screen on a Mac.
  assert.equal(p.mouse('mouseup', p.titlebar).stopped, true);
  // A single click drags it, and the buttons on it are buttons.
  for (const [target, init] of [[p.titlebar, { detail: 1 }], [p.titlebar, { button: 2 }], [p.document.getElementById('group-button'), {}], [p.document.getElementById('list'), {}]]) {
    assert.deepEqual([p.mouse('mousedown', target, init).stopped, p.mouse('mouseup', target, init).stopped], [false, false]);
  }
  await settled();
  assert.deepEqual(p.calls('toggle_keep_open', 'roll_window'), []);
});

test('the first ten are numbered from where it was chosen, and keys paste as before', async () => {
  const clips = Array.from({ length: 12 }, (_, i) => clip(i + 1));
  const numbers = async (look, more) => (await open(look, { clips, ...more })).numbers().join(' ').trimEnd();
  assert.equal(await numbers({}), '1 2 3 4 5 6 7 8 9 0');
  assert.equal(await numbers({ first_ten_start: 0 }), '0 1 2 3 4 5 6 7 8 9');
  assert.equal(await numbers({ first_ten_start: 5 }), '5 6 7 8 9 0 1 2 3 4');
  assert.equal(await numbers({ first_ten_start: 13 }), '3 4 5 6 7 8 9 0 1 2');
  // Ditto shows none for a number below nothing.
  assert.equal(await numbers({ first_ten_start: -3 }), '   0 1 2 3 4 5 6');
  assert.equal(await numbers({ first_ten_start: 0 }, { show_quick_paste_numbers: false }), '');
  const p = await open({ first_ten_start: 0 }, { clips });
  await p.press('2', 'ctrl');
  assert.deepEqual(p.calls('paste_clips').map(([, { request }]) => request.ids), [[2]]);
  const q = await open({ first_ten_font_size: 18 });
  assert.deepEqual([q.attribute('first-ten'), q.vars['--first-ten-size']], ['', '18px']);
});

test('a colour is drawn beside a clip that is one', async () => {
  const clips = [clip(1, { description: ' #ff8800; ' }), clip(2, { description: 'orange juice' }), clip(3, { description: 'teal', kind: 'image' }), clip(4, { description: '\tRGB(1, 2, 3)' })];
  const p = await open({ draw_swatches: true }, { clips });
  assert.deepEqual(p.rows().map((r) => (r.querySelector('.swatch') ? r.querySelector('.swatch-ink').style.background : null)), ['rgba(255, 136, 0, 1)', null, null, 'rgba(1, 2, 3, 1)']);
  // The text beside it is shown without what is around it.
  assert.deepEqual(p.rows().map((r) => r.querySelector('.text').textContent), ['#ff8800', 'orange juice', 'teal', 'RGB(1, 2, 3)']);
  const q = await open({}, { clips });
  assert.deepEqual(q.rows().map((r) => r.querySelector('.swatch')), [null, null, null, null]);
  // Also beside those that come when the list is scrolled.
  const r = await open({ draw_swatches: true }, { clips: [clip(1)], more_clips: [clip(2, { description: 'red' })] });
  await r.press('ArrowDown');
  assert.deepEqual(r.rows().map((node) => !!node.querySelector('.swatch')), [false, true]);
});

test('display font', async () => {
  const p = await open({ font_family: 'Some "Font"', font_italic: true });
  assert.deepEqual([p.attribute('clip-font'), p.vars['--clip-font'], p.vars['--clip-font-weight'], p.vars['--clip-font-style']], ['', '"Some \\"Font\\"", var(--font)', 'normal', 'italic']);
  for (const look of [{ font_bold: true }, { font_italic: true }]) {
    const one = await open(look);
    assert.deepEqual([one.attribute('clip-font'), one.vars['--clip-font']], ['', 'var(--font)']);
  }
  const q = await open();
  assert.equal(q.attribute('clip-font'), null);
  await q.choose('Quick Options', 'Select Font');
  const layer = q.document.getElementById('dialog-layer');
  assert.equal(layer.querySelector('h2').textContent, 'Select Font');
  const [list, size, bold, italic] = [layer.querySelector('select'), ...layer.querySelectorAll('input')];
  assert.deepEqual([list.options.map((o) => o.value), list.value, size.value, bold.checked, italic.checked], [['', 'Arial', 'Georgia'], '', '13', false, false]);
  list.value = 'Georgia';
  size.value = '40';
  bold.checked = true;
  layer.querySelectorAll('button').find((b) => b.textContent === 'OK').click();
  await settled();
  assert.equal(layer.hidden, true);
  assert.deepEqual([q.look().font_family, q.look().font_bold, q.look().font_italic, q.settings().font_size], ['Georgia', true, false, 24]);
  assert.deepEqual([q.attribute('clip-font'), q.vars['--clip-font'], q.vars['--clip-font-weight']], ['', '"Georgia", var(--font)', 'bold']);
  // The one in use is there once.
  await q.choose('Quick Options', 'Select Font');
  assert.deepEqual(layer.querySelector('select').options.map((o) => o.value), ['', 'Georgia', 'Arial']);
});

test('scroll bars', async () => {
  const bar = async (look) => (await open(look)).attribute('scroll-bar');
  assert.equal(await bar({}), null);
  assert.equal(await bar({ modern_scroll_bar: false }), 'native');
  assert.equal(await bar({ modern_scroll_bar: false, always_show_scroll_bar: false }), 'native-auto');
});

test('a theme is read from its file when the window opens, and whenever it is shown', async () => {
  const p = await open({ theme: 'Night' });
  assert.deepEqual([p.attribute('file-theme'), p.root.dataset.theme, p.vars['--caption'], p.vars['--ft-odd-rows-bg']], ['', 'dark', '18px', '#222222']);
  // Its buttons can be seen on it.
  assert.deepEqual([p.vars['--ft-caption-right-ink'], p.vars['--ft-caption-right-top-most-ink']], ['#dedede', '#454545']);
  p.themes.Night = { ...p.themes.Night, odd_rows_bg: '#333333' };
  await p.shown();
  assert.equal(p.vars['--ft-odd-rows-bg'], '#333333');
  // Other options do not take the theme's light or dark away.
  await p.choose('Quick Options', 'Show Thumbnails');
  assert.equal(p.root.dataset.theme, 'dark');
  // It is gone: the window is as it is without one.
  delete p.themes.Night;
  await p.shown();
  assert.deepEqual([p.attribute('file-theme'), p.root.dataset.theme, '--caption' in p.vars], [null, 'light', false]);
});

test('a theme that the options show is shown until the window is opened again', async () => {
  const p = await open();
  await p.emit('theme-preview', 'Night');
  await settled();
  assert.deepEqual([p.attribute('file-theme'), p.look().theme], ['', '']);
  await p.emit('theme-preview', 'Day');
  await settled();
  assert.deepEqual([p.root.dataset.theme, p.vars['--ft-odd-rows-bg']], ['light', '#ffffff']);
  await p.shown();
  assert.equal(p.attribute('file-theme'), null);
  // Saved, it stays.
  await p.emit('settings-changed', { ...p.settings(), window: { ...p.look(), theme: 'Day' } });
  await settled();
  assert.equal(p.attribute('file-theme'), '');
  // The answer that was asked for last counts, whichever comes first.
  p.emit('theme-preview', 'Night');
  await p.emit('theme-preview', '');
  await settled();
  assert.equal(p.attribute('file-theme'), null);
});

test('the colours of the caption follow what the window is', async () => {
  const p = await open({ theme: 'Night' });
  assert.deepEqual([p.attribute('top-most'), p.attribute('not-connected')], [null, null]);
  await p.press(' ', 'ctrl');
  assert.equal(p.attribute('top-most'), '');
  await p.emit('capture-changed', true);
  assert.equal(p.attribute('not-connected'), '');
  p.windowListeners.filter(([type]) => type === 'blur').forEach(([, handler]) => handler());
  assert.equal(p.attribute('no-focus'), '');
  p.windowListeners.filter(([type]) => type === 'focus').forEach(([, handler]) => handler());
  assert.equal(p.attribute('no-focus'), null);
});

test('a window that could be seen all the time is left as it is when the hotkey brings it to the front', async () => {
  const p = await open({}, { keep_open_on_blur: true });
  await p.type('clip');
  await p.press('ArrowDown');
  await p.press('F3');
  p.clear();
  await p.shown({ again: true, by_hotkey: true, target_app: 'Notes' });
  assert.deepEqual([p.search.value, p.asked(), p.document.getElementById('preview').hidden], ['clip', [], false]);
  assert.equal(p.rows().findIndex((r) => r.classList.contains('cursor')), 1);
  assert.match(p.document.getElementById('status').textContent, /Notes/);
  // One that was hidden starts anew.
  await p.shown({ again: false, by_hotkey: true, target_app: 'Notes' });
  assert.deepEqual([p.search.value, p.asked().at(-1), p.document.getElementById('preview').hidden], ['', ['main', ''], true]);
});

test('brought to the front, the keyboard goes where it is needed', async () => {
  const focused = async (...keys) => {
    const p = await open({}, { keep_open_on_blur: true });
    for (const key of keys) await p.press(...key);
    p.pass(10);
    const before = p.document.activeElement;
    p.roll().focus();
    await p.shown({ again: true, by_hotkey: true });
    const now = p.document.activeElement;
    return now === p.search ? 'search' : now === p.roll() ? 'left alone' : now === before ? 'editor' : 'elsewhere';
  };
  assert.equal(await focused(), 'search');
  assert.equal(await focused(['F2']), 'editor');
  // Any other dialog has it wherever it was.
  assert.equal(await focused(['F7']), 'left alone');
});

test('a window that stays open says which program a clip would go into', async () => {
  const p = await open({}, { keep_open_on_blur: true });
  await p.emit('popup-target', 'Firefox');
  assert.match(p.document.getElementById('status').textContent, /Firefox/);
  await p.emit('popup-target', null);
  assert.equal(p.document.getElementById('status').textContent, '');
});

test('"Maintain search view": the search is there again, and the list just as it was', async () => {
  const p = await open({ maintain_search_view: true });
  await p.type('clip');
  await p.press('ArrowDown');
  p.clear();
  await p.shown({ by_hotkey: true });
  assert.deepEqual([p.search.value, p.asked()], ['clip', []]);
  assert.equal(p.rows().findIndex((r) => r.classList.contains('cursor')), 1);
  // Without it, it is not.
  const q = await open();
  await q.type('clip');
  q.clear();
  await q.shown({ by_hotkey: true });
  assert.deepEqual([q.search.value, q.asked()], ['', [['main', '']]]);
});

test('"Maintain search view": what Ditto does not keep', async () => {
  const gone = async (before, look = {}) => {
    const p = await open({ maintain_search_view: true, ...look });
    await p.type('clip');
    await before(p);
    p.clear();
    await p.shown({ by_hotkey: true, target_app: 'Work' });
    return [p.search.value, p.asked().at(-1)];
  };
  assert.deepEqual(await gone(async (p) => p.emit('clip-captured', 4)), ['', ['main', '']], 'something was copied');
  assert.deepEqual(await gone(async (p) => p.type('nothing')), ['', ['main', '']], 'nothing was found');
  assert.deepEqual(await gone(async (p) => { p.search.value = 'clip and more'; p.search.fire('input'); }), ['clip and more', undefined], 'typed and not searched for yet');
  assert.deepEqual(await gone(async () => {}, { open_to_active_group: true }), ['', [9, '']], 'another group');
  // Something else was searched for after the copy: that is kept.
  const p = await open({ maintain_search_view: true });
  await p.type('clip');
  await p.emit('clip-captured', 4);
  await p.type('clips');
  await p.shown({});
  assert.equal(p.search.value, 'clips');
});

test('"Maintain search view": a paste does not put the list in another order', async () => {
  const changed = async (look, before) => {
    const p = await open(look);
    await before(p);
    p.clear();
    await p.emit('clips-changed');
    p.pass(100);
    await settled();
    const first = p.asked().length;
    await p.emit('clips-changed');
    p.pass(100);
    await settled();
    return [first, p.asked().length];
  };
  const pasteSearched = async (p) => { await p.type('clip'); await p.press('Enter'); };
  assert.deepEqual(await changed({ maintain_search_view: true }, pasteSearched), [0, 1], 'only the paste itself');
  assert.deepEqual(await changed({}, pasteSearched), [1, 2]);
  assert.deepEqual(await changed({ maintain_search_view: true }, async (p) => p.press('Enter')), [1, 2], 'nothing is searched for');
  assert.deepEqual(await changed({ maintain_search_view: true }, async (p) => p.type('clip')), [1, 2], 'nothing is pasted');
});

/** Into a group, with the menu of groups. */
async function goTo(p, name) {
  p.document.getElementById('group-button').click();
  await settled();
  p.lastMenu().find((i) => i.text && i.text.trim().startsWith(name)).action();
  await settled();
}

test('"Revert to top level group on close"', async () => {
  for (const [revert, where] of [[true, 'main'], [false, 9]]) {
    const p = await open({ revert_to_top_group: revert });
    await goTo(p, 'Work');
    assert.equal(p.group(), 'Work');
    await p.shown({ by_hotkey: true });
    assert.deepEqual(p.asked().at(-1), [where, '']);
  }
});

test('"Open to group same as active exe"', async () => {
  const opened = async (look, payload, before = async () => {}) => {
    const p = await open(look);
    await before(p);
    await p.shown(payload);
    return [p.asked().at(-1)[0], p];
  };
  const on = { open_to_active_group: true };
  const by = { by_hotkey: true, target_app: 'CHROME.EXE' };
  // Capitals make no difference. Of two groups of that name it is the older one.
  assert.equal((await opened(on, by))[0], 5);
  assert.equal((await opened({}, by))[0], 'main');
  assert.equal((await opened(on, { ...by, by_hotkey: false }))[0], 'main', 'from the tray');
  assert.equal((await opened(on, { ...by, target_app: 'Other.exe' }))[0], 'main');
  assert.equal((await opened(on, { ...by, target_app: null }))[0], 'main');
  // The next time it is where it was before.
  const [, p] = await opened(on, by, (q) => goTo(q, 'Work'));
  assert.equal(p.group(), 'chrome.exe');
  await p.shown({ by_hotkey: true, target_app: 'Other.exe' });
  assert.equal(p.group(), 'Work');
  // Unless somebody went elsewhere meanwhile.
  const [, q] = await opened(on, by, (r) => goTo(r, 'Work'));
  await goTo(q, 'All clips');
  await q.shown({ by_hotkey: true, target_app: 'Other.exe' });
  assert.equal(q.group(), 'All clips');
  // Both options: to the top, and from there to the program's group.
  const [, r] = await opened({ ...on, revert_to_top_group: true }, by, (s) => goTo(s, 'Work'));
  assert.equal(r.group(), 'chrome.exe');
  await r.shown({ by_hotkey: true, target_app: 'Other.exe' });
  assert.equal(r.group(), 'All clips');
});
