// Tests of ui/shortcuts-options.js ("Quick Paste Keyboard" on the Keyboard page of the options),
// on a stand-in page and with the keyboard, the way somebody without a mouse uses it:
//   node --test "tests/ui/*.test.mjs"
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { makePage } from './fake-page.mjs';

const clone = (v) => JSON.parse(JSON.stringify(v));

/** The page with these settings. `changes` are the paths that were changed. */
function open(settings = {}, { isMac = false } = {}) {
  const page = makePage(['shortcuts.js', 'shortcuts-options.js'], { isMac });
  const D = page.Ditto;
  const saved = { quick_paste_keyboard: { keys: {}, double_keystroke_timeout_ms: 350 }, hotkey_activate: 'Ctrl+Backquote', ...settings };
  const changes = [];
  const p = { ...page, D, saved: clone(saved), draft: clone(saved), changes };
  // What settings.js hands over.
  const section = (title, ...children) => {
    const box = D.el('section', 'section');
    if (title) box.append(D.el('h2', null, title));
    box.append(...children.filter(Boolean));
    return box;
  };
  const number = (path, label, options) => {
    const row = D.el('div', 'row');
    const input = D.el('input', null);
    input.dataset.path = path;
    Object.assign(input, options);
    row.append(D.el('span', 'label', label), input);
    return row;
  };
  p.draw = () => {
    const nodes = D.shortcutOptions.sections({ saved: p.saved, draft: p.draft, changed: (path, value) => { changes.push(path); p.draft[path] = value; }, section, number });
    page.document.body.replaceChildren(...nodes);
    p.settle();
  };
  p.find = (key) => page.document.body.querySelector(`[data-shortcut="${key}"]`);
  p.one = (selector) => page.document.body.querySelector(selector);
  p.all = (selector) => page.document.body.querySelectorAll(selector);
  p.row = (name) => p.all('.shortcut-row').find((r) => r.querySelector('.shortcut-name').textContent === name);
  p.shown = () => p.all('.shortcut-row').filter((r) => !r.hidden).map((r) => r.querySelector('.shortcut-name').textContent);
  p.keysOf = (name) => p.row(name).querySelectorAll('kbd').map((k) => k.textContent);
  p.title = () => p.one('h3').textContent;
  p.status = () => p.one('.shortcut-status').textContent;
  p.problems = () => p.all('.shortcut-problem').map((n) => n.querySelector('p').textContent);
  p.kept = () => p.draft.quick_paste_keyboard.keys;
  p.focus = (key) => p.find(key).focus();
  p.focused = () => page.document.activeElement && page.document.activeElement.dataset.shortcut;
  /** Record a key in a field, by keyboard. */
  p.record = (which, key, ...mods) => { p.focus(which); page.key('Enter'); page.key(key, ...mods); };
  p.select = (name) => p.row(name).click();
  p.table = () => p.all('tr').filter((r) => r.children.length === 3 && r.children[0].tagName === 'TD').map((r) => r.children.map((c) => c.textContent));
  p.draw();
  return p;
}

test('every command is in the list, in alphabetical order, with its keys', () => {
  const p = open({ scripts: { on_paste: [{ active: true, name: 'Trim', guid: 'g-1' }, { active: false, name: 'Off', guid: 'g-2' }] } });
  const names = p.shown();
  assert.equal(names.length, p.D.shortcuts.commands(p.draft).length);
  assert.deepEqual([names[0], names[1], names[2]], ['All clips', 'Apply Last Search', 'Ascii Text Only']);
  assert.ok(names.includes('Paste Script: Trim') && !names.includes('Paste Script: Off'));
  assert.deepEqual(names.filter((n) => /^Paste Position \d+$/.test(n)), Array.from({ length: 10 }, (_, i) => `Paste Position ${i + 1}`), 'numbers as numbers');
  assert.deepEqual(p.keysOf('Edit Clip'), ['Ctrl+E', 'F2']);
  assert.deepEqual(p.keysOf('Paste Position 1'), ['Ctrl+1', 'Ctrl+Num 1']);
  assert.deepEqual(open({}, { isMac: true }).keysOf('Edit Clip'), ['⌘E', 'F2']);
});

