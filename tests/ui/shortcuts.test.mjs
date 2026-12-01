// Tests of ui/shortcuts.js (the shortcuts of the quick-paste window) without a browser and
// without npm packages:
//   node --test "tests/ui/*.test.mjs"
// Key presses are made up the way browsers report them: what the key types (key), where it is on
// the keyboard (code) and the modifiers.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { createRequire } from 'node:module';
import { makePage } from './fake-page.mjs';

const read = (path) => readFileSync(new URL(`../../${path}`, import.meta.url), 'utf8');
const source = read('ui/shortcuts.js');
const i18n = createRequire(import.meta.url)('../../ui/i18n.js');

/** ui/shortcuts.js as it is on a Mac or elsewhere, in English or with the given translator. */
function load(isMac, translator = i18n.createI18n()) {
  const Ditto = { isMac, t: translator.t, i18n: translator };
  new Function('window', source)({ Ditto });
  return Ditto.shortcuts;
}
const mac = load(true);
const win = load(false);
const both = [['mac', mac], ['elsewhere', win]];

/** A key press: press('e', 'KeyE', 'ctrl', 'shift'). AltGr is what Windows makes of it: Ctrl and Alt, and AltGraph. */
function press(key, code, ...mods) {
  const on = (name) => mods.includes(name);
  return {
    key, code,
    ctrlKey: on('ctrl') || on('altgr'), altKey: on('alt') || on('altgr'), shiftKey: on('shift'), metaKey: on('meta'),
    repeat: on('repeat'), isComposing: on('composing'),
    getModifierState: (name) => name === 'AltGraph' && on('altgr'),
  };
}
const F = (n, ...mods) => press(`F${n}`, `F${n}`, ...mods);

const command = (S, id, settings = {}) => S.commands(settings).find((c) => c.id === id);
const ids = (S, settings = {}) => S.commands(settings).map((c) => c.id);
/** Settings in which some commands have other keys: withKeys({ new_clip: ['F8'] }). */
const withKeys = (keys, more = {}) => ({ ...more, quick_paste_keyboard: { keys, double_keystroke_timeout_ms: 350 } });

/** The command a key press carries out with these settings, as popup.js asks for it. */
function commandFor(S, event, settings = {}) {
  const matcher = S.createMatcher();
  matcher.load(settings);
  const found = matcher.press(S.pressOf(event), event.repeat);
  return found && found.run;
}

// ---- the commands --------------------------------------------------------------------------

test('every command has an id of its own, a name and keys that can be used', () => {
  for (const [system, S] of both) {
    const all = S.commands({});
    assert.ok(all.length >= 110, `${all.length} commands`);
    assert.equal(new Set(all.map((c) => c.id)).size, all.length, 'no id twice');
    assert.equal(new Set(all.map((c) => S.nameOf(c))).size, all.length, 'no name twice');
    for (const c of all) {
      assert.match(c.id, /^[a-z0-9_]+$/);
      assert.ok(S.nameOf(c).trim(), c.id);
      const keys = S.defaults(c);
      assert.ok(keys.length <= S.MAX_KEYS, `${c.id} has ${keys.length} default keys`);
      assert.ok(keys.every(Boolean), `${system}: ${c.id} has a default that cannot be used: ${c.keys}`);
      assert.equal(new Set(keys).size, keys.length, `${c.id}: no key twice`);
      assert.deepEqual(keys, keys.map(S.clean), 'written the way it is kept');
    }
  }
});

test('the commands have the names Ditto gives them', () => {
  const names = ids(win).map((id) => win.nameOf(command(win, id)));
  for (const name of [
    'View Full Description', 'Next Full Description', 'Previous Full Description', 'Show Context Menu', 'Show System Context Menu', 'New Group',
    'New Group Selection', 'Close Window', 'Force Close Window', 'View Groups', 'New Clip', 'Edit Clip', 'Cancel Filter', 'Toggle Show Persistent',
    'Paste Selected', 'Delete Selected', 'Clip Properties', 'Paste Selected Plain Text', 'Move Clip To Group', 'Compare Selected Clips',
    'Select Left File For Compare', 'Select Right File And Do Compare', 'Export To QR Code', 'Save Current Clipboard', 'Move Clip Up', 'Move Clip Down',
    'Move Clip Top', 'Move Clip Last', 'Paste Upper Case', 'Paste Capitalise', 'Paste Typoglycaemia', 'Send to friend 1', 'Send to friend 15',
    'Paste Position 1', 'Paste Position 10', 'Paste Position 10 Plain Text Only', 'Option - Show text for first ten copy hot keys', 'Make Top Sticky Clip',
    'Paste Add Current Time', 'Prompt send to friend', 'Toggle clipboard connection', 'Move Selection Up', 'Toggle Search Method',
    "Paste, Don't Change Clip Order", 'Paste, Trim White Space', 'Paste, Posixify Paths', 'Slugify', 'Invert Case', 'Copy Selection', 'Refresh List',
    'Paste CamelCase', 'Paste Multiple Images Vertically',
  ]) assert.ok(names.includes(name), name);
  // The "…" of a menu entry is not part of a command's name.
  assert.equal(win.nameOf(command(win, 'options')), 'Options');
  assert.equal(win.nameOf(command(win, 'save_to_file')), 'Save To File');
});

test('every Special Paste of the program is a command', () => {
  const rust = read('crates/ditto-core/src/transform.rs');
  const ids = [...rust.slice(0, rust.indexOf('pub fn label')).matchAll(/^\s+([A-Z][A-Za-z]+),$/gm)].map((m) => m[1].replace(/(?<!^)[A-Z]/g, (c) => `_${c}`).toLowerCase());
  assert.ok(ids.includes('upper_case') && ids.includes('posixify_paths'), ids.join());
  assert.deepEqual(win.commands({}).filter((c) => c.transform).map((c) => c.transform).sort(), [...new Set(ids)].sort());
});

test('a name is shown in the language of the interface', async () => {
  const data = JSON.parse(read('ui/lang/de.json'));
  const german = i18n.createI18n({ loadCatalogue: async () => data });
  await german.setLanguage('de');
  const S = load(false, german);
  assert.equal(S.nameOf(command(S, 'edit_clip')), german.t('Edit Clip'));
  assert.notEqual(S.nameOf(command(S, 'edit_clip')), 'Edit Clip');
  assert.equal(S.nameOf(command(S, 'options')), german.t('Options…').replace('…', ''));
  // Marks that steer the direction of text may stand after the "…": they stay.
  const hebrew = { ...german, t: (text) => (text === 'Options…' ? 'אפשרויות…\u200f' : text) };
  const H = load(false, hebrew);
  assert.equal(H.nameOf(command(H, 'options')), 'אפשרויות\u200f');
});

test('the ticked paste scripts are commands, after all others', () => {
  const settings = { scripts: { on_paste: [
    { active: true, name: 'Trim', guid: 'aaaa-1' }, { active: false, name: 'Off', guid: 'bbbb-2' }, { active: true, name: '  ', guid: 'cccc-3' },
    { active: true, name: 'no guid' }, null, 'damaged',
  ], on_copy: [{ active: true, name: 'Copy', guid: 'dddd-4' }] } };
  const all = win.commands(settings);
  assert.deepEqual(all.slice(win.commands({}).length).map((c) => [c.id, c.script, win.nameOf(c)]), [
    ['paste_script:aaaa-1', 'aaaa-1', 'Paste Script: Trim'],
    ['paste_script:cccc-3', 'cccc-3', 'Paste Script: Script without a name'],
  ]);
  assert.deepEqual(win.keysOf(settings, all.at(-1)), []);
  const assigned = { ...settings, quick_paste_keyboard: win.assign(settings, all.at(-1), ['Mod+Alt+T']) };
  assert.equal(commandFor(win, press('t', 'KeyT', 'ctrl', 'alt'), assigned), 'paste_script:cccc-3');
  for (const scripts of [undefined, null, 'x', { on_paste: 'x' }, { on_paste: null }]) assert.equal(win.commands({ scripts }).length, win.commands({}).length);
});

// ---- today's keys --------------------------------------------------------------------------

