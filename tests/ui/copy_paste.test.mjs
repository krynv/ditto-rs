// Tests of the options of copying and pasting (ui/copy_paste.js in the pages of ui/settings.js) and
// of the commands Paste new Guid and Paste as Image (ui/popup.js), on a stand-in page and a
// stand-in program:
//   node --test "tests/ui/*.test.mjs"
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { makePage } from './fake-page.mjs';

const read = (path) => readFileSync(new URL(`../../${path}`, import.meta.url), 'utf8');
const tick = () => new Promise((done) => setImmediate(done));
const settle = async () => { for (let i = 0; i < 6; i++) await tick(); };

/** The settings as the app sends them, as far as the pages that are opened here need them. */
const settings = (copyPaste) => ({
  theme: 'light', language: 'en', font_size: 13, lines_per_clip: 2, ui_zoom: 100, allow_duplicates: false, max_entries: 500, expire_days: 5, max_clip_bytes: 0, description_chars: 500,
  capture: { text: true, html: true, rtf: true, images: true, files: true }, copy_app_include: '*', copy_app_exclude: '', position_hotkeys: Array(10).fill(''), hotkey_activate: '', hotkey_text_only_paste: '',
  popup_position: 'at_cursor', paste_delay_ms: 120, multi_paste_separator: '[LF]', search_mode: 'contains', search_scopes: {}, quick_paste_keyboard: { keys: {}, double_keystroke_timeout_ms: 350 },
  ...(copyPaste === undefined ? {} : { copy_paste: copyPaste }),
});
const complete = (more = {}) => ({
  regex_filters: Array.from({ length: 15 }, () => ({ regex: '', process_name: '' })), sound_on_copy: '', allow_back_to_back_duplicates: false, support_all_types: false, ignore_images_from: '',
  paste_string: '^{VKEY86}', copy_string: '^{VKEY67}', cut_string: '^{VKEY88}', program_strings: [], save_multi_pastes: false, update_order_on_ctrl_c: false, slugify_separator: '-', ...more,
});

/** The options window, open on one of its pages. */
async function open(pageName, { copyPaste = complete(), isMac = false, program = {} } = {}) {
  const calls = [];
  const answers = {
    get_settings: () => settings(copyPaste),
    app_info: () => ({ os: isMac ? 'macos' : 'windows', can_paste: true, zoom_supported: false, capture_paused: false, hotkey_problems: [] }),
    image_text_status: () => ({ available: false, detail: '', languages: '' }),
    save_settings: ({ settings: next }) => ({ settings: next, warnings: [] }),
    ...program,
  };
  const page = makePage(['shortcuts.js', 'shortcuts-options.js', 'custom_formats.js', 'copy_paste.js', 'database.js', 'external-editors.js', 'settings.js'], {
    isMac,
    html: 'settings.html',
    invoke: async (command, args) => { calls.push([command, args]); return answers[command] ? answers[command](args) : null; },
  });
  await settle();
  const root = page.document.getElementById('page');
  const p = {
    ...page, root, calls,
    dirty: () => !page.document.getElementById('save').disabled,
    save: async () => { page.document.getElementById('save').fire('click'); await settle(); return calls.filter(([c]) => c === 'save_settings').at(-1)[1].settings.copy_paste; },
    /** The row of a labelled option and the control in it. */
    row: (label) => root.querySelectorAll('.row').find((row) => row.textContent.startsWith(label)),
    box: (label) => p.row(label).querySelector('input'),
    /** The fields below a label of their own, in the order of the page. */
    fields: (label) => root.querySelectorAll('label.field').filter((l) => l.textContent.startsWith(label)).map((l) => l.querySelector('input')),
    button: (label) => root.querySelectorAll('button').filter((b) => b.textContent === label),
    type: (input, value) => { input.value = value; input.fire('input'); },
    heading: (text) => root.querySelectorAll('h2').find((h) => h.textContent === text),
  };
  page.document.body.querySelectorAll('button').find((b) => b.dataset.page === pageName).fire('click');
  await settle();
  return p;
}

