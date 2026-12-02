// Tests of ui/clip_tooltip.js: the tooltip of a clip in the list (Ditto: CQPasteWnd::OnGetToolTipText
// and the list's tooltip) and its three options, on a stand-in page and a stand-in program.
//   node --test "tests/ui/*.test.mjs"
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { makePage } from './fake-page.mjs';

const read = (path) => readFileSync(new URL(`../../${path}`, import.meta.url), 'utf8');
const clip = (id, more = {}) => ({ id, kind: 'text', description: `clip ${id}`, formats: ['text'], created_at: id * 1000, last_used_at: id * 1000 + 500, size_bytes: 1, group_id: null, sticky: false, group_sticky: false, never_auto_delete: false, hotkey: null, quick_paste_text: null, source_app: null, has_thumbnail: false, ...more });
const tick = () => new Promise((done) => setImmediate(done));
const settled = async () => { for (let i = 0; i < 4; i++) await tick(); };
const GROUPS = [{ id: 7, name: 'Work', parent_id: null, clip_count: 1 }, { id: 8, name: 'Letters', parent_id: 7, clip_count: 1 }];
const LIMITS = { lines: 30, chars: 1000, descChars: 500 };

/** The quick-paste window, open on three clips unless others are given. `advanced` are options of the tooltip. */
async function open({ clips = [clip(1), clip(2), clip(3)], groups = GROUPS, found = [], advanced = {}, dates = true, hotkeys = [], ...more } = {}) {
  const calls = [];
  const menus = [];
  const settings = {
    theme: 'light', language: 'en', font_size: 13, lines_per_clip: 2, search_mode: 'contains', search_scopes: {}, find_as_you_type: true, prompt_on_delete: true, show_quick_paste_numbers: true, show_thumbnails: true, keep_open_on_blur: false, ui_zoom: 100, hotkey_activate: '', description_chars: 500,
    network: { friends: [], custom_friends: [] }, scripts: { on_paste: [], on_copy: [] }, quick_paste_keyboard: { keys: {}, double_keystroke_timeout_ms: 350 },
    advanced: { selected_index: 0, tooltip_timeout_ms: -1, tooltip_lines: 30, tooltip_chars: 1000, ...advanced }, ...more,
  };
  let items = clips;
  const program = {
    get_settings: () => settings,
    app_info: () => ({ os: 'windows', can_paste: true, zoom_supported: true, capture_paused: false, hotkey_problems: [] }),
    text_transforms: () => [],
    list_groups: () => groups,
    window_hotkeys: () => hotkeys,
    // `found`: the groups that a search finds, after the clips.
    list_clips: () => ({ items, groups: found, has_more: false, search_error: null }),
    clip_details: ({ id }) => ({ summary: items.find((c) => c.id === id), text: 'text', files: [], formats: [], image: null, image_text: null, html: null, rtf_text: null }),
    // The system's way of writing them, as the program hands it over.
    format_dates: ({ times }) => (dates ? times.map((ms) => `day ${ms}`) : null),
  };
  const page = makePage(['shortcuts.js', 'hotkey_extras.js', 'editor.js', 'editor-tabs.js', 'viewer.js', 'clip-formats.js', 'clip_tooltip.js', 'popup.js'], {
    html: 'index.html',
    invoke: async (command, args) => { calls.push([command, args]); return program[command] ? program[command](args) : null; },
    menu: { Menu: { new: async ({ items: entries }) => { menus.push(entries); return { popup: async () => {}, close: async () => {} }; } } },
  });
  await settled();
  const box = page.document.body.querySelector('.clip-tooltip');
  let moves = 0;
  const p = {
    ...page, settings, box, menus,
    rows: () => page.document.body.querySelectorAll('.clip'),
    list: page.document.getElementById('list'),
    asked: (command) => calls.filter(([c]) => c === command).map(([, args]) => args),
    /** Whether it is shown and what it says: the text and what is under it. */
    shown: () => !box.hidden,
    text: () => (box.querySelector('.tip-text').hidden ? '' : box.querySelector('.tip-text').textContent),
    facts: () => box.querySelector('.tip-facts').textContent,
    /** What screen readers are told of a row besides its text. */
    said: (index) => { const id = p.rows()[index].getAttribute('aria-describedby'); return id ? page.document.getElementById(id).textContent : null; },
    /** The pointer moves onto a row (each move somewhere else on the screen, as a real one is). */
    move: async (index, x = 40, y = 100, more = {}) => {
      moves += 1;
      p.rows()[index].fire('mousemove', { clientX: x, clientY: y, screenX: 2000 + moves, screenY: y, buttons: 0, ...more });
      await settled();
    },
    pass: async (ms) => { page.pass(ms); await settled(); },
    press: async (...key) => { page.key(...key); await settled(); },
    /** Something on the window, as the window itself hears it. */
    window: (type) => page.windowListeners.filter(([t]) => t === type).forEach(([, handler]) => handler({ type })),
    /** The program has other clips now. */
    change: async (next) => { items = next; await page.emit('clips-changed'); page.pass(40); await settled(); },
    menu: async (button) => { menus.length = 0; page.document.getElementById(button).click(); await settled(); return menus[0]; },
  };
  return p;
}