test('the keys from before there was a choice still do what they did', () => {
  for (const [system, S] of both) {
    const main = system === 'mac' ? 'meta' : 'ctrl';
    const expect = (event, id) => assert.equal(commandFor(S, event), id, `${system}: ${S.pressOf(event)}`);
    expect(press('e', 'KeyE', main), 'edit_clip');
    expect(press('n', 'KeyN', main), 'new_clip');
    expect(press('g', 'KeyG', main), 'view_groups');
    expect(press('a', 'KeyA', main), 'select_all');
    expect(press('c', 'KeyC', main), 'copy_selection');
    expect(press('C', 'KeyC', main, 'shift'), 'copy_selection_plain_text');
    expect(press(',', 'Comma', main), 'options');
    expect(press('f', 'KeyF', main), 'go_to_search');
    expect(F(2), 'edit_clip');
    expect(F(2, main), 'compare_selected_clips');
    expect(F(3), 'view_full_description');
    expect(F(3, 'shift'), 'view_full_description');
    expect(F(5), 'refresh_list');
    expect(F(7), 'new_group_selection');
    expect(F(7, main), 'new_group');
    expect(F(10, 'shift'), 'show_context_menu');
    expect(press('Enter', 'Enter', 'shift'), 'paste_selected_plain_text');
    expect(press('Enter', 'NumpadEnter', 'shift'), 'paste_selected_plain_text');
    expect(press('Enter', 'Enter', 'alt'), 'clip_properties');
    expect(press('Delete', 'Delete', 'shift'), 'delete_selected');
    expect(press('Backspace', 'Backspace', main), 'delete_selected');
    // Ctrl+Space on every system, also on a Mac: ⌘Space is Spotlight there.
    expect(press(' ', 'Space', 'ctrl'), 'toggle_show_persistent');
    // The letters with Caps Lock on.
    expect(press('E', 'KeyE', main), 'edit_clip');
  }
});

test('Ctrl or ⌘ with a digit pastes the first ten clips, with Shift as plain text', () => {
  for (const [system, S] of both) {
    for (let n = 0; n <= 9; n += 1) {
      const id = `paste_position_${n || 10}`;
      for (const mods of [['ctrl'], ['meta'], ['ctrl', 'meta']]) {
        assert.equal(commandFor(S, press(String(n), `Digit${n}`, ...mods)), id, `${system} ${mods} ${n}`);
        assert.equal(commandFor(S, press(String(n), `Numpad${n}`, ...mods)), id, `${system} ${mods} Num ${n}`);
        assert.equal(commandFor(S, press('!', `Digit${n}`, ...mods, 'shift')), `${id}_plain_text`);
        // With Num Lock off the keypad types End, ↓ and so on.
        assert.equal(commandFor(S, press('End', `Numpad${n}`, ...mods)), id);
        assert.equal(commandFor(S, press(String(n), `Digit${n}`, ...mods, 'alt')), null);
      }
    }
  }
});

test('a digit with the other modifier key can be given to another command', () => {
  // ⌃1 on a Mac is the same as ⌘1, until it is assigned.
  const settings = withKeys({ new_clip: ['Ctrl+1'] });
  assert.equal(commandFor(mac, press('1', 'Digit1', 'ctrl'), settings), 'new_clip');
  assert.equal(commandFor(mac, press('1', 'Digit1', 'meta'), settings), 'paste_position_1');
  // Elsewhere Ctrl is the only one of the two: the last command in Ditto's order has the keys.
  assert.equal(commandFor(win, press('1', 'Digit1', 'ctrl'), settings), 'paste_position_1');
});

test('keys that are no shortcut are left alone', () => {
  for (const [, S] of both) {
    for (const event of [
      press('e', 'KeyE'), press('E', 'KeyE', 'shift'), press('1', 'Digit1'), press(' ', 'Space'), press('Enter', 'Enter'), press('Escape', 'Escape'),
      press('ArrowDown', 'ArrowDown'), press('Tab', 'Tab'), press('Delete', 'Delete'), press('Backspace', 'Backspace'), press('End', 'Numpad1'),
      press('1', 'Numpad1'), press('Control', 'ControlLeft', 'ctrl'), press('Meta', 'MetaLeft', 'meta'), press('AudioVolumeUp', 'AudioVolumeUp'),
      press('CapsLock', 'CapsLock'), press('Dead', 'Equal'), press('Unidentified', ''), press(undefined, undefined), press('', ''),
    ]) assert.equal(commandFor(S, event), null, JSON.stringify(event.key));
  }
});

test('while an input method is composing, no key is a shortcut', () => {
  for (const [, S] of both) {
    assert.equal(S.pressOf(press('Process', 'KeyE', 'ctrl')), '');
    assert.equal(S.pressOf(press('e', 'KeyE', 'ctrl', 'composing')), '');
  }
});

// ---- keyboard layouts ----------------------------------------------------------------------

test('a letter is the letter the keyboard types, wherever its key is', () => {
  for (const [system, S] of both) {
    const main = system === 'mac' ? 'meta' : 'ctrl';
    const name = (event) => S.pressOf(event);
    // French: A is where Q is on a US keyboard, the comma where M is.
    assert.equal(name(press('a', 'KeyQ', main)), 'Mod+A');
    assert.equal(commandFor(S, press(',', 'KeyM', main)), 'options');
    assert.equal(name(press('m', 'Semicolon', main)), 'Mod+M');
    // German: Z and Y have changed places.
    assert.equal(name(press('z', 'KeyY', main)), 'Mod+Z');
    assert.equal(name(press('ö', 'Semicolon', main)), 'Mod+Ö');
    assert.equal(name(press('ß', 'Minus', main)), 'Mod+ß');
    // Dvorak: E is where D is, the full stop where E is.
    assert.equal(commandFor(S, press('e', 'KeyD', main)), 'edit_clip');
    assert.equal(name(press('.', 'KeyE', main)), 'Mod+.');
    // Nordic and Spanish letters.
    assert.equal(name(press('å', 'BracketLeft', main)), 'Mod+Å');
    assert.equal(name(press('ñ', 'Semicolon', main)), 'Mod+Ñ');
    // Turkish: ı and i are two letters, and both are I when they are capitals.
    assert.equal(name(press('ı', 'KeyI', main)), 'Mod+I');
    assert.equal(name(press('i', 'Quote', main)), 'Mod+I');
  }
});

test('with another alphabet the place of the key counts', () => {
  for (const [system, S] of both) {
    const main = system === 'mac' ? 'meta' : 'ctrl';
    // Ukrainian, Greek, Hebrew, Arabic, Persian, Bulgarian, Georgian, Thai, Korean, Japanese kana.
    for (const letter of ['у', 'ε', 'ק', 'ث', 'ص', 'е', 'ე', 'ำ', 'ㄷ', 'い']) {
      if (/^\p{L}$/u.test(letter)) assert.equal(commandFor(S, press(letter, 'KeyE', main)), 'edit_clip', letter);
    }
    // Keys that type two letters (Arabic) or a sign that goes with a letter (Thai, Hindi).
    assert.equal(S.pressOf(press('لا', 'KeyB', main)), 'Mod+B');
    assert.equal(S.pressOf(press('\u0e31', 'KeyY', main)), 'Mod+Y');
    assert.equal(S.pressOf(press('\u093e', 'KeyE', main)), 'Mod+E');
    assert.equal(commandFor(S, press('б', 'Comma', main)), 'options');
    assert.equal(S.pressOf(press('х', 'BracketLeft', main)), 'Mod+[');
    assert.equal(S.pressOf(press('У', 'KeyE', main, 'shift')), 'Mod+Shift+E');
  }
});

test('a digit is the key where the digit is', () => {
  for (const [, S] of both) {
    // French: the row types & é " without Shift. Czech: + ě š. Persian and Arabic digits.
    for (const typed of ['&', '+', '۱', '١', '1', '!']) assert.equal(commandFor(S, press(typed, 'Digit1', 'ctrl')), 'paste_position_1', typed);
    assert.equal(S.pressOf(press('é', 'Digit2', 'alt')), 'Alt+2');
  }
});

test('Option changes what a key types on a Mac, not which key it is', () => {
  // QWERTY: ⌥⌘E is a dead key, ⌥⌘O types ø, ⌥⌘1 types ¡, ⌥⌘, types ≤.
  assert.equal(mac.pressOf(press('Dead', 'KeyE', 'meta', 'alt')), 'Mod+Alt+E');
  assert.equal(mac.pressOf(press('ø', 'KeyO', 'meta', 'alt')), 'Mod+Alt+O');
  assert.equal(mac.pressOf(press('¡', 'Digit1', 'meta', 'alt')), 'Mod+Alt+1');
  assert.equal(mac.pressOf(press('≤', 'Comma', 'meta', 'alt')), 'Mod+Alt+,');
  assert.equal(mac.pressOf(press('\u00a0', 'Space', 'meta', 'alt')), 'Mod+Alt+Space');
  // German: ⌥⌘L types @.
  assert.equal(mac.pressOf(press('@', 'KeyL', 'meta', 'alt')), 'Mod+Alt+L');
  // French: the key labelled A is where Q is. WebKit's keyCode knows the letter.
  assert.equal(mac.pressOf({ ...press('æ', 'KeyQ', 'meta', 'alt'), keyCode: 65 }), 'Mod+Alt+A');
  // keyCode is asked about letters only: 18 is Option itself, 188 the comma, 13 Enter.
  assert.equal(mac.pressOf({ ...press('Alt', 'AltLeft', 'alt'), keyCode: 18 }), '');
  assert.equal(mac.pressOf({ ...press('≤', 'Comma', 'meta', 'alt'), keyCode: 188 }), 'Mod+Alt+,');
  assert.equal(mac.pressOf({ ...press('Enter', 'Enter', 'alt'), keyCode: 13 }), 'Alt+Enter');
  // Elsewhere Alt changes nothing, and the letter is the one that is typed.
  assert.equal(win.pressOf(press('a', 'KeyQ', 'ctrl', 'alt')), 'Mod+Alt+A');
});

