// Tests of the "press a shortcut" field (hotkeyInput in ui/common.js), which the global hot keys
// and the shortcuts of the quick-paste window are recorded with:
//   node --test "tests/ui/*.test.mjs"
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { makePage } from './fake-page.mjs';

/** A field on a page, and what it has been told to keep. */
function field(value = '', options = {}, { isMac = false, inDialog = false } = {}) {
  const page = makePage([], { isMac });
  const kept = [];
  const box = page.Ditto.hotkeyInput(value, (v) => kept.push(v), options);
  const around = [];
  const dialog = page.document.createElement('div');
  if (inDialog) dialog.className = 'dialog';
  dialog.addEventListener('keydown', (e) => around.push(e.key));
  dialog.append(box);
  page.document.body.append(dialog);
  box.focus();
  return { ...page, box, kept, around, recording: () => box.classList.contains('recording') };
}

test('Enter, the space bar and a click start recording', () => {
  for (const start of [(f) => f.key('Enter'), (f) => f.key(' '), (f) => f.box.click()]) {
    const f = field();
    assert.equal(f.recording(), false);
    assert.equal(f.box.textContent, 'Not set');
    start(f);
    assert.equal(f.recording(), true);
    assert.equal(f.box.textContent, 'Press a shortcut…');
    f.key('v', 'ctrl', 'shift');
    assert.deepEqual(f.kept, ['Ctrl+Shift+KeyV']);
    assert.equal(f.recording(), false);
    assert.equal(f.box.textContent, 'Ctrl+Shift+V');
  }
});

test('Tab leaves the field, recording or not, and is not recorded', () => {
  for (const mods of [[], ['shift']]) {
    const f = field('F9');
    assert.equal(f.key('Tab', ...mods).prevented, false);
    f.key('Enter');
    const tab = f.key('Tab', ...mods);
    assert.deepEqual([tab.prevented, tab.stopped], [false, false], 'the browser moves on');
    // Which is what the browser does then.
    f.document.body.focus();
    assert.equal(f.recording(), false);
    assert.deepEqual(f.kept, []);
    assert.equal(f.box.textContent, 'F9');
  }
});

test('everything else is accepted as ever', () => {
  for (const [key, mods, accelerator] of [
    ['Tab', ['ctrl'], 'Ctrl+Tab'], ['Tab', ['alt'], 'Alt+Tab'], ['Tab', ['meta', 'shift'], 'Shift+Super+Tab'], ['Enter', [], 'Enter'], ['x', [], 'KeyX'], ['1', ['alt'], 'Alt+Digit1'],
    ['F12', ['shift'], 'Shift+F12'], [' ', [], 'Space'], ['ArrowUp', [], 'ArrowUp'], ['Backspace', ['ctrl'], 'Ctrl+Backspace'], ['Delete', ['shift'], 'Shift+Delete'], ['c', ['ctrl', 'alt', 'shift', 'meta'], 'Ctrl+Alt+Shift+Super+KeyC'],
  ]) {
    const f = field();
    f.key('Enter');
    const event = f.key(key, ...mods);
    assert.deepEqual(f.kept, [accelerator]);
    assert.deepEqual([event.prevented, event.stopped], [true, true], 'and does nothing else');
  }
});

test('a modifier alone is waited out', () => {
  const f = field();
  f.key('Enter');
  for (const code of ['ControlLeft', 'ShiftRight', 'AltLeft', 'MetaRight', 'CapsLock']) f.box.fire('keydown', { key: code, code });
  assert.equal(f.recording(), true);
  assert.deepEqual(f.kept, []);
  f.key('F8');
  assert.deepEqual(f.kept, ['F8']);
});

test('Esc cancels, with any other key held too, and Backspace or Delete clears', () => {
  for (const mods of [[], ['ctrl'], ['shift'], ['alt', 'meta']]) {
    const f = field('F9');
    f.key('Enter');
    f.key('Escape', ...mods);
    assert.equal(f.recording(), false);
    assert.equal(f.box.textContent, 'F9');
    assert.deepEqual(f.kept, []);
  }
  for (const key of ['Backspace', 'Delete']) {
    const f = field('F9');
    f.key('Enter');
    f.key(key);
    assert.deepEqual(f.kept, ['']);
    assert.equal(f.box.textContent, 'Not set');
  }
});