// ---- the text --------------------------------------------------------------------------------------

test('the text and what is under it are put together as Ditto does', async () => {
  const { clipTooltip } = (await open()).Ditto;
  const row = {
    text: 'first\r\n\r\n  second\tline\n\nthird', id: 42, added: '02/12/2026 10:00:00', used: '02/12/2026 11:30:05', neverAutoDelete: true,
    quickPaste: 'qp', hotkey: 'Ctrl+F9 - Global Shortcut Key', sticky: 'Sticky', path: ['Work', 'Letters'],
  };
  const { text, facts, whole } = clipTooltip.compose(row, LIMITS);
  // Empty lines are left out, the facts come after three empty lines and quick paste text after a
  // line feed alone. The path of groups starts with two backslashes.
  assert.equal(whole, 'first\r\n  second\tline\r\nthird\r\n\r\n\r\n\r\nDatabase ID: 42\r\nAdded: 02/12/2026 10:00:00\r\nLast Used: 02/12/2026 11:30:05\r\nNever Auto Delete\nQuick Paste = qp\r\nCtrl+F9 - Global Shortcut Key\r\n - Sticky\r\nGroup Path: \\\\Work\\Letters');
  assert.equal(text, 'first\n  second  line\nthird', 'a tab is drawn as two spaces');
  assert.equal(facts, '\n\n\nDatabase ID: 42\nAdded: 02/12/2026 10:00:00\nLast Used: 02/12/2026 11:30:05\nNever Auto Delete\nQuick Paste = qp\nCtrl+F9 - Global Shortcut Key\n - Sticky\nGroup Path: \\\\Work\\Letters');
  assert.equal(clipTooltip.spoken(facts), 'Database ID: 42, Added: 02/12/2026 10:00:00, Last Used: 02/12/2026 11:30:05, Never Auto Delete, Quick Paste = qp, Ctrl+F9 - Global Shortcut Key, Sticky, Group Path: \\\\Work\\Letters');
  // Only what a clip has is said.
  assert.equal(clipTooltip.compose({ text: 'a', id: 1, added: 'x', used: 'y' }, LIMITS).whole, 'a\r\n\r\n\r\n\r\nDatabase ID: 1\r\nAdded: x\r\nLast Used: y');
  // Without a text the facts start three lines down.
  assert.deepEqual(clipTooltip.compose({ text: '\r\n\r\n', id: 1 }, LIMITS), { text: '', facts: '\n\n\nDatabase ID: 1', whole: '\r\n\r\n\r\nDatabase ID: 1' });
});