test('AltGr types characters and is never part of a shortcut', () => {
  const settings = withKeys({ new_clip: ['Mod+Alt+E'], edit_clip: ['Mod+Alt+Q'] });
  // German and Polish: AltGr+E, AltGr+Q. Windows says that Ctrl and Alt are down.
  for (const [typed, code] of [['€', 'KeyE'], ['ę', 'KeyE'], ['@', 'KeyQ'], ['e', 'KeyE']]) {
    assert.equal(commandFor(win, press(typed, code, 'altgr'), settings), null, typed);
  }
  assert.equal(commandFor(win, press('e', 'KeyE', 'ctrl', 'alt'), settings), 'new_clip');
  // A key that types nothing is not AltGr's business.
  assert.equal(win.pressOf(press('F5', 'F5', 'altgr')), 'Mod+Alt+F5');
});

test('dead keys are taken for the key at their place', () => {
  for (const [system, S] of both) {
    const main = system === 'mac' ? 'meta' : 'ctrl';
    assert.equal(S.pressOf(press('Dead', 'Backquote', main)), 'Mod+`');
    assert.equal(S.pressOf(press('Unidentified', 'KeyK', main)), 'Mod+K');
    assert.equal(S.pressOf(press('Dead', 'IntlBackslash', main)), '');
  }
});

test('keys of the keypad', () => {
  for (const [system, S] of both) {
    const main = system === 'mac' ? 'meta' : 'ctrl';
    assert.equal(S.pressOf(press('+', 'NumpadAdd', main)), 'Mod+NumAdd');
    assert.equal(S.pressOf(press('/', 'NumpadDivide', 'alt')), 'Alt+NumDivide');
    assert.equal(S.pressOf(press(',', 'NumpadDecimal', main)), 'Mod+NumDecimal');
    // Num Lock off.
    assert.equal(S.pressOf(press('Delete', 'NumpadDecimal', 'shift')), 'Shift+Delete');
    assert.equal(S.pressOf(press('End', 'Numpad1', 'shift')), 'Shift+End');
    assert.equal(S.pressOf(press('1', 'Numpad1', 'alt')), 'Alt+Num1');
  }
});

test('the plus and the space bar have names, as both divide what is written', () => {
  for (const [system, S] of both) {
    const main = system === 'mac' ? 'meta' : 'ctrl';
    assert.equal(S.pressOf(press('+', 'BracketRight', main)), 'Mod+Plus');
    assert.equal(S.pressOf(press('+', 'Equal', main, 'shift')), 'Mod+Shift+Plus');
    assert.equal(S.pressOf(press(' ', 'Space', main)), 'Mod+Space');
    for (const keys of ['Mod+Plus', 'Mod+Space']) assert.equal(S.presses(keys)[0].text, keys);
    assert.equal(S.clean('Mod+K Plus'), 'Mod+K Plus');
    assert.equal(S.clean('Mod+K Space'), 'Mod+K Space');
  }
});

// ---- reading what is written ---------------------------------------------------------------

test('a shortcut is kept the same way however its modifiers are ordered', () => {
  for (const [given, kept] of [
    ['Shift+Mod+E', 'Mod+Shift+E'], ['Mod+e', 'Mod+E'], ['Alt+Shift+F5', 'Alt+Shift+F5'], ['Mod+Mod+E', 'Mod+E'], ['Mod+K Mod+C', 'Mod+K Mod+C'],
    ['Mod+K C', 'Mod+K C'], ['Mod+k shift', ''], ['Mod+ö', 'Mod+Ö'], ['Mod+,', 'Mod+,'], ['Mod+K Enter', 'Mod+K Enter'], ['F24', 'F24'], ['F25', ''],
  ]) for (const [, S] of both) assert.equal(S.clean(given), kept, given);
  assert.equal(mac.clean('Ctrl+E'), 'Ctrl+E');
  assert.equal(win.clean('Ctrl+E'), 'Mod+E');
  assert.equal(mac.clean('Super+E'), 'Mod+E');
  assert.equal(win.clean('Super+E'), 'Super+E');
  assert.equal(mac.clean('Shift+Alt+Mod+Ctrl+E'), 'Mod+Ctrl+Alt+Shift+E');
});

test('text that is no shortcut is not taken for one', () => {
  const texts = [
    '', ' ', '+', '++', 'Mod', 'Mod+', '+E', 'Mod++E', 'Mod+Mod', 'mod+E', 'Cmd+E', 'Ctrl+', 'Mod+EE', 'Mod+KeyE', 'Mod+Esc', 'E', 'Shift+E', 'Mod+E ', ' Mod+E',
    'Mod+E  F2', 'Mod+E Mod+F Mod+G', 'Mod+K Shift', 'Mod+\u0000', 'Mod+\n', 'Mod+\u200f', 'Mod+😀x', 'Mod+' + 'x'.repeat(100), `${'Mod+'.repeat(40)}E`,
    'constructor', '__proto__', 'Mod+__proto__', 'toString',
  ];
  for (const [, S] of both) {
    for (const text of texts) assert.equal(S.clean(text), '', JSON.stringify(text));
    for (const value of [undefined, null, 1, true, {}, [], ['Mod+E'], () => 'Mod+E', Symbol.iterator, 10n]) assert.equal(S.clean(value), '');
  }
});

test('made-up text never makes it fall over, and what it takes it keeps as it is', () => {
  const pieces = ['Mod', 'Ctrl', 'Alt', 'Shift', 'Super', '+', ' ', 'E', 'e', '1', 'Num1', 'F5', 'Enter', 'Space', 'Plus', ',', 'ö', 'я', '\u0000', '😀', '\ud800', '%', '$&', '\\'];
  let seed = 20261130;
  const random = (n) => { seed = (Math.imul(seed, 1664525) + 1013904223) >>> 0; return (seed >>> 8) % n; };
  let taken = 0;
  for (let i = 0; i < 20000; i += 1) {
    const text = Array.from({ length: random(9) }, () => pieces[random(pieces.length)]).join('');
    for (const [, S] of both) {
      const kept = S.clean(text);
      if (!kept) continue;
      taken += 1;
      assert.equal(S.clean(kept), kept, text);
      assert.ok(S.display(kept), kept);
      assert.ok(S.spoken(kept), kept);
      assert.equal(typeof S.accelerator(kept), 'string');
      S.problem(kept.split(' ')[0]);
      S.editing(kept);
    }
  }
  assert.ok(taken > 200, `only ${taken} were shortcuts`);
});

test('every key press that can be recorded is read back as itself', () => {
  for (const [, S] of both) {
    for (const mods of [['ctrl'], ['meta'], ['ctrl', 'shift'], ['alt', 'meta'], ['ctrl', 'alt', 'shift', 'meta']]) {
      for (const [key, code] of [['e', 'KeyE'], ['E', 'KeyE'], ['1', 'Digit1'], ['1', 'Numpad1'], ['ö', 'Semicolon'], ['?', 'Slash'], ['F12', 'F12'], ['Enter', 'Enter'], [' ', 'Space'], ['Insert', 'Insert'], ['*', 'NumpadMultiply'], ['<', 'IntlBackslash']]) {
        const text = S.pressOf(press(key, code, ...mods));
        assert.ok(text, `${mods} ${key}`);
        assert.equal(S.presses(text)[0].text, text);
      }
    }
  }
});

// ---- fixed keys ----------------------------------------------------------------------------

