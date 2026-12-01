// The quick-paste window on a stand-in page and a stand-in program, for the tests of what opens over
// or beside it: the editor, Clip Properties, the description.
import { makePage } from './fake-page.mjs';

export const clip = (id, more = {}) => ({ id, kind: 'text', description: `clip ${id}`, formats: ['text'], created_at: 1, size_bytes: 1, group_id: null, sticky: false, group_sticky: false, never_auto_delete: false, hotkey: null, quick_paste_text: null, source_app: null, has_thumbnail: false, ...more });
export const tick = async (times = 3) => { for (let i = 0; i < times; i++) await new Promise((done) => setImmediate(done)); };

/** The window with these clips. `program` answers commands, `settings` and `info` add to what there is. */
export async function openPopup({ isMac = false, clips = [clip(1), clip(2), clip(3)], groups = [], program = {}, settings: more = {}, info = {} } = {}) {
  const calls = [];
  const menus = [];
  const settings = {
    theme: 'light', language: 'en', font_size: 13, lines_per_clip: 2, search_mode: 'contains', search_scopes: {}, find_as_you_type: true, prompt_on_delete: true, show_quick_paste_numbers: true, show_thumbnails: true, keep_open_on_blur: false, ui_zoom: 100, hotkey_activate: '', description_chars: 500,
    network: { friends: [], custom_friends: [] }, scripts: { on_paste: [], on_copy: [] }, quick_paste_keyboard: { keys: {}, double_keystroke_timeout_ms: 350 },
    viewer: { remember_position: false, size_to_content: true, scale_images: true, hide_on_click: true, wrap_text: false, position: null, size: [300, 300], update_description: true, text_editor: '', rtf_editor: '', image_editor: '', save_delay_after_load_seconds: 3, save_delay_after_save_seconds: 3, database_path: '' },
    ...more,
  };
  const details = (id) => ({ summary: clips.find((c) => c.id === id), text: `the text of ${id}`, files: [], formats: [], image: null, image_text: null, html: null, rtf_text: null });
  const answers = {
    get_settings: () => settings,
    app_info: () => ({ os: isMac ? 'macos' : 'windows', can_paste: true, zoom_supported: true, capture_paused: false, hotkey_problems: [], db_path: '/data/history.db', database_problem: null, ...info }),
    text_transforms: () => [],
    list_groups: () => groups,
    update_clip_properties: () => [],
    list_clips: () => ({ items: clips, has_more: false, search_error: null }),
    clip_to_edit: ({ id }) => ({ text: `the text of ${id}`, html: null }),
    edit_clips: ({ ids }) => ({ own: ids.filter((id) => clips.find((c) => c.id === id).kind === 'text'), opened: 0, not_editable: 0, problems: [] }),
    edit_new_clip: () => false,
    new_clip: () => 9,
    clip_details: ({ id }) => details(id),
    save_settings: ({ settings: next }) => { Object.assign(settings, next); return { settings: next, warnings: [] }; },
    ...program,
  };
  const page = makePage(['shortcuts.js', 'editor.js', 'editor-tabs.js', 'viewer.js', 'clip-formats.js', 'database.js', 'popup.js'], {
    isMac,
    html: 'index.html',
    invoke: async (command, args) => { calls.push([command, args]); return answers[command] ? answers[command](args) : null; },
    menu: { Menu: { new: async ({ items }) => { menus.push(items); return { popup: async () => {}, close: async () => {} }; } } },
  });
  await tick();
  const layer = page.document.getElementById('dialog-layer');
  const p = {
    ...page, menus, settings, layer,
    search: page.document.getElementById('search'),
    all: (command) => calls.filter(([c]) => c === command).map(([, args]) => args),
    names: () => calls.map(([c]) => c),
    clear: () => { calls.length = 0; menus.length = 0; },
    dialog: () => (layer.hidden ? '' : layer.querySelector('h2').textContent),
    toast: () => (page.document.getElementById('toast') || { textContent: '' }).textContent,
    press: async (...key) => { const event = page.key(...key); await tick(); return event; },
    /** A key that the stand-in's key() does not know the place of. */
    pressAt: async (code, more = {}) => { (page.document.activeElement || page.document.body).fire('keydown', { key: '?', code, ctrlKey: false, altKey: false, shiftKey: false, metaKey: false, repeat: false, ...more }); await tick(); },
    pass: async (ms) => { page.pass(ms); await tick(); },
    click: async (node, init) => { node.click(init); await tick(); },
    rows: () => page.document.body.querySelectorAll('.clip'),
    body: page.document.getElementById('preview-body'),
    preview: () => !page.document.getElementById('preview').hidden,
  };
  p.clear();
  return p;
}