test('leaving the field ends the recording', () => {
  const f = field('F9');
  f.key('Enter');
  f.document.body.focus();
  assert.equal(f.recording(), false);
  assert.equal(f.box.textContent, 'F9');
});

test('a key for the field is none for the dialog around it', () => {
  const f = field();
  // Otherwise Enter would press the button of the dialog instead of starting to record.
  f.key('Enter');
  f.key('Escape');
  f.key(' ');
  f.key('s', 'ctrl');
  assert.deepEqual(f.around, []);
  // While nothing is recorded, all the others go on.
  f.key('Escape');
  f.key('s', 'ctrl');
  assert.deepEqual(f.around, ['Escape', 's']);
});

test('in a dialog, Enter after a recording is for the dialog, which saves', () => {
  const recorded = [
    ['Ctrl+Alt+KeyA', (f) => f.key('a', 'ctrl', 'alt')], // a shortcut is pressed
    ['', (f) => f.key('Backspace')], // it is cleared
    [null, (f) => f.key('Escape')], // it stays as it was
  ];
  for (const start of [(f) => f.box.click(), (f) => f.key('Enter'), (f) => f.key(' ')]) {
    for (const [kept, end] of recorded) {
      const f = field('F9', {}, { inDialog: true });
      start(f);
      end(f);
      assert.deepEqual(f.around, [], 'none of it is for the dialog');
      const enter = f.key('Enter');
      assert.deepEqual(f.around, ['Enter']);
      assert.deepEqual([f.recording(), enter.prevented], [false, false]);
      assert.deepEqual(f.kept, kept === null ? [] : [kept], 'and Enter is not recorded');
    }
  }
});

test('in a dialog, Enter starts a recording where there has been none', () => {
  const f = field('F9', {}, { inDialog: true });
  f.key('Enter');
  assert.equal(f.recording(), true);
  // Nor has there been one when the keyboard comes back to the field.
  f.key('e', 'ctrl');
  f.document.body.focus();
  f.box.focus();
  f.key('Enter');
  assert.equal(f.recording(), true);
  assert.deepEqual(f.around, []);
  // The space bar and a click start another one at any time.
  f.key('e', 'ctrl');
  f.key(' ');
  assert.equal(f.recording(), true);
  f.key('e', 'ctrl');
  f.box.click();
  assert.equal(f.recording(), true);
});

test('in a dialog, Enter with another key is for the dialog, unless it is being recorded', () => {
  for (const mod of ['ctrl', 'meta', 'shift', 'alt']) {
    const f = field('F9', {}, { inDialog: true });
    assert.equal(f.key('Enter', mod).prevented, false);
    assert.equal(f.recording(), false);
    assert.deepEqual(f.around, ['Enter']);
    f.box.click();
    f.key('Enter', mod);
    assert.equal(f.kept.length, 1);
    assert.deepEqual(f.around, ['Enter']);
  }
});

test('without a dialog around it Enter starts another recording', () => {
  const f = field('F9');
  f.key('Enter');
  f.key('e', 'ctrl');
  f.key('Enter');
  assert.equal(f.recording(), true);
  assert.deepEqual(f.around, []);
});

test('a field can be given a name, which says what is in it', () => {
  const f = field('Ctrl+KeyE', { label: 'Hot key' });
  assert.equal(f.box.getAttribute('aria-label'), 'Hot key: Ctrl+E');
  f.key('Enter');
  assert.equal(f.box.getAttribute('aria-label'), 'Hot key: Press a shortcut…');
  f.key('Backspace');
  assert.equal(f.box.getAttribute('aria-label'), 'Hot key: Not set');
  f.box.setValue('F2');
  assert.equal(f.box.getAttribute('aria-label'), 'Hot key: F2');
  // One that is named by a label on the page keeps that name.
  assert.equal(field('F2').box.getAttribute('aria-label'), null);
});