test('the options have Ditto\'s words and are where they belong', async () => {
  const general = await open('general');
  for (const label of ['Allow back to back duplicates (if allowing duplicates)', 'Support all types ignoring supported type list (default: false)']) {
    assert.equal(general.box(label).type, 'checkbox', label);
    assert.equal(general.box(label).checked, false, label);
  }
  for (const label of ['Ignore CF_DIB when a clip is detected as text content', 'On copy play the sound']) assert.equal(general.box(label).value, '', label);
  assert.ok(general.heading('Exclude clips by Regular Expressions'));
  // Beside the options they go with.
  const place = (label) => general.root.textContent.indexOf(label);
  assert.ok(place('Allow duplicates') < place('Allow back to back') && place('Allow back to back') < place('Skip copies larger than'));
  assert.ok(place('Supported types') < place('Support all types') && place('Support all types') < place('Text in images'));
  assert.equal(general.dirty(), false, 'opening the page changes nothing');

  const keyboard = await open('keyboard');
  assert.equal(keyboard.box('Update clip order on Ctrl+C').checked, false);
  assert.ok(keyboard.heading('Send custom strokes Per Application'));
  for (const [label, value] of [['Default paste string', '^{VKEY86}'], ['Default copy string', '^{VKEY67}'], ['Default cut string', '^{VKEY88}']]) assert.equal(keyboard.box(label).value, value);
  assert.equal(keyboard.dirty(), false);

  const quick = await open('quick');
  assert.equal(quick.box('Save Multi-Pastes').checked, false);
  assert.equal(quick.box('Slugify Separator (default: -)').value, '-');
  assert.equal(quick.dirty(), false);
});

test('on every system the keys are its own', async () => {
  const p = await open('keyboard', { isMac: true, copyPaste: null });
  assert.ok(p.box('Update clip order on ⌘C'));
  assert.equal(p.box('Default paste string').value, '@{VKEY86}');
  const hint = p.root.querySelectorAll('.hint').find((h) => h.textContent.startsWith('^ stands for Ctrl'));
  assert.ok(hint.textContent.includes('@ for ⌘,') && hint.textContent.includes('{INS} and {F5}') && hint.textContent.includes('{VKEY86} is the key V') && hint.textContent.includes('{DELAY100} waits'), hint.textContent);
  for (const [os, key] of [['windows', 'Win'], ['linux', 'Super']]) {
    const other = await open('keyboard', { program: { app_info: () => ({ os, can_paste: true, zoom_supported: false, capture_paused: false, hotkey_problems: [] }) } });
    assert.ok(other.root.querySelectorAll('.hint').some((h) => h.textContent.includes(`+ for Shift and @ for ${key},`)), os);
  }
  const general = await open('general', { isMac: true });
  assert.ok(general.row('Ignore CF_DIB').textContent.includes('Recommended option is "Microsoft Excel; Microsoft OneNote; Microsoft PowerPoint"'));
  const windows = await open('general');
  assert.ok(windows.row('Ignore CF_DIB').textContent.includes('Case insensitive. Recommended option is "excel.exe; onenote.exe; powerpnt.exe"'));
});

test('what is ticked and entered is saved', async () => {
  const general = await open('general');
  general.box('Allow back to back duplicates').click();
  general.box('Support all types').click();
  general.type(general.box('Ignore CF_DIB'), 'excel.exe');
  general.type(general.box('On copy play the sound'), 'C:\\ding.wav');
  assert.deepEqual(await general.save(), complete({ allow_back_to_back_duplicates: true, support_all_types: true, ignore_images_from: 'excel.exe', sound_on_copy: 'C:\\ding.wav' }));
  assert.equal(general.dirty(), false);

  const keyboard = await open('keyboard');
  keyboard.box('Update clip order on Ctrl+C').click();
  keyboard.type(keyboard.box('Default paste string'), '+{INS}');
  keyboard.type(keyboard.box('Default cut string'), '');
  assert.deepEqual(await keyboard.save(), complete({ update_order_on_ctrl_c: true, paste_string: '+{INS}', cut_string: '' }));

  const quick = await open('quick');
  quick.box('Save Multi-Pastes').click();
  quick.type(quick.box('Slugify Separator (default: -)'), '_');
  assert.deepEqual(await quick.save(), complete({ save_multi_pastes: true, slugify_separator: '_' }));
});