test('opening the page changes nothing', () => {
  for (const settings of [{}, { quick_paste_keyboard: { keys: { edit_clip: ['F8'] }, double_keystroke_timeout_ms: 500 } }]) {
    const p = open(settings);
    assert.deepEqual(p.changes, []);
    assert.equal(JSON.stringify(p.draft), JSON.stringify(p.saved));
    assert.equal(p.find('reset-all').disabled, !Object.keys(p.kept()).length);
  }
  // A backend that has never heard of it, and damaged settings: still no unsaved change.
  for (const quick_paste_keyboard of [undefined, null, 5, 'x', {}]) {
    const p = open({ quick_paste_keyboard });
    assert.equal(JSON.stringify(p.draft), JSON.stringify(p.saved), String(quick_paste_keyboard));
    assert.deepEqual(p.keysOf('Edit Clip'), ['Ctrl+E', 'F2']);
  }
});

test('the list is one stop of the Tab key, and the arrows move in it', () => {
  const p = open();
  const list = p.find('list');
  assert.equal(list.tabIndex, 0);
  assert.equal(list.getAttribute('role'), 'listbox');
  assert.ok(list.getAttribute('aria-label'));
  const pointedAt = () => p.document.getElementById(list.getAttribute('aria-activedescendant')).querySelector('.shortcut-name').textContent;
  p.focus('list');
  assert.equal(pointedAt(), 'Edit Clip');
  p.key('ArrowDown');
  assert.deepEqual([pointedAt(), p.title()], ['Exit', 'Exit']);
  p.key('ArrowUp');
  p.key('ArrowUp');
  assert.equal(p.title(), 'Delete Selected');
  p.key('Home');
  p.key('ArrowUp');
  assert.equal(p.title(), p.shown()[0]);
  p.key('End');
  p.key('ArrowDown');
  assert.equal(p.title(), p.shown().at(-1));
  p.key('PageUp');
  assert.equal(p.title(), p.shown().at(-10));
  assert.equal(p.all('.shortcut-row').filter((r) => r.getAttribute('aria-selected') === 'true').length, 1);
  // Typing goes to a command, a letter again to the next one that begins with it.
  for (const c of 'tog') p.key(c);
  assert.equal(p.title(), 'Toggle clipboard connection');
  // Keys with Ctrl or ⌘ are not for the list.
  assert.equal(p.key('s', 'ctrl').prevented, false);
  assert.equal(p.key('Tab').prevented, false);
  p.key('Enter');
  assert.equal(p.focused(), 'first-0');
});

test('a screen reader is told the name, the keys and the marks of a command', () => {
  const p = open({ quick_paste_keyboard: { keys: { edit_clip: ['Mod+N'], cancel_filter: [] } } });
  assert.equal(p.row('Edit Clip').getAttribute('aria-label'), 'Edit Clip, Ctrl N, Conflict, changed');
  assert.equal(p.row('Cancel Filter').getAttribute('aria-label'), 'Cancel Filter, No shortcut');
  assert.equal(p.row('Close Window').getAttribute('aria-label'), 'Close Window, Always: Esc');
  assert.equal(p.row('Paste Selected').getAttribute('aria-label'), 'Paste Selected, Always: Enter, Double Click');
  assert.equal(p.row('Options').getAttribute('aria-label'), 'Options, Ctrl comma');
  assert.equal(open({}, { isMac: true }).row('Delete Selected').getAttribute('aria-label'), 'Delete Selected, Always: Delete, Command Backspace, Shift Del');
  // The same can be seen.
  assert.match(p.row('Edit Clip').textContent, /Conflict.*changed.*Ctrl\+N/);
  for (const r of p.all('.shortcut-row')) assert.equal(r.getAttribute('role'), 'option');
});

