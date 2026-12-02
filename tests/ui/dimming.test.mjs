// Ditto lays a quarter of black over a window while a dialog of it is open (CDimWnd). The dialogs it
// does that for in the quick-paste window are dialogs of the window here too. They open over all of
// it in its dialog layer, which is that colour. Those of its Options and Delete Clip Data windows are
// not dialogs here: what they show is shown in the window itself or in the quick-paste window.
//   node --test "tests/ui/*.test.mjs"
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { makePage } from './fake-page.mjs';

const css = (file) => readFileSync(new URL(`../../ui/${file}`, import.meta.url), 'utf8');

/** The declarations of the rule for `selector` in a style sheet, as { property: value }. */
function rule(sheet, selector) {
  const quoted = selector.replace(/[.*+?^${}()|[\]\\]/g, '\\$&');
  const found = new RegExp(`(?:^|\\n)${quoted}\\s*\\{([^}]*)\\}`).exec(sheet);
  assert.ok(found, `${selector} is in the style sheet`);
  return Object.fromEntries(found[1].split(';').map((d) => d.split(':').map((s) => s.trim())).filter(([name]) => name));
}

test("the layer behind a dialog is Ditto's quarter of black, over all of the window", () => {
  // Ditto: SetLayeredWindowAttributes(RGB(0, 0, 0), 64, LWA_ALPHA), over the window's whole rectangle.
  const layer = rule(css('popup.css'), '.dialog-layer');
  assert.deepEqual([layer.position, layer.inset, layer.background], ['fixed', '0', 'rgba(0, 0, 0, 0.25)']);
  // Over the caption, the list, the search and the description; only the short messages are above it.
  const levels = [css('popup.css'), css('window_look.css')].flatMap((sheet) => [...sheet.matchAll(/z-index:\s*(\d+)/g)].map((m) => Number(m[1])));
  assert.deepEqual(levels.filter((level) => level >= Number(layer['z-index'])), [Number(layer['z-index'])]);
  assert.ok(Number(rule(css('common.css'), '.toast')['z-index']) > Number(layer['z-index']));
  // The questions inside the editor and the Delete Clip Data window lay the same over what they are about.
  assert.equal(rule(css('editor-tabs.css'), '.editor-over').background, layer.background);
  assert.equal(rule(css('clip_data.css'), '.layer').background, layer.background);
});

const clip = (id, more = {}) => ({ id, kind: 'text', description: `clip ${id}`, formats: ['text'], created_at: 1, last_used_at: 1, size_bytes: 1, group_id: null, sticky: false, group_sticky: false, never_auto_delete: false, hotkey: null, quick_paste_text: null, source_app: null, has_thumbnail: false, ...more });
const settled = async () => { for (let i = 0; i < 4; i++) await new Promise((done) => setImmediate(done)); };

/** The quick-paste window, open, with a friend to send to. */
async function open() {
  const menus = [];
  const settings = {
    theme: 'light', language: 'en', font_size: 13, lines_per_clip: 2, search_mode: 'contains', search_scopes: {}, find_as_you_type: true, prompt_on_delete: true, show_quick_paste_numbers: true, show_thumbnails: true,
    keep_open_on_blur: false, ui_zoom: 100, hotkey_activate: '', popup_position: 'at_cursor', network: { friends: [{ address: 'pc1' }], custom_friends: [] }, scripts: { on_paste: [], on_copy: [] },
    quick_paste_keyboard: { keys: {}, double_keystroke_timeout_ms: 350 },
    window: { caption: 'top', caption_double_click: 'always_on_top', font_family: '', font_bold: false, font_italic: false, first_ten_start: 1, first_ten_font_size: 11 },
  };
  const clips = [clip(1), clip(2), clip(3)];
  const program = {
    get_settings: () => settings,
    app_info: () => ({ os: 'windows', can_paste: true, zoom_supported: true, capture_paused: false, hotkey_problems: [] }),
    text_transforms: () => [],
    list_groups: () => [],
    list_clips: () => ({ items: clips, has_more: false, search_error: null }),
    clip_details: ({ id }) => ({ summary: clips.find((c) => c.id === id), text: 'text', files: [], formats: [], image: null, image_text: null, html: null, rtf_text: null }),
    system_fonts: () => ['Arial'],
  };
  const page = makePage(['shortcuts.js', 'qr.js', 'copy_buffers.js', 'compare-hooks.js', 'friends.js', 'scripts.js', 'import_export.js', 'clip_tools.js', 'editor.js', 'editor-tabs.js', 'viewer.js', 'clip-formats.js', 'window_look.js', 'popup.js'], {
    html: 'index.html',
    invoke: async (command, args) => (program[command] ? program[command](args) : null),
    menu: { Menu: { new: async ({ items }) => { menus.push(items); return { popup: async () => {}, close: async () => {} }; } } },
  });
  await settled();
  const layer = page.document.getElementById('dialog-layer');
  const choose = async (button, ...path) => {
    menus.length = 0;
    if (button) page.document.getElementById(button).click();
    else page.key('ContextMenu');
    await settled();
    const entry = path.reduce((items, label, i) => {
      const found = items.find((item) => item.text === label);
      assert.ok(found, `${label} is in the menu`);
      return i < path.length - 1 ? found.items : found;
    }, menus[0]);
    entry.action();
    await settled();
  };
  return {
    page, layer, choose,
    press: async (...key) => { page.key(...key); await settled(); },
    dialog: () => (layer.hidden ? '' : layer.querySelector('h2').textContent),
    /** What is behind the layer and cannot be reached while it is there. */
    behind: () => ['.titlebar', '.searchbar', '#list'].map((part) => !!page.document.querySelector(part).inert),
  };
}

test('the quick-paste window is dimmed behind each dialog that Ditto dims it for', async () => {
  // Ditto's CQPasteWnd: NewGroup, OnMenuQuickoptionsFont, DoSetDragFileName, ShowProperties and
  // DoActionPromptSendToFriend. (Its "Move clip to group" dialog is a menu of the groups here.)
  const places = [
    ['New Group', (w) => w.press('F7', 'ctrl')],
    ['Select Font', (w) => w.choose('menu-button', 'Quick Options', 'Select Font')],
    ['Set Drag File Name', (w) => w.press('F4')],
    ['Clip Properties', (w) => w.press('Enter', 'alt')],
    ['Send to Friend', (w) => w.choose(null, 'Send To', 'Prompt For Name')],
  ];
  for (const [title, openIt] of places) {
    const w = await open();
    assert.deepEqual([w.dialog(), w.behind()], ['', [false, false, false]]);
    await openIt(w);
    assert.equal(w.dialog(), title);
    assert.ok(w.layer.classList.contains('dialog-layer'), `${title}: in the layer`);
    assert.deepEqual(w.behind(), [true, true, true], `${title}: the window behind it waits`);
    // The keyboard goes into the dialog a moment after it opens.
    w.page.pass(1);
    await w.press('Escape');
    assert.deepEqual([w.dialog(), w.behind()], ['', [false, false, false]], `${title}: and the window is as it was once it is gone`);
  }
});