test('as many lines as Ditto shows: two more than the option says', async () => {
  const { clipTooltip } = (await open()).Ditto;
  const text = Array.from({ length: 50 }, (_, i) => `line ${i + 1}`).join('\n');
  const lines = (most) => clipTooltip.compose({ text, id: 1 }, { ...LIMITS, lines: most, chars: 100000, descChars: 100000 }).text.split('\n');
  assert.equal(lines(30).length, 32);
  assert.equal(lines(30).at(-1), 'line 32');
  assert.equal(lines(0).length, 2);
  assert.equal(lines(48).length, 50);
  assert.equal(lines(100).length, 50);
});

test('as many characters as Ditto shows: those a description keeps or fewer, with room for the facts', async () => {
  const { clipTooltip } = (await open()).Ditto;
  const data = '\r\nDatabase ID: 1\r\nAdded: A\r\nLast Used: U';
  const cut = (chars, descChars) => clipTooltip.compose({ text: 'x'.repeat(5000), id: 1, added: 'A', used: 'U' }, { lines: 30, chars, descChars });
  // 1000 and 500: the description's 500 and 200 more, of which the facts take theirs.
  assert.equal(cut(1000, 500).text, 'x'.repeat(700 - data.length));
  assert.equal(cut(100, 500).text, 'x'.repeat(300 - data.length));
  assert.equal(cut(0, 500).text.length, 200 - data.length);
  // A text cut in its line has two empty lines under it, not three; the facts are whole.
  assert.ok(cut(1000, 500).facts.startsWith('\n\nDatabase ID: 1\n'));
  assert.ok(cut(1000, 500).whole.endsWith(data));
  // Half of a character is not left at the end.
  const smiles = clipTooltip.compose({ text: '\u{1F600}'.repeat(400), id: 1, added: 'A', used: 'U' }, LIMITS).text;
  assert.doesNotMatch(smiles, /[\ud800-\udbff]$/);
  assert.equal(smiles.length % 2, 0);
});

// ---- in the window -----------------------------------------------------------------------------------

test('resting on a row shows its tooltip after half a second, until something sends it away', async () => {
  const p = await open();
  assert.equal(p.shown(), false);
  await p.move(0, 40, 100);
  await p.pass(499);
  assert.equal(p.shown(), false);
  await p.pass(1);
  assert.equal(p.shown(), true);
  assert.equal(p.text(), 'clip 1');
  assert.equal(p.facts(), '\n\n\nDatabase ID: 1\nAdded: day 1000\nLast Used: day 1500');
  // Below the pointer, by about its height.
  assert.deepEqual([p.box.style.left, p.box.style.top], ['40px', '120px']);
  // With -1 Ditto's stays: it was still there after a minute on Windows.
  await p.pass(120000);
  assert.equal(p.shown(), true);
  p.list.fire('mouseleave', {}, false);
  assert.equal(p.shown(), false);
  // Back on that row it comes again after the same rest.
  await p.move(0, 50, 101);
  await p.pass(499);
  assert.equal(p.shown(), false);
  await p.pass(1);
  assert.equal(p.shown(), true);
  // On another row it comes again.
  await p.move(1, 50, 130);
  await p.pass(500);
  assert.deepEqual([p.shown(), p.text()], [true, 'clip 2']);
});

test('the pointer has to rest, unless it comes from a tooltip that is shown', async () => {
  const p = await open();
  await p.move(0);
  await p.pass(300);
  await p.move(0, 45, 102);
  await p.pass(300);
  assert.equal(p.shown(), false, 'the wait starts again when it moves');
  await p.pass(200);
  assert.equal(p.shown(), true);
  // From one shown to the next row it is quick, even while the pointer moves on.
  await p.move(1, 45, 130);
  assert.equal(p.shown(), false);
  await p.move(1, 46, 131);
  await p.pass(100);
  assert.deepEqual([p.shown(), p.text()], [true, 'clip 2']);
  // Off the rows it is gone and the next one waits again.
  p.list.fire('mouseleave', {}, false);
  assert.equal(p.shown(), false);
  await p.move(2);
  await p.pass(100);
  assert.equal(p.shown(), false);
  await p.pass(400);
  assert.equal(p.shown(), true);
});