test('there are fifteen filters, which are closed until there is something in them', async () => {
  const p = await open('general');
  const details = p.root.querySelector('.filters');
  assert.equal(details.open, false);
  assert.deepEqual([p.fields('1 Regex').length, p.fields('15 Regex').length, p.fields('16 Regex').length], [1, 1, 0]);
  const inputs = details.querySelectorAll('input');
  assert.equal(inputs.length, 30, 'a pattern and its programs each');
  assert.equal(details.querySelector('.hint').textContent, '');
  p.type(p.fields('2 Regex')[0], '\\d{16}');
  p.type(p.fields('2 Process Name')[0], 'bank.exe; *pay*');
  p.type(p.fields('15 Regex')[0], 'secret.*');
  p.type(p.fields('15 Process Name')[0], 'last');
  assert.equal(details.querySelector('.hint').textContent, '2 of 15');
  const saved = await p.save();
  assert.equal(saved.regex_filters.length, 15);
  assert.deepEqual(saved.regex_filters.map((f, i) => [i + 1, f.regex, f.process_name]).filter(([, r, n]) => r || n), [[2, '\\d{16}', 'bank.exe; *pay*'], [15, 'secret.*', 'last']]);

  const used = await open('general', { copyPaste: complete({ regex_filters: [{ regex: 'x', process_name: '' }, ...complete().regex_filters.slice(1)] }) });
  assert.equal(used.root.querySelector('.filters').open, true);
  assert.equal(used.fields('1 Regex')[0].value, 'x');
});

test('the sound is chosen in a dialog or typed', async () => {
  let chosen = null;
  const p = await open('general', { program: { copy_paste_pick_sound: () => chosen } });
  const [browse] = p.button('Browse…');
  browse.fire('click');
  await settle();
  assert.equal(p.dirty(), false, 'the dialog was closed without a choice');
  chosen = '/System/Library/Sounds/Tink.aiff';
  browse.fire('click');
  await settle();
  assert.equal(p.box('On copy play the sound').value, chosen);
  assert.equal((await p.save()).sound_on_copy, chosen);
  const failing = await open('general', { program: { copy_paste_pick_sound: () => { throw new Error('no dialog'); } } });
  failing.button('Browse…')[0].fire('click');
  await settle();
  assert.match(failing.document.getElementById('toast').textContent, /no dialog/);
});

test('programs with keystrokes of their own are added, changed and deleted', async () => {
  const p = await open('keyboard');
  const rows = () => p.root.querySelectorAll('.program');
  assert.equal(rows().length, 0);
  const add = () => p.root.querySelector('.programs').querySelectorAll('button').find((b) => b.textContent === 'Add');
  add().fire('click');
  assert.equal(rows().length, 1);
  assert.equal(p.document.activeElement, p.fields('Program')[0], 'the keyboard goes to the new one');
  p.type(p.fields('Program')[0], 'cmd.exe');
  p.type(rows()[0].querySelectorAll('input')[1], '% {DELAY100}ep');
  add().fire('click');
  p.type(p.fields('Program')[1], 'putty.exe');
  p.type(rows()[1].querySelectorAll('input')[1], '+{INS}');
  p.type(rows()[1].querySelectorAll('input')[2], '^{INS}');
  p.type(rows()[1].querySelectorAll('input')[3], '+{DEL}');
  const both = [{ program: 'cmd.exe', paste: '% {DELAY100}ep', copy: '', cut: '' }, { program: 'putty.exe', paste: '+{INS}', copy: '^{INS}', cut: '+{DEL}' }];
  assert.deepEqual((await p.save()).program_strings, both);
  assert.deepEqual(rows().map((row) => row.querySelectorAll('input').map((i) => i.value)), both.map((e) => Object.values(e)), 'drawn again as it was saved');

  // Delete: the keyboard goes to the next one and people who do not see it are told.
  rows()[0].querySelector('button').fire('click');
  assert.deepEqual(rows().map((row) => row.querySelector('input').value), ['putty.exe']);
  assert.equal(p.document.activeElement, rows()[0].querySelector('button'));
  assert.ok(p.root.querySelectorAll('p').some((n) => n.attributes.role === 'status' && n.textContent === 'Deleted cmd.exe'));
  rows()[0].querySelector('button').fire('click');
  assert.equal(p.document.activeElement, add());
  assert.deepEqual((await p.save()).program_strings, []);
});