test('every control says what it is', () => {
  const p = open();
  assert.equal(p.find('first-0').getAttribute('aria-label'), 'Shortcut 1, First Keypress: Ctrl E');
  assert.equal(p.find('second-1').getAttribute('aria-label'), 'Shortcut 2, Second Keypress: Not set');
  assert.equal(p.find('remove-1').getAttribute('aria-label'), 'Remove: Shortcut 2');
  assert.equal(p.find('reset').getAttribute('aria-label'), 'Reset: Edit Clip');
  assert.equal(p.find('check-0').closest('label').textContent, 'Enable Second Keypress');
  assert.equal(p.document.getElementById(p.find('find').getAttribute('aria-labelledby')).textContent, 'Find a command or a key');
  assert.equal(p.document.getElementById(p.one('.shortcut-editor').getAttribute('aria-labelledby')).textContent, 'Edit Clip');
  const ids = p.document.body.all().map((n) => n.id).filter(Boolean);
  assert.equal(new Set(ids).size, ids.length, 'no id twice');
});

test('a key that is recorded belongs to the command', () => {
  const p = open();
  p.select('New Clip');
  p.record('first-0', 'F9');
  assert.deepEqual(p.kept(), { new_clip: ['F9'] });
  assert.deepEqual(p.changes, ['quick_paste_keyboard']);
  assert.deepEqual(p.keysOf('New Clip'), ['F9']);
  assert.equal(p.said(), 'F9');
  assert.equal(p.focused(), 'first-0');
  // The default again: nothing is left to save.
  p.record('first-0', 'n', 'ctrl');
  assert.equal(JSON.stringify(p.draft), JSON.stringify(p.saved));
});

test('a command can have two shortcuts, and the second comes after the first', () => {
  const p = open();
  p.select('Cancel Filter');
  assert.equal(p.all('.shortcut-slot')[1].hidden, true);
  p.record('first-0', 'F8');
  assert.equal(p.all('.shortcut-slot')[1].hidden, false);
  p.record('first-1', 'F8');
  assert.equal(p.status(), 'F8 is already a shortcut of this command.');
  p.key('F9');
  assert.equal(p.status(), '');
  assert.deepEqual(p.kept(), { cancel_filter: ['F8', 'F9'] });
  p.find('remove-0').click();
  assert.deepEqual(p.kept(), { cancel_filter: ['F9'] });
  assert.equal(p.find('first-0').textContent, 'F9');
  assert.equal(p.focused(), 'first-0');
  assert.equal(p.status(), 'The shortcut was removed.');
  p.find('remove-0').click();
  assert.deepEqual(p.kept(), {}, 'as it was by default');
  assert.equal(p.focused(), 'first-0', 'the button has gone, the keyboard has not');
});

test('a default can be taken away altogether', () => {
  const p = open();
  p.select('Refresh List');
  p.record('first-0', 'Backspace');
  assert.deepEqual(p.kept(), { refresh_list: [] });
  assert.deepEqual(p.keysOf('Refresh List'), []);
  assert.equal(p.row('Refresh List').getAttribute('aria-label'), 'Refresh List, No shortcut, changed');
});

