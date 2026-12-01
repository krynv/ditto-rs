// Tests of ui/window_look-options.js (Options - Quick Paste) on a stand-in page and program.
//   node --test "tests/ui/*.test.mjs"
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { makePage } from './fake-page.mjs';

const settled = async () => { for (let i = 0; i < 3; i++) await new Promise((done) => setImmediate(done)); };
const LOOK = {
  transparency: false, transparency_percent: 14, caption: 'top', caption_double_click: 'always_on_top', auto_roll_up: false, stay_on_deactivate: false,
  theme: '', font_family: '', font_bold: false, font_italic: false, at_caret: false, centre_below: false, ensure_visible: true, draw_swatches: false,
  always_show_scroll_bar: true, modern_scroll_bar: true, first_ten_start: 1, first_ten_font_size: 11, revert_to_top_group: false,
  maintain_search_view: false, open_to_active_group: false, show_in_taskbar: false, hide_taskbar_icon_on_close: true,
};
const THEMES = [{ name: 'Classic', version: 3, author: 'Ditto', notes: '' }, { name: 'Nord', version: 3, author: 'Yaroslav Kargin', notes: 'www.nordtheme.com' }];
const get = (o, path) => path.split('.').reduce((at, key) => at[key], o);
const set = (o, path, value) => { const keys = path.split('.'); get(o, keys.slice(0, -1).join('.') || 'self')[keys.at(-1)] = value; };

/** The options with these values. `changes` are the paths that were changed, in their order. */
async function open(look = {}, { os = 'windows', theme = 'system', popup_position = 'at_cursor', font_size = 13, answers = {} } = {}) {
  const calls = [];
  const page = makePage(['window_look-options.js'], {
    isMac: os === 'macos',
    invoke: async (command, args) => {
      calls.push([command, args]);
      if (command in answers) return answers[command];
      return { window_themes: { themes: THEMES, folder: '/data/Themes' }, system_fonts: ['Arial', 'Georgia'] }[command] ?? null;
    },
  });
  const D = page.Ditto;
  const draft = { theme, popup_position, font_size, window: look ? { ...LOOK, ...look } : undefined };
  draft.self = draft;
  const changes = [];
  const p = { ...page, draft, changes, calls: (name) => calls.filter(([c]) => c === name).map(([, args]) => args), drawn: 0 };
  // What settings.js hands over, as far as it is asked for.
  const row = (path, label, control) => {
    const box = D.el('div', 'row');
    control.dataset.path = path;
    box.append(D.el('span', 'label', label), control);
    return box;
  };
  const control = (path, tag, options) => Object.assign(D.el(tag), options, { value: String(get(draft, path)) });
  p.page = {
    draft, info: { os },
    changed: (path, value) => { changes.push(path); set(draft, path, value); },
    nameAfter: (node, label) => { node.setAttribute('aria-labelledby', label.textContent); return node; },
    section: (title, ...children) => { const box = D.el('section'); box.append(D.el('h2', null, title), ...children.filter(Boolean)); return box; },
    check: (path, label) => row(path, label, Object.assign(control(path, 'input'), { type: 'checkbox', checked: get(draft, path) })),
    number: (path, label, options) => row(path, label, control(path, 'input', options)),
    checkNumber: (flag, label, path, options) => row(flag, label, control(path, 'input', options)),
    select: (path, label, choices) => row(path, label, control(path, 'select', { choices })),
    render: () => { p.drawn += 1; },
  };
  p.sections = () => D.windowOptions.sections(p.page);
  p.show = async (node) => { page.document.body.replaceChildren(node); await settled(); return node; };
  p.theme = async () => p.show(D.windowOptions.theme(p.page));
  p.position = async () => p.show(D.windowOptions.position(p.page));
  p.choose = async (value) => { const list = page.document.body.querySelector('select'); list.value = value; list.fire('change'); await settled(); };
  p.button = (label) => page.document.body.querySelectorAll('button').find((b) => b.textContent === label);
  return p;
}
const values = (node) => node.querySelector('select').options.map((o) => o.value);
const paths = (sections) => sections.map((s) => s.querySelectorAll('[data-path]').map((n) => n.dataset.path));

test('every option has its place, the taskbar where there is one', async () => {
  const p = await open();
  const sections = p.sections();
  assert.deepEqual(sections.map((s) => s.querySelector('h2').textContent), ['Window', 'List of clips', 'Groups']);
  assert.deepEqual(paths(sections), [
    ['window.transparency', 'window.caption', 'window.caption_double_click', 'window.auto_roll_up', 'window.stay_on_deactivate', 'window.ensure_visible', 'window.centre_below', 'window.show_in_taskbar', 'window.hide_taskbar_icon_on_close'],
    ['window.font_bold', 'window.font_italic', 'window.draw_swatches', 'window.always_show_scroll_bar', 'window.modern_scroll_bar', 'window.first_ten_start', 'window.first_ten_font_size'],
    ['window.revert_to_top_group', 'window.open_to_active_group', 'window.maintain_search_view'],
  ]);
  for (const os of ['linux', 'macos']) {
    const there = paths((await open({}, { os })).sections()).flat().includes('window.show_in_taskbar');
    assert.equal(there, os === 'linux', os);
  }
  assert.deepEqual((await open(null)).sections(), []);
  // Nothing is left out: the theme, the place and the font have rows of their own.
  const shown = new Set([...paths(sections).flat(), 'window.transparency_percent', 'window.theme', 'window.at_caret', 'window.font_family'].map((path) => path.split('.')[1]));
  assert.deepEqual([...shown].sort(), Object.keys(LOOK).sort());
});