test('a key, a button, scrolling and losing the focus put it away', async () => {
  const p = await open();
  const showOn = async (index) => { await p.move(index, 40, 100 + index); await p.pass(500); assert.equal(p.shown(), true, `row ${index}`); };
  await showOn(0);
  await p.press('ArrowDown');
  assert.equal(p.shown(), false);
  // Until the pointer is on another row (Ditto: CancelToolTips).
  await p.move(0, 60, 90);
  await p.pass(1000);
  assert.equal(p.shown(), false);
  await showOn(1);
  p.rows()[1].fire('mousedown', { button: 2 });
  assert.equal(p.shown(), false);
  await showOn(2);
  p.list.fire('scroll', {}, false);
  assert.equal(p.shown(), false);
  // The rows moved under the pointer: when it moves it waits again.
  await p.move(2, 41, 99);
  await p.pass(500);
  assert.equal(p.shown(), true);
  p.window('blur');
  assert.equal(p.shown(), false);
  // A key before it has come keeps it from coming.
  await p.move(0, 30, 80);
  await p.press('a');
  await p.pass(1000);
  assert.equal(p.shown(), false);
  // While a button is held nothing comes (dragging).
  await p.move(1, 30, 120, { buttons: 1 });
  await p.pass(1000);
  assert.equal(p.shown(), false);
});

test('only while the window has the focus, as Ditto\'s', async () => {
  const p = await open();
  p.document.hasFocus = () => false;
  await p.move(0);
  await p.pass(1000);
  assert.equal(p.shown(), false);
  p.document.hasFocus = () => true;
  await p.move(1);
  await p.pass(500);
  assert.equal(p.shown(), true);
});

test('its display time and 0 for none', async () => {
  const p = await open({ advanced: { tooltip_timeout_ms: 1500 } });
  await p.move(0);
  await p.pass(500);
  assert.equal(p.shown(), true);
  await p.pass(1499);
  assert.equal(p.shown(), true);
  await p.pass(1);
  assert.equal(p.shown(), false);
  const off = await open({ advanced: { tooltip_timeout_ms: 0 } });
  await off.move(0);
  await off.pass(5000);
  assert.equal(off.shown(), false);
  // A program that knows nothing of the options: Ditto's defaults.
  const older = await open();
  for (const name of ['tooltip_timeout_ms', 'tooltip_lines', 'tooltip_chars']) delete older.settings.advanced[name];
  await older.move(0);
  await older.pass(500);
  assert.deepEqual([older.shown(), older.text()], [true, 'clip 1']);
  // With Ditto's defaults it stays.
  await older.pass(120000);
  assert.equal(older.shown(), true);
});

test('near the bottom it is above the pointer', async () => {
  const p = await open();
  // The stand-in window is 500 high and the tooltip 20.
  await p.move(0, 40, 490);
  await p.pass(500);
  assert.equal(p.box.style.top, `${490 - 2 - 20}px`);
});

test('what a clip has is said: sticky where the window is and its groups', async () => {
  const clips = [clip(1, { description: 'one\ntwo', never_auto_delete: true, quick_paste_text: 'sig', hotkey: 'Ctrl+F9', sticky: true, group_sticky: false, group_id: 8 })];
  const p = await open({ clips, hotkeys: [{ of: 'clip', id: 1, accelerator: 'Ctrl+F9', global: true }] });
  await p.move(0);
  await p.pass(500);
  assert.equal(p.text(), 'one\ntwo');
  assert.equal(p.facts(), '\n\n\nDatabase ID: 1\nAdded: day 1000\nLast Used: day 1500\nNever Auto Delete\nQuick Paste = sig\nCtrl+F9 - Global Shortcut Key\n - Sticky\nGroup Path: \\\\Work\\Letters');
  // In a group it is the sticky of the group that counts (Ditto: theApp.m_GroupID).
  const inGroup = await open({ clips: [clip(1, { group_id: 7, sticky: false, group_sticky: true })] });
  (await inGroup.menu('group-button')).find((i) => i.text && i.text.trim().startsWith('Work')).action();
  await settled();
  await inGroup.move(0);
  await inGroup.pass(500);
  assert.equal(inGroup.facts(), '\n\n\nDatabase ID: 1\nAdded: day 1000\nLast Used: day 1500\n - Sticky In Group\nGroup Path: \\\\Work');
});