test('a shortcut can be two keys, one after the other', () => {
  const p = open();
  p.select('Cancel Filter');
  assert.equal(p.find('check-0').disabled, true, 'not before there is a first one');
  p.record('first-0', 'k', 'ctrl');
  assert.equal(p.find('second-0').hidden, true);
  p.find('check-0').click();
  assert.equal(p.find('second-0').hidden, false);
  assert.deepEqual(p.kept(), { cancel_filter: ['Mod+K'] }, 'nothing has changed yet');
  // Nearly every key can be the second one.
  p.record('second-0', 'c');
  assert.deepEqual(p.kept(), { cancel_filter: ['Mod+K C'] });
  assert.deepEqual(p.keysOf('Cancel Filter'), ['Ctrl+K - C']);
  p.record('first-0', 'F9');
  assert.deepEqual(p.kept(), { cancel_filter: ['F9 C'] }, 'another first key');
  assert.equal(p.find('check-0').checked, true);
  p.record('second-0', 'Delete');
  assert.deepEqual(p.kept(), { cancel_filter: ['F9'] }, 'the second one cleared');
  assert.equal(p.find('check-0').checked, true, 'its field stays until it is closed');
  p.record('second-0', 'Enter');
  assert.deepEqual(p.kept(), { cancel_filter: ['F9 Enter'] });
  p.find('check-0').click();
  assert.deepEqual(p.kept(), { cancel_filter: ['F9'] });
  p.record('first-1', 'F8');
  p.find('check-1').click();
  p.record('second-1', 'x');
  p.record('first-0', 'Backspace');
  assert.deepEqual(p.kept(), { cancel_filter: ['F8 X'] }, 'without a first one there is no shortcut, and the other moves up');
  assert.deepEqual([p.find('check-0').checked, p.find('check-1').checked], [true, false]);
  p.record('first-0', 'Backspace');
  assert.deepEqual(p.kept(), {}, 'a second key alone is no shortcut');
  p.record('first-0', 'F9');
  p.find('check-0').click();
  p.record('second-0', 'F8');
  p.record('first-0', 'Backspace');
  assert.deepEqual(p.kept(), {}, 'not even one that could be a shortcut');
});

test('a field for a second key that has not been used goes with its shortcut', () => {
  const p = open({ quick_paste_keyboard: { keys: { cancel_filter: ['F9 X', 'F8'], new_clip: ['F11'] } } });
  p.select('Cancel Filter');
  p.find('remove-0').click();
  assert.deepEqual([p.kept().cancel_filter, p.find('check-0').checked], [['F8'], false], 'F8 was one key and still is');
  p.find('check-0').click();
  p.record('first-0', 'Backspace');
  assert.deepEqual([p.find('check-0').checked, p.find('check-0').disabled, p.find('second-0').hidden], [false, true, true]);
  p.record('first-0', 'F8');
  p.record('first-1', 'F9');
  p.find('check-1').click();
  p.find('remove-1').click();
  assert.deepEqual([p.find('check-1').checked, p.find('check-1').disabled, p.find('second-1').hidden], [false, true, true]);
  // Nor does it stay for the next command.
  p.select('New Clip');
  p.find('check-0').click();
  p.select('Edit Clip');
  assert.equal(p.find('check-0').checked, false);
});

test('keys that are fixed, or typed, are refused with the reason', () => {
  const p = open();
  p.select('New Clip');
  for (const [key, mods, reason] of [['x', [], /types a character/], ['X', ['shift'], /types a character/], ['Enter', [], /^Enter is fixed and cannot be assigned/], ['ArrowUp', [], /Move the selection/], ['v', ['ctrl'], /Edit the text in the search box/], ['Tab', ['ctrl'], /Go to the next control/], ['e', ['ctrl', 'alt', 'altgr'], /cannot be used in a shortcut/], ['AudioVolumeUp', [], /cannot be used/]]) {
    p.record('first-0', key, ...mods);
    assert.match(p.status(), reason, key);
    assert.ok(p.find('first-0').classList.contains('recording'), `${key}: it goes on waiting`);
    p.key('Escape');
  }
  assert.deepEqual(p.kept(), {});
  assert.equal(p.one('.shortcut-status').getAttribute('role'), 'status');
  // On a French keyboard 6 types -, and Ctrl+- makes everything smaller wherever that is.
  p.focus('first-0');
  p.key('Enter');
  for (const [key, code, shown] of [['-', 'Digit6', 'Ctrl+-'], ['_', 'Digit8', 'Ctrl+-'], ['+', 'Digit1', 'Ctrl++'], ['=', 'Equal', 'Ctrl++'], ['+', 'NumpadAdd', 'Ctrl++']]) {
    p.find('first-0').fire('keydown', { key, code, ctrlKey: true });
    assert.equal(p.status(), `${shown} is fixed and cannot be assigned (Interface Size).`, code);
  }
  p.key('Escape');
  // A modifier alone is neither taken nor refused.
  p.select('Edit Clip');
  p.focus('first-0');
  p.key('Enter');
  p.find('first-0').fire('keydown', { key: 'Control', code: 'ControlLeft', ctrlKey: true });
  assert.equal(p.status(), '');
});