test('the keys one must be able to rely on cannot be assigned', () => {
  for (const [system, S] of both) {
    for (const keys of [
      'Enter', 'Escape', 'Tab', 'Shift+Tab', 'Mod+Tab', 'ArrowUp', 'ArrowDown', 'Shift+ArrowUp', 'Shift+ArrowDown', 'ArrowLeft', 'Mod+ArrowRight', 'Shift+ArrowLeft',
      'PageUp', 'Shift+PageDown', 'Home', 'End', 'Mod+Home', 'Mod+Shift+End', 'Backspace', 'Shift+Backspace', 'Delete', 'Mod+V', 'Mod+X', 'Mod+Z', 'Mod+Shift+Z',
      'Shift+Insert', 'ContextMenu', 'Mod+ContextMenu', 'Mod+Plus', 'Mod+=', 'Mod+-', 'Mod+_', 'Mod+Shift+Plus', 'Mod+NumAdd', 'Mod+NumSubtract', 'Alt+Space',
      // Typing.
      'E', 'Shift+E', '1', 'Shift+1', 'Num1', 'Space', 'Shift+Space', ',', 'Plus', 'Ö', 'Shift+?', 'NumAdd', 'Alt+Num1',
    ]) {
      assert.equal(S.clean(keys), '', `${system}: ${keys}`);
      assert.ok(S.problem(keys), `${system}: ${keys} is refused with a reason`);
    }
    for (const keys of ['Mod+E', 'F2', 'Shift+F2', 'Alt+Enter', 'Mod+Enter', 'Shift+Enter', 'Shift+Escape', 'Alt+ArrowUp', 'Mod+ArrowDown', 'Mod+Backspace', 'Shift+Delete', 'Insert', 'Mod+Alt+Plus', 'Mod+Space', 'Pause']) {
      assert.equal(S.clean(keys), keys, `${system}: ${keys}`);
      assert.equal(S.problem(keys), '');
    }
  }
  // Option types characters on a Mac; elsewhere Alt does not. Ctrl+Y is "redo", but not on a Mac.
  for (const keys of ['Alt+E', 'Alt+Shift+E', 'Alt+1', 'Alt+,']) {
    assert.equal(mac.clean(keys), '', keys);
    assert.equal(win.clean(keys), keys);
  }
  assert.equal(mac.clean('Ctrl+Alt+E'), 'Ctrl+Alt+E');
  assert.equal(win.clean('Mod+Y'), '');
  assert.equal(mac.clean('Mod+Y'), 'Mod+Y');
  assert.equal(win.clean('Alt+F4'), '');
  assert.equal(mac.clean('Alt+F4'), 'Alt+F4');
});

test('after the first key of two nearly every key can follow', () => {
  for (const [, S] of both) {
    for (const second of ['E', 'Shift+E', '1', 'Space', 'Enter', 'ArrowUp', 'Delete', 'Mod+V', 'Alt+E']) assert.equal(S.clean(`Mod+K ${second}`), `Mod+K ${second}`);
    // Esc calls it off; Tab must get out of the field; the interface size works everywhere.
    for (const second of ['Escape', 'Tab', 'Mod+Tab', 'ContextMenu', 'Mod+Plus', 'Mod+-', 'Alt+Space']) {
      assert.equal(S.clean(`Mod+K ${second}`), '', second);
      assert.ok(S.problem(second, true), second);
    }
    for (const second of ['E', 'Enter', 'ArrowUp']) assert.equal(S.problem(second, true), '');
    for (const first of ['E', 'Enter', 'Escape', 'ArrowUp']) assert.equal(S.clean(`${first} Mod+K`), '', first);
  }
});

test('a refused key is told why', () => {
  assert.equal(win.problem('E'), 'E types a character into the search box. Add Ctrl or take a function key.');
  assert.equal(mac.problem('Alt+E'), '⌥E types a character into the search box. Add ⌘ or take a function key.');
  assert.equal(win.problem('Enter'), 'Enter is fixed and cannot be assigned (Paste the selected clip(s)).');
  assert.equal(mac.problem('Mod+V'), '⌘V is fixed and cannot be assigned (Edit the text in the search box).');
  assert.equal(win.problem('Mod+Plus'), 'Ctrl++ is fixed and cannot be assigned (Interface Size).');
  for (const text of ['', 'Mod+', 'nonsense']) assert.equal(win.problem(text), 'This key cannot be used in a shortcut.');
});

test('the fixed keys are listed with what they do, and nothing that is fixed is missing', () => {
  for (const [, S] of both) {
    const shown = S.FIXED.filter((f) => !f.hidden);
    assert.ok(shown.length >= 9);
    for (const fixed of shown) {
      assert.ok(fixed.keys().trim());
      assert.ok(fixed.what.trim());
      if (fixed.command) assert.ok(command(S, fixed.command), fixed.command);
    }
    // No default is a fixed key: a fixed key would win.
    for (const c of S.commands({})) for (const keys of S.defaults(c)) assert.equal(S.problem(keys.split(' ')[0]), '', keys);
  }
});

test('the keys kept from the browser are defaults of commands', () => {
  for (const [, S] of both) {
    const all = [...S.bindings({}).values()].flat();
    for (const keys of S.BROWSER_KEYS) assert.ok(all.includes(keys.replace('Shift+F3', 'F3')), keys);
  }
});

test('what edits the text in the search box keeps doing that', () => {
  for (const [, S] of both) {
    for (const keys of ['Mod+Backspace', 'Alt+Backspace', 'Mod+Delete', 'Mod+Shift+Delete']) assert.equal(S.editing(keys), 'erase', keys);
    assert.equal(S.editing('Mod+A'), 'select');
    for (const keys of ['Mod+C', 'Mod+Shift+C', 'Mod+Insert']) assert.equal(S.editing(keys), 'copy');
    // Shift+Delete has always deleted clips, whatever is in the box.
    for (const keys of ['Shift+Delete', 'Mod+E', 'F2', 'Mod+Shift+A', 'Alt+Enter', '', 'nonsense']) assert.equal(S.editing(keys), '', keys);
  }
});

// ---- the settings --------------------------------------------------------------------------

test('without any settings, and with those of older versions, the defaults apply', () => {
  for (const [, S] of both) {
    const expected = [...S.bindings({})];
    for (const settings of [undefined, null, {}, { max_entries: 500 }, { quick_paste_keyboard: undefined }, { quick_paste_keyboard: {} }, withKeys({})]) {
      assert.deepEqual([...S.bindings(settings)], expected);
      for (const c of S.commands(settings)) assert.ok(S.isDefault(settings, c));
    }
  }
});

test('damaged settings fall back to the defaults, command by command', () => {
  for (const [, S] of both) {
    const expected = [...S.bindings({})];
    for (const broken of [1, 'x', true, [], [1], { keys: 1 }, { keys: 'x' }, { keys: [] }, { keys: ['Mod+E'] }, { keys: null }]) {
      assert.deepEqual([...S.bindings({ quick_paste_keyboard: broken })], expected, JSON.stringify(broken));
    }
    for (const broken of [1, 'Mod+E', null, {}, { 0: 'F8' }, [1], [null], ['nonsense'], ['F8', 'nonsense'], ['Mod+'], [['F8']], ['Enter'], ['E'], ['F8', 'Escape']]) {
      const settings = withKeys({ edit_clip: broken, new_clip: ['F9'] });
      assert.deepEqual(S.keysOf(settings, command(S, 'edit_clip')), S.defaults(command(S, 'edit_clip')), JSON.stringify(broken));
      assert.deepEqual(S.keysOf(settings, command(S, 'new_clip')), ['F9'], 'the others keep their keys');
    }
    // More than fit: the first two. The same twice: once. None at all: none.
    assert.deepEqual(S.keysOf(withKeys({ edit_clip: ['F8', 'F9', 'F11'] }), command(S, 'edit_clip')), ['F8', 'F9']);
    assert.deepEqual(S.keysOf(withKeys({ edit_clip: ['F8', 'F8'] }), command(S, 'edit_clip')), ['F8']);
    assert.deepEqual(S.keysOf(withKeys({ edit_clip: [] }), command(S, 'edit_clip')), []);
    // Names every object has are not settings.
    for (const id of ['constructor', 'toString', '__proto__']) assert.deepEqual(S.keysOf(withKeys({}), { id, keys: ['F8'] }), ['F8']);
  }
});

test('assigning keeps what differs from the defaults and nothing else', () => {
  for (const [, S] of both) {
    const edit = command(S, 'edit_clip');
    const fresh = command(S, 'new_clip');
    let settings = withKeys({});
    const assign = (c, list) => { settings = { ...settings, quick_paste_keyboard: S.assign(settings, c, list) }; };
    assign(fresh, ['F9']);
    assign(edit, ['Mod+Shift+E', '']);
    assert.deepEqual(settings.quick_paste_keyboard, { keys: { edit_clip: ['Mod+Shift+E'], new_clip: ['F9'] }, double_keystroke_timeout_ms: 350 });
    assert.deepEqual(Object.keys(settings.quick_paste_keyboard.keys), ['edit_clip', 'new_clip'], 'in order, whichever was assigned first');
    assert.ok(!S.isDefault(settings, edit));
    assign(edit, []);
    assert.deepEqual(settings.quick_paste_keyboard.keys.edit_clip, []);
    // Back to the defaults by hand: nothing is kept, so that nothing counts as changed.
    assign(edit, ['Mod+E', 'F2']);
    assign(fresh, S.defaults(fresh));
    assert.deepEqual(settings.quick_paste_keyboard.keys, {});
    assert.ok(S.isDefault(settings, edit));
    // The other way round is another order: the first is the one the menus show.
    assign(edit, ['F2', 'Mod+E']);
    assert.deepEqual(settings.quick_paste_keyboard.keys, { edit_clip: ['F2', 'Mod+E'] });
    assert.deepEqual(S.resetAll(settings), { keys: {}, double_keystroke_timeout_ms: 350 });
  }
});