test('screen readers have the facts of every row, the dates asked for once', async () => {
  const p = await open();
  assert.deepEqual([p.said(0), p.said(2)], ['Database ID: 1, Added: day 1000, Last Used: day 1500', 'Database ID: 3, Added: day 3000, Last Used: day 3500']);
  assert.deepEqual(p.asked('format_dates'), [{ times: [1000, 1500, 2000, 2500, 3000, 3500] }]);
  // Drawn again, the rows have them at once and a new clip's are asked for.
  await p.change([clip(4), clip(1), clip(2), clip(3)]);
  assert.equal(p.said(0), 'Database ID: 4, Added: day 4000, Last Used: day 4500');
  assert.deepEqual(p.asked('format_dates').slice(1), [{ times: [4000, 4500] }]);
  assert.equal(p.rows()[0].title, '', 'no tooltip of the browser beside it');
  // A program that cannot write dates: the page does.
  const q = await open({ dates: false });
  assert.equal(q.said(0), `Database ID: 1, Added: ${q.Ditto.formatDate(1000)}, Last Used: ${q.Ditto.formatDate(1500)}`);
});

test('a clip that takes the place of the one under the pointer takes its tooltip away', async () => {
  const p = await open();
  await p.move(0);
  await p.pass(500);
  assert.equal(p.text(), 'clip 1');
  await p.change([clip(5), clip(1), clip(2), clip(3)]);
  assert.equal(p.shown(), false);
  await p.move(0, 41, 101);
  await p.pass(500);
  assert.equal(p.text(), 'clip 5');
  // The same clips drawn again leave it where it is.
  await p.change([clip(5), clip(1), clip(2), clip(3)]);
  assert.equal(p.shown(), true);
});

test('a group that a search found has its name, number, hot key and place', async () => {
  const p = await open({ clips: [clip(1)], found: [GROUPS[1]], hotkeys: [{ of: 'group', id: 8, accelerator: 'F7', global: false }] });
  assert.equal(p.rows().length, 2);
  await p.move(1);
  await p.pass(500);
  // A group has no dates here.
  assert.deepEqual([p.text(), p.facts()], ['Letters', '\n\n\nDatabase ID: 8\nF7\nGroup Path: \\\\Work']);
  assert.equal(p.said(1), 'Database ID: 8, F7, Group Path: \\\\Work');
});

// ---- the options -----------------------------------------------------------------------------------

/** The options window on its Quick Paste page. `advanced` is what the program has of the Advanced options. */
async function options(advanced) {
  const calls = [];
  const settings = {
    theme: 'light', language: 'en', font_size: 13, lines_per_clip: 2, ui_zoom: 100, allow_duplicates: false, max_entries: 500, expire_days: 5, max_clip_bytes: 0, description_chars: 500,
    capture: { text: true, html: true, rtf: true, images: true, files: true }, copy_app_include: '*', copy_app_exclude: '', position_hotkeys: Array(10).fill(''), hotkey_activate: '', hotkey_text_only_paste: '',
    popup_position: 'at_cursor', paste_delay_ms: 120, multi_paste_separator: '[LF]', search_mode: 'contains', search_scopes: {}, quick_paste_keyboard: { keys: {}, double_keystroke_timeout_ms: 350 },
    ...(advanced ? { advanced } : {}),
  };
  const page = makePage(['shortcuts.js', 'shortcuts-options.js', 'copy_paste.js', 'database.js', 'external-editors.js', 'clip_tooltip.js', 'settings.js'], {
    html: 'settings.html',
    invoke: async (command, args) => {
      calls.push([command, args]);
      return {
        get_settings: () => settings,
        app_info: () => ({ os: 'windows', can_paste: true, zoom_supported: false, capture_paused: false, hotkey_problems: [] }),
        image_text_status: () => ({ available: false, detail: '', languages: '' }),
        save_settings: ({ settings: next }) => ({ settings: next, warnings: [] }),
      }[command]?.(args) ?? null;
    },
  });
  for (let i = 0; i < 6; i++) await tick();
  page.document.body.querySelectorAll('button').find((b) => b.dataset.page === 'quick').fire('click');
  for (let i = 0; i < 6; i++) await tick();
  const root = page.document.getElementById('page');
  return {
    root,
    row: (label) => root.querySelectorAll('.row').find((row) => row.textContent.startsWith(label)),
    labels: () => root.querySelectorAll('.row').map((row) => row.textContent),
    save: async () => {
      page.document.getElementById('save').fire('click');
      for (let i = 0; i < 6; i++) await tick();
      return calls.filter(([c]) => c === 'save_settings').at(-1)[1].settings;
    },
  };
}