test('what was said about a key is gone when another command is selected', () => {
  const p = open();
  p.record('first-0', 'x');
  assert.notEqual(p.status(), '');
  p.select('New Clip');
  assert.equal(p.status(), '');
});

test('a conflict is shown on both commands and can be put right', () => {
  const p = open();
  assert.equal(p.one('.shortcut-warning').hidden, true);
  p.select('New Clip');
  p.record('first-0', 'e', 'ctrl');
  assert.equal(p.one('.shortcut-warning').hidden, false);
  for (const name of ['New Clip', 'Edit Clip']) assert.match(p.row(name).textContent, /Conflict/);
  assert.deepEqual(p.problems(), ['Ctrl+E is also a shortcut of “Edit Clip”. Only “Edit Clip” gets it.']);
  assert.equal(p.said(), 'Ctrl+E is also a shortcut of “Edit Clip”. Only “Edit Clip” gets it.', 'also told to those who cannot see it');
  p.select('Edit Clip');
  assert.deepEqual(p.problems(), ['Ctrl+E is also a shortcut of “New Clip”. Only “Edit Clip” gets it.']);
  p.select('New Clip');
  const button = p.one('.shortcut-problem').querySelector('button');
  assert.equal(button.textContent, 'Remove it from “Edit Clip”');
  button.click();
  assert.deepEqual(p.kept(), { edit_clip: ['F2'], new_clip: ['Mod+E'] });
  assert.deepEqual(p.problems(), []);
  assert.equal(p.one('.shortcut-warning').hidden, true);
  assert.equal(p.status(), 'Ctrl+E has been removed from “Edit Clip”.');
  assert.equal(p.focused(), 'first-0');
});

test('conflicts of the first of two keys, and with global hot keys, are explained', () => {
  const p = open({ quick_paste_keyboard: { keys: { refresh_list: ['Mod+E X'], new_clip: ['Ctrl+`'] } } });
  assert.deepEqual(p.problems(), ['Ctrl+E is also the first key of Ctrl+E - X (“Refresh List”): it waits a moment to see whether the second one follows.']);
  p.select('Refresh List');
  assert.deepEqual(p.problems(), ['Ctrl+E (“Edit Clip”) waits a moment, because Ctrl+E - X begins with it.']);
  p.select('New Clip');
  assert.deepEqual(p.problems(), ['Ctrl+` is the global hot key “Open Ditto-RS”, which goes first.']);
  // The hot key is changed further up on the page.
  p.draft.hotkey_activate = 'Ctrl+F12';
  p.D.shortcutOptions.optionChanged();
  assert.deepEqual(p.problems(), []);
  // On another page of the options there is nothing to draw.
  p.draft.hotkey_activate = 'Ctrl+Backquote';
  p.document.body.replaceChildren();
  p.D.shortcutOptions.optionChanged();
  makePage(['shortcuts.js', 'shortcuts-options.js']).Ditto.shortcutOptions.optionChanged();
});