test('no more programs are added than are kept', async () => {
  const many = Array.from({ length: 100 }, (_, i) => ({ program: `p${i}`, paste: '', copy: '', cut: '' }));
  const p = await open('keyboard', { copyPaste: complete({ program_strings: many }) });
  const add = p.root.querySelector('.programs').querySelectorAll('button').find((b) => b.textContent === 'Add');
  assert.equal(add.disabled, true);
  const rust = read('crates/ditto-core/src/copy_paste.rs');
  for (const [name, value] of [['MAX_REGEX_FILTERS', p.Ditto.copyPaste.MAX_REGEX_FILTERS], ['MAX_PROGRAMS', p.Ditto.copyPaste.MAX_PROGRAMS]]) {
    assert.equal(Number(new RegExp(`${name}: usize = (\\d+);`).exec(rust)[1]), value, name);
  }
  const strings = [...rust.matchAll(/"([\^@]\{VKEY\d\d\})"/g)].map((m) => m[1]);
  assert.deepEqual(strings.slice(0, 6), ['^{VKEY86}', '^{VKEY67}', '^{VKEY88}', '@{VKEY86}', '@{VKEY67}', '@{VKEY88}'], 'the defaults of ui/copy_paste.js are those of the app');
});

test('neither a backend that knows nothing of this nor a damaged value breaks the pages', async () => {
  for (const copyPaste of [undefined, null, 'x', [], {}, { regex_filters: 'x', program_strings: 3 }, { regex_filters: [null, { regex: 'a' }], program_strings: [null, { program: 'p' }] }]) {
    for (const name of ['general', 'keyboard', 'quick']) {
      const p = await open(name, { copyPaste });
      assert.equal(p.dirty(), false, `${JSON.stringify(copyPaste)} on ${name}`);
      assert.ok(p.root.querySelectorAll('h1').length, 'the page is there');
    }
  }
  const p = await open('keyboard', { copyPaste: { program_strings: [null, { program: 'p' }] } });
  assert.deepEqual(p.root.querySelectorAll('.program').map((row) => row.querySelectorAll('input').map((i) => i.value)), [['p', '', '', '']]);
});

test('every field has a name', async () => {
  for (const name of ['general', 'keyboard', 'quick']) {
    const p = await open(name, { copyPaste: complete({ program_strings: [{ program: 'cmd.exe', paste: '', copy: '', cut: '' }] }) });
    for (const input of p.root.querySelectorAll('input')) {
      const named = input.attributes['aria-label'] || input.attributes['aria-labelledby'] || (input.closest('label') && input.closest('label').textContent);
      assert.ok(named, `a field without a name on ${name}`);
    }
  }
});

// ---- the quick-paste window ------------------------------------------------------------------

const clip = (id, more = {}) => ({ id, kind: 'text', description: `clip ${id}`, formats: ['text'], created_at: 1, size_bytes: 1, group_id: null, sticky: false, group_sticky: false, never_auto_delete: false, hotkey: null, quick_paste_text: null, source_app: null, has_thumbnail: false, ...more });