test('assigning leaves the settings it is given alone', () => {
  const settings = Object.freeze({ quick_paste_keyboard: Object.freeze({ keys: Object.freeze({ new_clip: Object.freeze(['F9']) }) }) });
  const next = win.assign(settings, command(win, 'edit_clip'), ['F8']);
  assert.deepEqual(next.keys, { edit_clip: ['F8'], new_clip: ['F9'] });
  assert.deepEqual(settings.quick_paste_keyboard.keys, { new_clip: ['F9'] });
  assert.deepEqual(win.assign(undefined, command(win, 'edit_clip'), ['F8']), { keys: { edit_clip: ['F8'] } });
  // Nothing of a damaged value is carried on.
  for (const keys of [['Mod+E'], 'Mod+E', 5, null]) assert.deepEqual(win.assign({ quick_paste_keyboard: { keys } }, command(win, 'edit_clip'), ['F8']), { keys: { edit_clip: ['F8'] } });
});

test('what a later version or a script that is switched off has kept is not lost', () => {
  const settings = withKeys({ command_of_the_future: ['Mod+Q'], 'paste_script:gone': ['F8'] });
  const next = win.assign(settings, command(win, 'edit_clip'), ['F9']);
  assert.deepEqual(next.keys, { command_of_the_future: ['Mod+Q'], edit_clip: ['F9'], 'paste_script:gone': ['F8'] });
  assert.equal(commandFor(win, F(8), { quick_paste_keyboard: next }), null);
});

test('the time a second key is waited for', () => {
  const ms = (value) => win.timeout({ quick_paste_keyboard: { double_keystroke_timeout_ms: value } });
  assert.equal(win.timeout({}), 350);
  for (const [given, used] of [[350, 350], [1000, 1000], [49, 50], [0, 50], [-5, 50], [10001, 10000], [1e9, 10000], [99.6, 100], ['500', 350], [null, 350], [NaN, 350], [Infinity, 350]]) assert.equal(ms(given), used, String(given));
});

test('the limits are those of ditto-core', () => {
  const rust = read('crates/ditto-core/src/quick_paste_keyboard.rs');
  const constant = (name) => Number(new RegExp(`pub const ${name}: \\w+ = ([0-9_]+);`).exec(rust)[1].replaceAll('_', ''));
  assert.equal(constant('DEFAULT_TIMEOUT_MS'), win.TIMEOUT_MS.default);
  assert.equal(constant('MIN_TIMEOUT_MS'), win.TIMEOUT_MS.min);
  assert.equal(constant('MAX_TIMEOUT_MS'), win.TIMEOUT_MS.max);
  assert.equal(constant('MAX_SHORTCUT_CHARS'), 64);
  assert.ok(constant('MAX_COMMANDS') >= win.commands({}).length + 100, 'room for every command and a hundred scripts');
  assert.ok(constant('MAX_SHORTCUTS') >= win.MAX_KEYS);
  // The names the interface looks for in the settings are the ones the program writes.
  assert.match(read('crates/ditto-core/src/settings.rs'), /pub quick_paste_keyboard: crate::quick_paste_keyboard::QuickPasteKeyboard,/);
  for (const field of ['keys', 'double_keystroke_timeout_ms']) assert.match(rust, new RegExp(`pub ${field}: `));
  // No shortcut that can be recorded is too long to be kept.
  for (const [S, mods] of [[mac, 'Mod+Ctrl+Alt+Shift'], [win, 'Mod+Alt+Shift+Super']]) {
    const longest = `${mods}+NumSubtract ${mods}+NumSubtract`;
    assert.ok(longest.length > 60);
    assert.equal(S.clean(longest), longest);
  }
});

// ---- conflicts -----------------------------------------------------------------------------

test('the defaults do not conflict with each other', () => {
  for (const [system, S] of both) assert.deepEqual([...S.conflicts({})], [], system);
});

test('two commands with the same keys are a conflict, and the last in the order gets them', () => {
  const settings = withKeys({ new_clip: ['Mod+E'] });
  for (const [, S] of both) {
    const found = S.conflicts(settings);
    assert.deepEqual([...found.keys()].sort(), ['edit_clip', 'new_clip']);
    assert.deepEqual(found.get('new_clip'), [{ keys: 'Mod+E', kind: 'same', other: 'edit_clip', winner: 'edit_clip' }]);
    assert.deepEqual(found.get('edit_clip'), [{ keys: 'Mod+E', kind: 'same', other: 'new_clip', winner: 'edit_clip' }]);
    const event = press('e', 'KeyE', S === mac ? 'meta' : 'ctrl');
    assert.equal(commandFor(S, event, settings), 'edit_clip');
    // The keys taken away from one of them: no conflict any more.
    assert.deepEqual([...S.conflicts(withKeys({ new_clip: ['Mod+E'], edit_clip: ['F2'] }))], []);
  }
});

test('three commands with the same keys name each other', () => {
  const found = win.conflicts(withKeys({ new_clip: ['F8'], edit_clip: ['F8'], refresh_list: ['F8'] }));
  assert.deepEqual(found.get('new_clip').map((c) => [c.other, c.winner]), [['edit_clip', 'refresh_list'], ['refresh_list', 'refresh_list']]);
  assert.equal(commandFor(win, F(8), withKeys({ new_clip: ['F8'], edit_clip: ['F8'], refresh_list: ['F8'] })), 'refresh_list');
});

test('Ctrl and Cmd are two keys on a Mac and one elsewhere', () => {
  const settings = withKeys({ new_clip: ['Ctrl+E'] });
  assert.deepEqual([...mac.conflicts(settings)], []);
  assert.deepEqual([...win.conflicts(settings).keys()].sort(), ['edit_clip', 'new_clip']);
});

test('the first key of two that is also a shortcut of its own is a conflict of another kind', () => {
  const found = win.conflicts(withKeys({ new_clip: ['Mod+E X'] }));
  assert.deepEqual(found.get('edit_clip'), [{ keys: 'Mod+E', kind: 'waits', other: 'new_clip', longer: 'Mod+E X' }]);
  assert.deepEqual(found.get('new_clip'), [{ keys: 'Mod+E X', kind: 'delays', other: 'edit_clip', shorter: 'Mod+E' }]);
  // Two shortcuts that begin with the same key are none.
  assert.deepEqual([...win.conflicts(withKeys({ new_clip: ['Mod+K N'], edit_clip: ['Mod+K E'] }))], []);
  // The same two keys are.
  assert.deepEqual(win.conflicts(withKeys({ new_clip: ['Mod+K N'], edit_clip: ['Mod+K N'] })).get('new_clip').map((c) => c.kind), ['same']);
});

test('a global hot key that the window does not get goes before its shortcuts', () => {
  const settings = withKeys({ new_clip: ['Ctrl+`', 'Mod+Alt+F1'], edit_clip: ['Mod+Alt+F2', 'Mod+Alt+F3'], refresh_list: ['Mod+K Mod+Alt+C'], options: ['Mod+Alt+F4'] }, {
    hotkey_activate: 'Ctrl+Backquote', hotkeys_more: { activate_2: 'Ctrl+Alt+F1', activate_3: 'Ctrl+Alt+F2', save_clipboard: 'Ctrl+Alt+F3', copy_and_save_clipboard: 'Ctrl+Alt+F4' },
    copy_buffers: { buffers: [{}, { copy_hotkey: 'Ctrl+Alt+KeyC', paste_hotkey: '', cut_hotkey: 7 }, null] },
  });
  const found = win.conflicts(settings);
  assert.deepEqual(found.get('new_clip'), [{ keys: 'Mod+`', kind: 'global', name: 'Open Ditto-RS', press: 'Mod+`' }, { keys: 'Mod+Alt+F1', kind: 'global', name: 'Open Ditto-RS', press: 'Mod+Alt+F1' }]);
  assert.deepEqual(found.get('edit_clip').map((c) => [c.kind, c.name]), [['global', 'Open Ditto-RS'], ['global', 'Save Current Clipboard']]);
  assert.deepEqual(found.get('options').map((c) => [c.kind, c.name]), [['global', 'Copy And Save Current Clipboard']]);
  assert.deepEqual(found.get('refresh_list'), [{ keys: 'Mod+K Mod+Alt+C', kind: 'global', name: 'Copy Buffer 2', press: 'Mod+Alt+C' }]);
  // The others are keys like any other while the window is in front, as Ditto gives them back then.
  assert.deepEqual([...win.conflicts(withKeys({ edit_clip: ['Mod+Shift+V', 'Mod+Alt+1'], new_clip: ['Mod+Alt+V', 'Mod+Alt+X'], refresh_list: ['Mod+Alt+C'] }, {
    hotkey_text_only_paste: 'Ctrl+Shift+KeyV', position_hotkeys: ['', 'Ctrl+Alt+Digit1', ''],
    copy_buffers: { buffers: [{ paste_hotkey: 'Ctrl+Alt+KeyV', cut_hotkey: 'Ctrl+Alt+KeyX' }, {}, {}, { copy_hotkey: 'Ctrl+Alt+KeyC' }] },
  }))], []);
  // On a Mac the hot keys mean the Control key, and Super is ⌘.
  const onMac = mac.conflicts(withKeys({ new_clip: ['Ctrl+`'], edit_clip: ['Mod+Shift+V'] }, { hotkey_activate: 'Ctrl+Backquote', hotkeys_more: { save_clipboard: 'Super+Shift+KeyV' } }));
  assert.deepEqual([...onMac].map(([id, list]) => [id, list[0].name]), [['new_clip', 'Open Ditto-RS'], ['edit_clip', 'Save Current Clipboard']]);
  // Damaged or foreign hot keys are no conflict.
  for (const keys of [undefined, null, 5, {}, '', '+', 'Ctrl+', 'Ctrl+NoSuchKey', 'Hyper+KeyE']) assert.deepEqual([...win.conflicts(withKeys({}, { hotkey_activate: keys, position_hotkeys: keys, copy_buffers: keys, hotkeys_more: keys }))], [], String(keys));
});