test('the three options are on the Quick Paste page with Ditto\'s defaults and limits', async () => {
  const o = await options({ selected_index: 0, tooltip_timeout_ms: -1, tooltip_lines: 30, tooltip_chars: 1000 });
  const field = (label) => o.row(label).querySelector('input');
  assert.deepEqual([field('Tooltip display time').value, field('Tooltip display time').min, field('Tooltip display time').max], ['-1', '-1', '32000']);
  assert.ok(o.row('Tooltip display time').textContent.endsWith('ms-1 is the default and 0 turns the tooltips off.'));
  assert.deepEqual([field('Tooltip maximum display lines').value, field('Tooltip maximum display lines').min], ['30', '0']);
  assert.deepEqual([field('Tooltip display characters').value, field('Tooltip display characters').max], ['1000', '100000']);
  // After "Lines per clip", as they follow "Text lines per clip" in Ditto's Advanced options.
  const labels = o.labels();
  const at = (start) => labels.findIndex((l) => l.startsWith(start));
  assert.deepEqual([at('Tooltip display time'), at('Tooltip maximum display lines'), at('Tooltip display characters')], [at('Lines per clip') + 1, at('Lines per clip') + 2, at('Lines per clip') + 3]);
  // What is entered is kept within Ditto's limit and saved.
  const time = field('Tooltip display time');
  time.value = '99999';
  time.fire('change');
  field('Tooltip maximum display lines').value = '12';
  field('Tooltip maximum display lines').fire('change');
  const saved = await o.save();
  assert.deepEqual([saved.advanced.tooltip_timeout_ms, saved.advanced.tooltip_lines, saved.advanced.tooltip_chars], [32000, 12, 1000]);
  // A program that knows nothing of them or of the Advanced options does not show them.
  for (const older of [{ selected_index: 0 }, null]) assert.equal((await options(older)).row('Tooltip'), undefined);
});

test('the pages load it where it finds what it needs', () => {
  const order = (page) => [...read(`ui/${page}`).matchAll(/<script src="([^"]+)"/g)].map((m) => m[1]);
  const index = order('index.html');
  assert.ok(index.indexOf('clip_tooltip.js') > index.indexOf('common.js') && index.indexOf('clip_tooltip.js') < index.indexOf('popup.js'));
  const settings = order('settings.html');
  assert.ok(settings.indexOf('clip_tooltip.js') > settings.indexOf('common.js') && settings.indexOf('clip_tooltip.js') < settings.indexOf('settings.js'));
  assert.ok(read('ui/index.html').includes('<link rel="stylesheet" href="clip_tooltip.css">'));
  // Zoomed with the window: its sizes are in pixels of the page and it stays inside the window.
  const css = read('ui/clip_tooltip.css');
  assert.match(css, /max-width: min\(500px, calc\(100vw - 4px\)\)/);
  assert.match(css, /max-height: calc\(100vh - 4px\)/);
  assert.match(css, /pointer-events: none/);
});