test('one command, or all of them, get their default keys back', () => {
  const p = open({ quick_paste_keyboard: { keys: { edit_clip: ['F8', 'F9 X'], new_clip: [] } } });
  assert.equal(p.find('reset').disabled, false);
  p.find('reset').click();
  assert.deepEqual(p.kept(), { new_clip: [] });
  assert.deepEqual(p.keysOf('Edit Clip'), ['Ctrl+E', 'F2']);
  assert.equal(p.find('check-1').checked, false);
  assert.equal(p.find('reset').disabled, true);
  assert.equal(p.find('reset-all').disabled, false);
  assert.equal(p.focused(), 'first-0');
  assert.equal(p.status(), 'The default keys are back.');
  p.find('reset-all').click();
  assert.deepEqual(p.kept(), {});
  assert.deepEqual(p.keysOf('New Clip'), ['Ctrl+N']);
  assert.equal(p.find('reset-all').disabled, true);
  assert.equal(p.focused(), 'list');
  assert.equal(p.status(), 'All commands have their default keys again.');
  // The time that a second key is waited for is not a key.
  assert.equal(p.draft.quick_paste_keyboard.double_keystroke_timeout_ms, 350);
});

test('a command is found by its name or by a key', () => {
  const p = open();
  const look = (text) => { p.find('find').value = text; p.find('find').fire('input'); };
  look('sticky');
  assert.deepEqual(p.shown(), ['Make Last Sticky Clip', 'Make Top Sticky Clip', 'Remove Sticky Setting', 'Replace Top Sticky Clip']);
  assert.equal(p.title(), 'Make Last Sticky Clip', 'the first of them is selected');
  look('clip edit');
  assert.deepEqual(p.shown(), ['Edit Clip']);
  look('CTRL+E');
  assert.deepEqual(p.shown(), ['Edit Clip']);
  // While its keys are being changed it stays, although it is not what was looked for any more.
  p.record('first-0', 'F8');
  assert.deepEqual([p.title(), p.shown()], ['Edit Clip', ['Edit Clip']]);
  look('esc');
  assert.ok(p.shown().includes('Close Window'), 'by a fixed key too');
  look('nothing like it');
  assert.deepEqual(p.shown(), []);
  assert.equal(p.one('.shortcut-nothing').textContent, 'No command matches “nothing like it”');
  assert.equal(p.find('list').getAttribute('aria-activedescendant'), null);
  p.focus('list');
  for (const key of ['ArrowDown', 'End', 'x', 'PageUp']) p.key(key);
  p.focus('find');
  p.key('Escape');
  assert.equal(p.find('find').value, '');
  assert.equal(p.shown().length, p.all('.shortcut-row').length);
  assert.equal(p.one('.shortcut-nothing').textContent, '');
  p.key('ArrowDown');
  assert.equal(p.focused(), 'list');
});

test('drawn again, the page is where it was', () => {
  const p = open();
  p.select('New Clip');
  p.find('find').value = 'clip';
  p.find('find').fire('input');
  p.find('list').scrollTop = 60;
  p.find('list').fire('scroll');
  p.focus('reset');
  // Saving draws it twice, one straight after the other, and takes the keyboard away in between.
  const D = p.D;
  const again = () => {
    const nodes = D.shortcutOptions.sections({ saved: p.saved, draft: p.draft, changed() {}, section: (t, ...c) => { const s = D.el('section', 'section'); s.append(...c.filter(Boolean)); return s; }, number: () => D.el('div') });
    p.document.activeElement = p.document.body;
    p.document.body.replaceChildren(...nodes);
  };
  again();
  again();
  p.settle();
  assert.equal(p.title(), 'New Clip');
  assert.equal(p.find('find').value, 'clip');
  assert.ok(p.shown().every((name) => /clip/i.test(name)));
  assert.equal(p.focused(), 'reset');
  assert.equal(p.find('list').scrollTop, 60);
});

test('the keyboard is not taken from somewhere else when the page is drawn again', () => {
  const p = open();
  const elsewhere = p.document.createElement('button');
  p.focus('list');
  elsewhere.focus();
  p.draw();
  assert.equal(p.document.activeElement, elsewhere);
  // Nor when it has only just gone there.
  p.focus('list');
  const settle = p.settle;
  p.settle = () => { elsewhere.focus(); settle(); };
  p.draw();
  assert.equal(p.document.activeElement, elsewhere);
});