async function popup({ keys = {}, clips = [clip(1), clip(2), clip(3, { kind: 'image' })] } = {}) {
  const calls = [];
  const menus = [];
  const all = { ...settings(), keep_open_on_blur: false, scripts: { on_paste: [{ active: true, name: 'Trim', guid: 'g-1' }], on_copy: [] }, quick_paste_keyboard: { keys, double_keystroke_timeout_ms: 350 } };
  const program = {
    get_settings: () => all,
    app_info: () => ({ os: 'windows', can_paste: true, zoom_supported: false, capture_paused: false, hotkey_problems: [] }),
    text_transforms: () => [{ id: 'slugify', label: 'Slugify' }, ...Array.from({ length: 9 }, (_, i) => ({ id: `t${i}`, label: `T${i}` }))],
    list_groups: () => [],
    list_clips: () => ({ items: clips, has_more: false, search_error: null }),
  };
  const page = makePage(['shortcuts.js', 'scripts.js', 'editor.js', 'editor-tabs.js', 'viewer.js', 'clip-formats.js', 'popup.js'], {
    html: 'index.html',
    invoke: async (command, args) => { calls.push([command, args]); return program[command] ? program[command](args) : null; },
    menu: { Menu: { new: async ({ items }) => { menus.push(items); return { popup: async () => {}, close: async () => {} }; } } },
  });
  await settle();
  return { ...page, menus, pasted: () => calls.filter(([c]) => c === 'paste_clips').map(([, { request }]) => [request.ids, request.special, request.transform]), press: async (...key) => { page.key(...key); await settle(); } };
}

test('Special Paste has the two, where Ditto has them', async () => {
  const p = await popup({ keys: { generate_guid: ['Mod+Shift+G'] } });
  await p.press('F10', 'shift');
  const special = p.menus[0].find((item) => item.text === 'Special Paste').items;
  const labels = special.map((item) => (item.item === 'Separator' ? '-' : item.text.split('\t')[0]));
  assert.equal(labels[labels.indexOf('Paste new Guid') - 1], 'T8', 'after the changes of the text');
  assert.deepEqual(labels.slice(labels.indexOf("Paste, Don't Change Clip Order")), ["Paste, Don't Change Clip Order", '-', 'Paste as Image', '-', 'Trim']);
  assert.ok(special.every((item) => item.enabled !== false || /Multiple Images/.test(item.text)), 'both can always be chosen');
  for (const label of ['Paste new Guid', 'Paste as Image']) {
    special.find((item) => item.text && item.text.split('\t')[0] === label).action();
    await settle();
  }
  assert.deepEqual(p.pasted(), [[[1], 'new_guid', null], [[1], 'as_image', null]]);
  const guid = special.find((item) => item.text && item.text.startsWith('Paste new Guid'));
  assert.match(JSON.stringify(guid), /Ctrl\+Shift\+G|CmdOrCtrl\+Shift\+G/i, 'its shortcut is beside it');
});

test('both are commands that keys can be given', async () => {
  const p = await popup({ keys: { generate_guid: ['F8'], paste_as_image: ['F9'] } });
  await p.press('F8');
  await p.press('ArrowDown');
  await p.press('F9');
  await p.press('Enter');
  assert.deepEqual(p.pasted(), [[[1], 'new_guid', null], [[2], 'as_image', null], [[2], null, null]]);
  const K = p.Ditto.shortcuts;
  const command = (id) => K.commands({}).find((c) => c.id === id);
  assert.deepEqual([K.nameOf(command('generate_guid')), K.defaults(command('generate_guid'))], ['Generate GUID', []], 'Ditto gives it no key');
  assert.deepEqual([K.nameOf(command('paste_as_image')), K.defaults(command('paste_as_image'))], ['Paste as Image', []]);
});