test('the choices and the limits are those of ditto-core', async () => {
  const p = await open();
  const all = p.sections().flatMap((s) => s.querySelectorAll('[data-path]'));
  const of = (path) => all.find((n) => n.dataset.path === path);
  assert.deepEqual(of('window.caption').choices, [['top', 'Top'], ['right', 'Right'], ['bottom', 'Bottom'], ['left', 'Left']]);
  assert.deepEqual(of('window.caption_double_click').choices, [['always_on_top', 'Toggles Always on Top'], ['roll_up', 'Rolls-up Window'], ['description', 'Toggles Always Show Description']]);
  const rust = readFileSync(new URL('../../crates/ditto-core/src/window_look.rs', import.meta.url), 'utf8');
  const limits = (pattern) => pattern.exec(rust).slice(1).map(Number);
  const given = (path) => [of(path).min, of(path).max];
  assert.deepEqual(given('window.first_ten_font_size'), limits(/FIRST_TEN_FONT_SIZES: [^=]+= (\d+)\.\.=(\d+);/));
  assert.deepEqual(given('window.first_ten_start'), limits(/first_ten_start\.clamp\((-?\d+), (\d+)\)/));
  assert.deepEqual(given('window.transparency'), [0, ...limits(/transparency_percent\.min\((\d+)\);/)]);
});

test('"Theme": the files are beside light and dark', async () => {
  const p = await open();
  const row = await p.theme();
  assert.deepEqual(values(row), ['system', 'light', 'dark', 'file:(Ditto)', 'file:Classic', 'file:Nord']);
  assert.equal(row.querySelector('select').value, 'system');
  assert.deepEqual([p.button('Preview').hidden, p.button('About Theme').hidden], [true, true]);
  await p.choose('file:Nord');
  assert.deepEqual([p.draft.theme, p.draft.window.theme, p.button('Preview').hidden], ['system', 'Nord', false]);
  await p.choose('dark');
  assert.deepEqual([p.draft.theme, p.draft.window.theme, p.button('Preview').hidden], ['dark', '', true]);
  // A window that can be seen shows each of them, and is not opened for it.
  assert.deepEqual(p.calls('preview_theme'), [{ name: 'Nord', show: false }, { name: '', show: false }]);
});

test('"Theme": what is chosen is chosen in the list, whether its file is there or not', async () => {
  for (const [theme, all] of [['Nord', ['file:(Ditto)', 'file:Nord', 'file:Classic']], ['Gone', ['file:(Ditto)', 'file:Gone', 'file:Classic', 'file:Nord']], ['(Ditto)', ['file:(Ditto)', 'file:Classic', 'file:Nord']]]) {
    const row = await (await open({ theme })).theme();
    assert.deepEqual(values(row).slice(3), all);
    assert.equal(row.querySelector('select').value, `file:${theme}`);
  }
  // The program does not answer: there are light and dark.
  const row = await (await open({}, { answers: { window_themes: null } })).theme();
  assert.deepEqual(values(row), ['system', 'light', 'dark', 'file:(Ditto)']);
});

test('"Preview" opens the window, and "About Theme" says what the file says of itself', async () => {
  const p = await open({ theme: 'Nord' });
  await p.theme();
  p.button('Preview').click();
  await settled();
  assert.deepEqual(p.calls('preview_theme'), [{ name: 'Nord', show: true }]);
  const about = p.document.body.querySelector('.hint');
  assert.equal(about.hidden, true);
  p.button('About Theme').click();
  assert.equal(about.hidden, false);
  assert.deepEqual(about.textContent.split('\n'), ['Theme - Nord', 'Version - 3', 'Author - Yaroslav Kargin', 'Notes - www.nordtheme.com', 'Your own theme files go in /data/Themes']);
  p.button('About Theme').click();
  assert.equal(about.hidden, true);
  // Another theme: the words are not about that one.
  p.button('About Theme').click();
  await p.choose('file:Classic');
  assert.equal(about.hidden, true);
});

test('"Open the window": at the caret is one of the places', async () => {
  const p = await open();
  const row = await p.position();
  assert.deepEqual(values(row), ['at_caret', 'at_cursor', 'at_previous_position', 'center_of_screen']);
  assert.equal(row.querySelector('select').value, 'at_cursor');
  await p.choose('at_caret');
  assert.deepEqual([p.draft.window.at_caret, p.draft.popup_position], [true, 'at_cursor']);
  await p.choose('at_previous_position');
  assert.deepEqual([p.draft.window.at_caret, p.draft.popup_position], [false, 'at_previous_position']);
  assert.equal((await (await open({ at_caret: true })).position()).querySelector('select').value, 'at_caret');
});

test('"Display Font" and "Default Font"', async () => {
  const p = await open({ font_family: 'Gone', font_bold: true, font_italic: true }, { font_size: 20 });
  await p.show(p.sections()[1]);
  const list = p.document.body.querySelector('select');
  assert.deepEqual([list.options.map((o) => o.value), list.value], [['', 'Gone', 'Arial', 'Georgia'], 'Gone']);
  await p.choose('Georgia');
  assert.equal(p.draft.window.font_family, 'Georgia');
  // The one in use is there once, whether the system has it or not.
  const q = await open({ font_family: 'Georgia' });
  assert.deepEqual(values(await q.show(q.sections()[1])), ['', 'Georgia', 'Arial']);
  p.button('Default Font').click();
  assert.deepEqual([p.draft.window.font_family, p.draft.window.font_bold, p.draft.window.font_italic, p.draft.font_size, p.drawn], ['', false, false, 13, 1]);
});