// ---- two keys ------------------------------------------------------------------------------

const chords = withKeys({ new_clip: ['Mod+K N'], refresh_list: ['Mod+K Mod+K'], edit_clip: ['Mod+E', 'Mod+E X'], view_full_description: ['F3 F3'] });

function matcher(S, settings = chords) {
  const m = S.createMatcher();
  m.load(settings);
  return m;
}

test('a shortcut of two keys needs both of them', () => {
  for (const [, S] of both) {
    const m = matcher(S);
    assert.deepEqual(m.press('Mod+K'), { wait: 350 });
    assert.equal(m.waiting, 'Mod+K');
    assert.deepEqual(m.press('N'), { run: 'new_clip' });
    assert.equal(m.waiting, '');
    // The first key again can be the second key.
    m.press('Mod+K');
    assert.deepEqual(m.press('Mod+K'), { run: 'refresh_list' });
    // Nothing is left over: N alone is typing.
    assert.equal(m.press('N'), null);
  }
});

test('when the second key does not come, the first one counts alone', () => {
  const m = matcher(win);
  assert.deepEqual(m.press('Mod+E'), { wait: 350 });
  assert.equal(m.expire(), 'edit_clip');
  assert.equal(m.expire(), null, 'once');
  m.press('Mod+K');
  assert.equal(m.expire(), null, 'Ctrl+K is nothing by itself');
  assert.equal(m.press('N'), null, 'too late');
  assert.equal(m.expire(), null);
});

test('when another key comes, the first one is carried out or the other key counts as usual', () => {
  const m = matcher(win);
  // Ctrl+E has a command: that is what was meant. The other key is not looked at any more.
  m.press('Mod+E');
  assert.deepEqual(m.press('Q'), { run: 'edit_clip', late: true });
  // Ctrl+K has none: what is pressed next is a key like any other.
  m.press('Mod+K');
  assert.equal(m.press('Q'), null);
  m.press('Mod+K');
  assert.deepEqual(m.press('F5'), null, 'Refresh List has other keys here');
  m.press('Mod+K');
  assert.deepEqual(m.press('Mod+G'), { run: 'view_groups' });
  m.press('Mod+K');
  assert.deepEqual(m.press('Mod+E'), { wait: 350 });
  assert.equal(m.waiting, 'Mod+E');
});

test('Esc calls the wait for a second key off', () => {
  const m = matcher(win);
  m.press('Mod+E');
  assert.deepEqual(m.press('Escape'), { run: null });
  assert.equal(m.waiting, '');
  assert.equal(m.expire(), null, 'the command of the first key is not carried out either');
  assert.equal(m.press('Escape'), null, 'the next Esc is the usual one');
  m.press('Mod+K');
  m.cancel();
  assert.equal(m.press('N'), null);
});

test('a key that is held down is not the second key', () => {
  const m = matcher(win);
  assert.deepEqual(m.press('F3'), { wait: 350 });
  assert.deepEqual(m.press('F3', true), { run: null });
  assert.equal(m.waiting, 'F3');
  assert.deepEqual(m.press('F3'), { run: 'view_full_description' });
  assert.deepEqual(m.press('F3', true), { run: null }, 'and still held down it starts nothing new');
  assert.equal(m.waiting, '');
});

test('a key that is held down repeats what Ditto repeats and nothing else', () => {
  for (const [, S] of both) {
    const main = S === mac ? 'meta' : 'ctrl';
    assert.equal(commandFor(S, press('Delete', 'Delete', 'shift', 'repeat')), 'delete_selected');
    for (const event of [press('n', 'KeyN', main, 'repeat'), press('1', 'Digit1', main, 'repeat'), press(' ', 'Space', 'ctrl', 'repeat'), F(3, 'repeat')]) {
      const m = matcher(S, {});
      assert.deepEqual(m.press(S.pressOf(event), true), { run: null }, event.key);
    }
    assert.deepEqual(S.commands({}).filter((c) => c.repeat).map((c) => c.id), [
      'next_full_description', 'previous_full_description', 'delete_selected', 'move_clip_up', 'move_clip_down', 'move_selection_up', 'move_selection_down',
    ]);
  }
});

test('the wait is as long as the settings say', () => {
  const m = matcher(win, { quick_paste_keyboard: { keys: { new_clip: ['Mod+K N'] }, double_keystroke_timeout_ms: 2000 } });
  assert.deepEqual(m.press('Mod+K'), { wait: 2000 });
});

test('a digit can be the second key with either modifier', () => {
  const m = matcher(mac, withKeys({ new_clip: ['Mod+K Mod+1'] }));
  m.press('Mod+K');
  assert.deepEqual(m.press('Ctrl+1'), { run: 'new_clip' });
});

test('new settings replace the old ones and end a wait', () => {
  const m = matcher(win);
  m.press('Mod+K');
  m.load({});
  assert.equal(m.waiting, '');
  assert.equal(m.press('N'), null);
  assert.deepEqual(m.press('Mod+N'), { run: 'new_clip' });
});

test('Shift goes with the function keys of View Full Description, as in Ditto', () => {
  assert.equal(commandFor(win, F(8, 'shift'), withKeys({ view_full_description: ['F8'] })), 'view_full_description');
  assert.equal(commandFor(win, F(8, 'ctrl', 'shift'), withKeys({ view_full_description: ['Mod+F8'] })), 'view_full_description');
  assert.equal(commandFor(win, F(8, 'shift'), withKeys({ view_full_description: ['Mod+F8'] })), null);
  // Not when another command has those keys, and not with anything but a function key.
  assert.equal(commandFor(win, F(8, 'shift'), withKeys({ view_full_description: ['F8'], new_clip: ['Shift+F8'] })), 'new_clip');
  assert.equal(commandFor(win, press('Q', 'KeyQ', 'ctrl', 'shift'), withKeys({ view_full_description: ['Mod+Q'] })), null);
  const m = matcher(win, withKeys({ view_full_description: ['F8'], new_clip: ['Shift+F8 N'] }));
  assert.deepEqual(m.press('Shift+F8'), { wait: 350 });
  assert.equal(m.expire(), null, 'Shift+F8 is the first key of two and nothing by itself');
});

test('a matcher is not upset by anything that is no key press', () => {
  const m = matcher(win);
  for (const value of ['', 'nonsense', 'Mod+', undefined, null, 5]) assert.equal(m.press(value), null);
  m.press('Mod+K');
  assert.equal(m.press(''), null);
  assert.equal(m.waiting, 'Mod+K', 'a modifier alone does not end the wait');
});

// ---- how shortcuts are shown ---------------------------------------------------------------

test('shortcuts are shown the way each system writes them', () => {
  for (const [keys, onMac, elsewhere] of [
    ['Mod+E', '⌘E', 'Ctrl+E'], ['Mod+Shift+E', '⇧⌘E', 'Ctrl+Shift+E'], ['Alt+Enter', '⌥Enter', 'Alt+Enter'], ['F2', 'F2', 'F2'], ['Mod+Backspace', '⌘⌫', 'Ctrl+Backspace'],
    ['Mod+Alt+Shift+F5', '⌥⇧⌘F5', 'Ctrl+Alt+Shift+F5'], ['Mod+Num1', '⌘Num 1', 'Ctrl+Num 1'], ['Shift+Delete', '⇧Del', 'Shift+Del'], ['Mod+,', '⌘,', 'Ctrl+,'],
    ['Alt+ArrowUp', '⌥↑', 'Alt+↑'], ['Mod+Alt+Plus', '⌥⌘+', 'Ctrl+Alt++'], ['Mod+K Mod+C', '⌘K - ⌘C', 'Ctrl+K - Ctrl+C'], ['Mod+K C', '⌘K - C', 'Ctrl+K - C'],
    ['Ctrl+Space', '⌃Space', 'Ctrl+Space'], ['Super+E', '⌘E', 'Win+E'], ['', '', ''], ['nonsense+', '', ''],
  ]) {
    assert.equal(mac.display(keys), onMac, keys);
    assert.equal(win.display(keys), elsewhere, keys);
  }
});