test('what happens is told to screen readers', () => {
  const f = field('F9');
  assert.equal(f.said(), '');
  f.key('Enter');
  assert.equal(f.said(), 'Press a shortcut… Esc cancels, Backspace clears');
  f.key('Escape');
  assert.equal(f.said(), 'F9');
  f.key('Enter');
  f.key('e', 'ctrl');
  assert.equal(f.said(), 'Ctrl+E');
  f.key('Enter');
  f.key('Delete');
  assert.equal(f.said(), 'Not set');
  const line = f.document.getElementById('announcer');
  assert.equal(line.getAttribute('role'), 'status');
  assert.equal(line.className, 'sr-only');
  assert.equal(f.document.body.all().filter((n) => n.id === 'announcer').length, 1);
});

test('the same words are told again when they are said again', () => {
  const page = makePage([]);
  page.Ditto.announce('one');
  assert.equal(page.said(), 'one');
  page.Ditto.announce('one');
  // Empty for a moment: otherwise nothing would have changed and nothing would be read out.
  assert.equal(page.document.getElementById('announcer').textContent, '');
  assert.equal(page.said(), 'one');
});

test('a field can hold something else than a global hot key', () => {
  const refused = [];
  const options = {
    label: 'Key', read: (e) => (e.key === 'Shift' ? null : e.key), show: (v) => `<${v}>`, speak: (v) => `key ${v}`,
    refuse: (v) => (v === 'x' ? 'not x' : ''), onRefuse: (reason) => refused.push(reason),
  };
  const f = field('a', options);
  assert.equal(f.box.textContent, '<a>');
  assert.equal(f.box.getAttribute('aria-label'), 'Key: key a');
  f.key('Enter');
  f.key('Shift');
  f.key('x');
  assert.deepEqual(refused, ['not x']);
  assert.equal(f.recording(), true, 'it goes on waiting');
  f.key('b');
  assert.deepEqual(f.kept, ['b']);
  assert.equal(f.said(), 'key b');
  // Esc alone cancels; with another key it is a key like any other there.
  f.key('Enter');
  f.key('Escape', 'shift');
  assert.deepEqual(f.kept, ['b', 'Escape']);
  f.key('Enter');
  f.key('Escape');
  assert.deepEqual(f.kept, ['b', 'Escape']);
  // Tab still gets out.
  f.key('Enter');
  assert.equal(f.key('Tab').prevented, false);
  assert.deepEqual(f.kept, ['b', 'Escape']);
});

test('the hotkeys are off while one is recorded, and only then', () => {
  const told = [];
  const page = () => {
    const p = makePage([], { invoke: async (command, args) => { told.push([command, args.on]); return null; } });
    const box = p.Ditto.hotkeyInput('F9', () => {});
    p.document.body.append(box);
    box.focus();
    told.length = 0;
    return { ...p, box };
  };
  const off = ['suspend_hotkeys', true];
  const on = ['suspend_hotkeys', false];
  const after = (...steps) => {
    const p = page();
    for (const step of steps) step(p);
    return told.slice();
  };
  const start = (p) => p.key('Enter');
  assert.deepEqual(after(), []);
  assert.deepEqual(after(start), [off]);
  assert.deepEqual(after(start, (p) => p.box.click()), [off], 'a second time is none');
  assert.deepEqual(after(start, (p) => p.key('v', 'ctrl')), [off, on]);
  assert.deepEqual(after(start, (p) => p.key('Escape')), [off, on]);
  assert.deepEqual(after(start, (p) => p.key('Backspace')), [off, on]);
  assert.deepEqual(after(start, (p) => p.document.body.focus()), [off, on], 'the keyboard went elsewhere');
  assert.deepEqual(after(start, (p) => p.box.setValue('F8')), [off, on]);
  assert.deepEqual(after(start, (p) => p.key('v', 'ctrl'), (p) => p.document.body.focus()), [off, on]);
  assert.deepEqual(after((p) => p.document.body.focus()), []);
});