test('the table says what the keys do now, and which of them are fixed', () => {
  const p = open();
  const row = (what) => p.table().filter((r) => r[1] === what).map((r) => [r[0], r[2]]);
  assert.deepEqual(row('Edit clip'), [['F2 or Ctrl+E', '']], 'as it was before there was a choice');
  assert.deepEqual(row('Paste clip 1 to 10'), [['Ctrl+1 … Ctrl+0', '']]);
  assert.deepEqual(row('New group from the selection / new group'), [['F7 / Ctrl+F7', '']]);
  assert.deepEqual(row('Keep the window open'), [['Ctrl+Space', '']]);
  assert.deepEqual(row('Clip properties'), [['Alt+Enter', '']]);
  assert.deepEqual(row('Paste the selected clip(s)'), [['Enter', 'fixed'], ['Double Click', '']]);
  assert.deepEqual(row('Delete the selected clip(s)'), [['Delete', 'fixed'], ['Ctrl+Backspace Shift+Del', '']]);
  assert.deepEqual(row('Clear the search, then close'), [['Esc', 'fixed']]);
  assert.deepEqual(row('Move the selection'), [['↑ ↓ PgUp PgDn Home End', 'fixed']]);
  assert.deepEqual(row('Search'), [['Letters, digits and other characters', 'fixed']]);
  assert.equal(p.table().filter((r) => r[2] === 'fixed').length, p.D.shortcuts.FIXED.filter((f) => !f.hidden).length, 'each of them once');
  assert.deepEqual(p.one('thead').querySelectorAll('th').map((h) => h.textContent), ['Hot Key', 'Action']);

  p.record('first-0', 'F8');
  assert.deepEqual(row('Edit clip'), [['F2 or F8', '']]);
  p.record('first-1', 'F9');
  assert.deepEqual(row('Edit clip'), [['F9 or F8', '']]);
  p.record('first-1', 'Backspace');
  assert.deepEqual(row('Edit clip'), [['F8', '']]);
  p.record('first-0', 'Backspace');
  assert.deepEqual(row('Edit clip'), [['No shortcut', '']]);
  p.select('Paste Selected');
  p.record('first-0', 'F9');
  assert.deepEqual(row('Paste the selected clip(s)'), [['Enter', 'fixed'], ['F9 Double Click', '']]);
  p.select('Paste Position 1');
  p.record('first-0', 'F11');
  assert.deepEqual(row('Paste clip 1 to 10'), [['F11 Ctrl+2 Ctrl+3 Ctrl+4 Ctrl+5 Ctrl+6 Ctrl+7 Ctrl+8 Ctrl+9 Ctrl+0', '']]);
  p.select('New Group');
  p.record('first-0', 'Backspace');
  assert.deepEqual(row('New group from the selection / new group'), [['F7 / -', '']]);
  p.select('New Group Selection');
  p.record('first-0', 'Backspace');
  assert.deepEqual(row('New group from the selection / new group'), [['No shortcut', '']]);
});

test('the keys of a Mac are written as a Mac writes them', () => {
  const p = open({}, { isMac: true });
  const keys = p.table().map((r) => r[0]);
  for (const text of ['⇧Enter', '⌘1 … ⌘0', 'F2 or ⌘E', 'F7 / ⌘F7', '⌥Enter', '⌃Space', '⌘⌫ ⇧Del', '⌘+ ⌘-']) assert.ok(keys.includes(text), text);
  assert.ok(p.all('.hint').some((n) => n.textContent === 'With a digit ⌃ does the same as ⌘.'));
  assert.ok(!open().all('.hint').some((n) => /⌃/.test(n.textContent)));
});

test('the time that a second key is waited for can be changed', () => {
  const p = open();
  const input = p.all('input').find((n) => n.dataset.path);
  assert.equal(input.dataset.path, 'quick_paste_keyboard.double_keystroke_timeout_ms');
  assert.deepEqual([input.min, input.max, input.suffix], [50, 10000, 'ms']);
});