test('shortcuts are read out in words', () => {
  for (const [keys, onMac, elsewhere] of [
    ['Mod+E', 'Command E', 'Ctrl E'], ['Mod+Alt+Shift+E', 'Option Shift Command E', 'Ctrl Alt Shift E'], ['Ctrl+Space', 'Control Space', 'Ctrl Space'],
    ['Mod+,', 'Command comma', 'Ctrl comma'], ['Mod+Backspace', 'Command Backspace', 'Ctrl Backspace'], ['Mod+K Mod+C', 'Command K, Command C', 'Ctrl K, Ctrl C'],
    ['Mod+.', 'Command full stop', 'Ctrl full stop'], ['', '', ''],
  ]) {
    assert.equal(mac.spoken(keys), onMac, keys);
    assert.equal(win.spoken(keys), elsewhere, keys);
  }
});

test('menus show the shortcuts they can show', () => {
  for (const [keys, onMac, elsewhere] of [
    ['Mod+E', 'Cmd+E', 'Ctrl+E'], ['Mod+Shift+E', 'Cmd+Shift+E', 'Ctrl+Shift+E'], ['F3', 'F3', 'F3'], ['Shift+Enter', 'Shift+Enter', 'Shift+Enter'], ['Mod+,', 'Cmd+Comma', 'Ctrl+Comma'],
    ['Mod+Backspace', 'Cmd+Backspace', 'Ctrl+Backspace'], ['Delete', 'Delete', 'Delete'], ['Ctrl+Space', 'Ctrl+Space', 'Ctrl+Space'], ['Mod+=', 'Cmd+=', 'Ctrl+='], ['Mod+-', 'Cmd+-', 'Ctrl+-'],
    ['Alt+ArrowUp', 'Alt+ArrowUp', 'Alt+ArrowUp'], ['Escape', 'Escape', 'Escape'], ['Mod+Alt+Shift+F24', 'Cmd+Alt+Shift+F24', 'Ctrl+Alt+Shift+F24'],
    // Not in any menu's power.
    ['Mod+K C', '', ''], ['Mod+Num1', '', ''], ['Mod+Ö', '', ''], ['Mod+Shift+?', '', ''], ['Mod+Alt+Plus', '', ''], ['Pause', '', ''], ['', '', ''],
  ]) {
    assert.equal(mac.accelerator(keys), onMac, keys);
    assert.equal(win.accelerator(keys), elsewhere, keys);
  }
  // The Windows key cannot be in a menu; on a Mac it is ⌘.
  assert.equal(win.accelerator('Super+E'), '');
  assert.equal(mac.accelerator('Super+E'), 'Cmd+E');
});

test('every accelerator is one the menus of the program can read', () => {
  // What muda (the crate behind the menus) reads, see its accelerator module: modifiers first,
  // then one key, divided by "+".
  const KEY = /^([A-Z0-9]|F([1-9]|1[0-9]|2[0-4])|Enter|Escape|Space|Backspace|Delete|Insert|Home|End|PageUp|PageDown|Arrow(Up|Down|Left|Right)|Comma|[`\-=[\]\\;'./])$/;
  for (const [system, S] of both) {
    for (const c of S.commands({})) {
      for (const keys of S.defaults(c)) {
        const accelerator = S.accelerator(keys);
        if (/Num/.test(keys)) continue;
        assert.ok(accelerator, `${system}: ${keys} of ${c.id}`);
        const parts = accelerator.split('+');
        assert.match(parts.pop(), KEY, accelerator);
        for (const m of parts) assert.match(m, system === 'mac' ? /^(Cmd|Ctrl|Alt|Shift)$/ : /^(Ctrl|Alt|Shift)$/, accelerator);
      }
    }
  }
});

test('what a menu cannot show as an accelerator stands behind the label', () => {
  assert.deepEqual(win.menuEntry('Edit Clip', 'Mod+E', 'windows'), { text: 'Edit Clip', accelerator: 'Ctrl+E' });
  assert.deepEqual(win.menuEntry('Edit Clip', 'Mod+K E', 'windows'), { text: 'Edit Clip\tCtrl+K - E' });
  assert.deepEqual(win.menuEntry('Edit Clip', 'Mod+K E', 'linux'), { text: 'Edit Clip  (Ctrl+K - E)' });
  assert.deepEqual(mac.menuEntry('Edit Clip', 'Mod+K E', 'macos'), { text: 'Edit Clip  (⌘K - E)' });
  assert.deepEqual(win.menuEntry('Edit Clip', '', 'windows'), { text: 'Edit Clip' });
  assert.deepEqual(win.menuEntry('Edit Clip', undefined, 'windows'), { text: 'Edit Clip' });
  // A & underlines a letter in a menu, so it is doubled.
  assert.deepEqual(win.menuEntry('A', 'Mod+Shift+&', 'linux'), { text: 'A  (Ctrl+Shift+&&)' });
});

test('beside a command a menu shows the key everyone knows, or else its first shortcut', () => {
  const shown = (S, id, settings = {}) => S.menuKeys(settings, command(S, id));
  for (const [, S] of both) {
    assert.equal(shown(S, 'paste_selected'), 'Enter');
    assert.equal(shown(S, 'paste_selected', withKeys({ paste_selected: ['F8'] })), 'Enter');
    assert.equal(shown(S, 'close_window'), 'Escape');
    assert.equal(shown(S, 'edit_clip'), 'Mod+E');
    assert.equal(shown(S, 'edit_clip', withKeys({ edit_clip: ['F2', 'Mod+E'] })), 'F2');
    assert.equal(shown(S, 'edit_clip', withKeys({ edit_clip: [] })), '');
    assert.equal(shown(S, 'save_to_file'), '');
    // Not "the Menu key", which no menu has to explain.
    assert.equal(shown(S, 'show_context_menu'), 'Shift+F10');
  }
  // Del is not on the keyboard of most Macs.
  assert.equal(shown(win, 'delete_selected'), 'Delete');
  assert.equal(shown(mac, 'delete_selected'), 'Mod+Backspace');
  assert.equal(shown(mac, 'delete_selected', withKeys({ delete_selected: [] })), 'Delete');
});

test('the menus look as they did before there was a choice', () => {
  const native = (S, id) => S.accelerator(S.menuKeys({}, command(S, id)));
  for (const [id, onMac, elsewhere] of [
    ['paste_selected', 'Enter', 'Enter'], ['paste_selected_plain_text', 'Shift+Enter', 'Shift+Enter'], ['copy_selection', 'Cmd+C', 'Ctrl+C'], ['view_full_description', 'F3', 'F3'],
    ['edit_clip', 'Cmd+E', 'Ctrl+E'], ['new_clip', 'Cmd+N', 'Ctrl+N'], ['new_group', 'Cmd+F7', 'Ctrl+F7'], ['new_group_selection', 'F7', 'F7'], ['clip_properties', 'Alt+Enter', 'Alt+Enter'],
    ['delete_selected', 'Cmd+Backspace', 'Delete'], ['compare_selected_clips', 'Cmd+F2', 'Ctrl+F2'], ['toggle_show_persistent', 'Ctrl+Space', 'Ctrl+Space'], ['options', 'Cmd+Comma', 'Ctrl+Comma'],
  ]) {
    assert.equal(native(mac, id), onMac, id);
    assert.equal(native(win, id), elsewhere, id);
  }
});

test('a button says which keys do the same', () => {
  const title = (S, id, text, options, settings = {}) => S.titleWithKeys(settings, command(S, id), text, options);
  assert.equal(title(win, 'view_groups', 'Groups'), 'Groups (Ctrl+G)');
  assert.equal(title(mac, 'view_groups', 'Groups'), 'Groups (⌘G)');
  assert.equal(title(win, 'view_groups', 'Groups', {}, withKeys({ view_groups: ['F9', 'Mod+K G'] })), 'Groups (F9, Ctrl+K - G)');
  assert.equal(title(win, 'view_groups', 'Groups', {}, withKeys({ view_groups: [] })), 'Groups');
  assert.equal(title(win, 'toggle_search_method', 'Search mode (click to change)'), 'Search mode (click to change)');
  assert.equal(title(win, 'toggle_search_method', 'Search mode (click to change)', {}, withKeys({ toggle_search_method: ['F9'] })), 'Search mode (click to change) (F9)');
  // Texts that have the default keys in them.
  const pin = (settings) => title(win, 'toggle_show_persistent', 'Keep this window open (Ctrl+Space)', { named: true }, settings);
  assert.equal(pin(), 'Keep this window open (Ctrl+Space)');
  assert.equal(pin(withKeys({ toggle_show_persistent: ['F9'] })), 'Keep this window open (F9)');
  assert.equal(pin(withKeys({ toggle_show_persistent: [] })), 'Keep this window open');
  const close = (settings) => title(win, 'view_full_description', 'Close (F3 or Esc)', { named: true, more: ['Esc'] }, settings);
  assert.equal(close(), 'Close (F3 or Esc)');
  assert.equal(close(withKeys({ view_full_description: ['F9', 'Mod+D'] })), 'Close (F9, Ctrl+D, Esc)');
  assert.equal(close(withKeys({ view_full_description: [] })), 'Close (Esc)');
});

test('the texts that have keys in them can be told from their keys in every language', () => {
  const codes = JSON.parse(read('ui/lang/index.json')).languages.map((l) => l.code).filter((code) => code !== 'en');
  assert.ok(codes.length >= 28);
  for (const code of codes) {
    const { strings, machine } = JSON.parse(read(`ui/lang/${code}.json`));
    for (const english of ['Keep this window open (Ctrl+Space)', 'Close (F3 or Esc)']) {
      const text = strings[english] || machine[english];
      const changed = win.titleWithKeys(withKeys({ toggle_show_persistent: ['F9'] }), command(win, 'toggle_show_persistent'), text, { named: true });
      assert.ok(changed.endsWith(' (F9)') && changed.length > 6, `${code}: ${changed}`);
      assert.doesNotMatch(changed, /Ctrl|F3|Esc|Échap/, `${code}: ${changed}`);
    }
  }
});

// ---- popup.js ------------------------------------------------------------------------------

test('popup.js carries every command out', () => {
  const popup = read('ui/popup.js');
  const body = /const COMMANDS = \{\n([\s\S]*?)\n  \};/.exec(popup)[1];
  const listed = [...body.matchAll(/^    ([a-z0-9_]+):/gm)].map((m) => m[1]);
  const needed = win.commands({}).filter((c) => !c.transform && c.position === undefined && c.friend === undefined).map((c) => c.id);
  assert.deepEqual([...listed].sort(), [...needed].sort());
  // The others are carried out by what they say about themselves.
  for (const property of ['transform', 'script', 'position', 'plain', 'friend']) assert.ok(popup.includes(`command.${property}`), property);
});

test('popup.js and the files it hands the keys to ask for commands that exist', () => {
  const known = new Set(ids(win));
  for (const file of ['popup', 'compare-hooks', 'friends', 'scripts', 'qr']) {
    const text = read(`ui/${file}.js`);
    const asked = [...text.matchAll(/\b(?:keys|menuKeys)\('([a-z0-9_]+)'\)/g)].map((m) => m[1]);
    for (const id of asked) assert.ok(known.has(id), `${file}.js: ${id}`);
    if (file === 'popup') assert.ok(asked.length > 30, `${asked.length} menu entries have a shortcut`);
  }
  for (const [, id] of read('ui/popup.js').matchAll(/title\('[a-z-]+', '([a-z0-9_]+)'/g)) assert.ok(known.has(id), id);
});

test('no key of the window is written down anywhere but in the list of commands', () => {
  const popup = read('ui/popup.js');
  const handler = popup.slice(popup.indexOf('function shortcutKey'), popup.indexOf('// ---- events ---'));
  assert.ok(handler.length > 1000);
  const named = [...handler.matchAll(/case '([A-Za-z0-9]+)'/g)].map((m) => m[1]);
  assert.deepEqual(named, ['ArrowDown', 'ArrowUp', 'PageDown', 'PageUp', 'Home', 'End', 'Enter', 'Escape', 'Delete', 'Backspace', 'ContextMenu']);
  // All of them are fixed, so that no command can be given them and then not get them.
  for (const [, S] of both) for (const key of named) assert.ok(S.problem(key), key);
  for (const file of ['popup', 'compare-hooks']) assert.doesNotMatch(read(`ui/${file}.js`), /shortcut: ['`](?!Mod\+[=-]')/, file);
});

// ---- what the other files do for the commands ------------------------------------------------

/** A page with one of the files, and what it asks of the program. */
function pageWith(file) {
  const calls = [];
  const page = makePage([file], { invoke: async (command, args) => { calls.push([command, args]); return null; } });
  return { ...page, calls, toast: () => (page.document.getElementById('toast') || { textContent: '' }).textContent };
}

test('a clip is sent to the friend with that number', async () => {
  const { Ditto, calls, toast } = pageWith('friends.js');
  const ctx = { settings: { network: { friends: [{ address: 'pc1' }, { address: 'pc2' }] } }, ids: [4, 5] };
  Ditto.friends.sendToFriend(1, ctx);
  assert.deepEqual(calls, [['network_send', { ids: [4, 5], to: 'pc2', description: '', remember: false }]]);
  Ditto.friends.sendToFriend(2, ctx);
  assert.equal(toast(), 'There is no friend 3 in the options');
  for (const settings of [undefined, {}, { network: {} }, { network: { friends: [{ address: '' }] } }]) Ditto.friends.sendToFriend(0, { settings, ids: [4] });
  Ditto.friends.sendToFriend(0, { ...ctx, ids: [] });
  assert.equal(calls.length, 1);
});

test('the name of a computer is asked for when there is a clip to send', () => {
  const { Ditto } = pageWith('friends.js');
  const opened = [];
  const ctx = { settings: { network: { custom_friends: [] } }, ids: [4], openDialog: (o) => { opened.push(o.title); return { close() {} }; }, field: (label) => Ditto.el('label', null, label) };
  Ditto.friends.promptToSend({ ...ctx, ids: [] });
  assert.deepEqual(opened, []);
  Ditto.friends.promptToSend(ctx);
  Ditto.friends.promptToSend({ ...ctx, settings: undefined });
  assert.deepEqual(opened, ['Send to Friend', 'Send to Friend']);
});

test('the menus of the other files show the keys of their commands', () => {
  const keys = (id) => `<${id}>`;
  const friends = pageWith('friends.js').Ditto.friends;
  const settings = { network: { friends: [{ address: 'pc1' }, { address: '' }, { address: 'pc3', description: 'Attic' }], custom_friends: [{ name: 'pc9' }] } };
  const items = friends.sendToMenu({ settings, ids: [1], keys }).submenu();
  assert.deepEqual(items.filter((i) => i !== '-').map((i) => [i.label, i.shortcut]), [['pc1', '<send_to_friend_1>'], ['(pc3) - Attic', '<send_to_friend_3>'], ['pc9', undefined], ['Prompt For Name', '<prompt_send_to_friend>']]);
  assert.equal(friends.sendToMenu({ settings, ids: [1] }).submenu()[0].shortcut, '', 'and do without');

  const compare = pageWith('compare-hooks.js').Ditto.compare;
  assert.deepEqual(compare.menu([], keys).submenu().map((i) => i.shortcut), ['<select_left_side_compare>', '<select_right_side_and_compare>', '<compare_selected_clips>']);
  assert.deepEqual(compare.menu([]).submenu().map((i) => i.shortcut), ['', '', '']);

  const scripts = pageWith('scripts.js').Ditto.scripts;
  const run = [];
  const entries = scripts.pasteItems({ scripts: { on_paste: [{ active: true, name: 'Trim', guid: 'g-1' }, { active: false, name: 'Off', guid: 'g-2' }] } }, (guid) => run.push(guid), keys);
  assert.deepEqual(entries.slice(1).map((i) => [i.label, i.shortcut]), [['Trim', '<paste_script:g-1>']]);
  entries[1].action();
  assert.deepEqual(run, ['g-1']);

  const qr = pageWith('qr.js').Ditto.qr;
  assert.equal(qr.menuItem({ id: 1 }, null, 'F8').shortcut, 'F8');
});

test('the compare commands compare, or say what is missing', async () => {
  const { Ditto, calls, toast } = pageWith('compare-hooks.js');
  const [a, b, picture] = [{ id: 1, description: 'one', formats: ['text'] }, { id: 2, description: 'two', formats: ['text'] }, { id: 3, description: 'x', formats: ['png'] }];
  Ditto.compare.selected([a]);
  assert.equal(toast(), 'Select two clips to compare them');
  Ditto.compare.selectRight([b]);
  assert.equal(toast(), 'Select the left text first');
  Ditto.compare.selectLeft([]);
  Ditto.compare.selectLeft([picture]);
  assert.equal(toast(), 'Only text can be compared: this clip has no text.');
  assert.deepEqual(calls, []);
  Ditto.compare.selectLeft([a, b]);
  assert.match(toast(), /Selected as the left text: “one”/);
  Ditto.compare.selectRight([]);
  Ditto.compare.selectRight([b]);
  Ditto.compare.selected([b, a, picture]);
  assert.deepEqual(calls, [['compare_clips', { left_id: 1, right_id: 2 }], ['compare_clips', { left_id: 2, right_id: 1 }]]);
});
