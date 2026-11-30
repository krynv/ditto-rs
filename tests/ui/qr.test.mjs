// Tests of ui/qr.js ("View as QRCode") without a browser and without npm packages:
//   node --test "tests/ui/*.test.mjs"
// The script runs on a stand-in for the page, just enough of one for what it does: the
// helpers of common.js, a backend that answers its commands, and the dialog popup.js opens.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { createRequire } from 'node:module';
import vm from 'node:vm';

const source = readFileSync(new URL('../../ui/qr.js', import.meta.url), 'utf8');
// The translator of the interface (ui/i18n.js), which the page loads before ui/qr.js.
const i18n = createRequire(import.meta.url)('../../ui/i18n.js');

/** A piece of the page: what qr.js asks of an element, and nothing more. */
function node(tag, className, text) {
  const listeners = [];
  const self = {
    tagName: tag.toUpperCase(), className: className || '', textContent: text == null ? '' : String(text),
    children: [], parent: null, style: {}, attributes: {}, hidden: false, isConnected: true, clicked: 0,
    rect: { left: 0, top: 0, width: 0, height: 0 },
    append(...kids) { for (const kid of kids) { kid.parent = self; self.children.push(kid); } },
    setAttribute(name, value) { self.attributes[name] = value; },
    classList: { add(name) { self.className += ` ${name}`; } },
    addEventListener(type, handler, capture) { listeners.push({ type, handler, capture: !!capture }); },
    /** Run the listeners for an event: those that asked to see it first, then the others unless it was stopped. */
    fire(type, event) {
      for (const phase of [true, false]) {
        if (!phase && event.stopped) return;
        listeners.filter((l) => l.type === type && l.capture === phase).forEach((l) => l.handler(event));
      }
    },
    contains(other) { for (let n = other; n; n = n.parent) if (n === self) return true; return false; },
    closest(selector) { for (let n = self; n; n = n.parent) if (n.className.split(' ').includes(selector.slice(1))) return n; return null; },
    all() { return self.children.flatMap((kid) => [kid, ...kid.all()]); },
    querySelectorAll(selector) {
      const wanted = selector === 'button' ? (n) => n.tagName === 'BUTTON' : (n) => n.className.split(' ').includes('btn') && !!n.closest('.actions');
      assert.ok(['button', '.actions .btn'].includes(selector), `a selector this stand-in knows: ${selector}`);
      return self.all().filter(wanted);
    },
    getBoundingClientRect() { return self.rect; },
    focus() { page.document.activeElement = self; },
    click() { self.clicked += 1; if (self.onClick) self.onClick(); },
  };
  return self;
}

let page;

/** ui/qr.js loaded on a stand-in page. `backend(command, args)` answers what it asks of the app. */
function load(backend, { isMac = false, pixelRatio = 1 } = {}) {
  const calls = [];
  const toasts = [];
  const dialogs = [];
  // No language is chosen here, so the translator answers with the English text it is given.
  const translator = i18n.createI18n();
  const Ditto = {
    t: translator.t,
    tn: translator.tn,
    i18n: translator,
    // The arguments are copied: made inside the script, they are objects of another realm.
    invoke: async (command, args) => { calls.push([command, JSON.parse(JSON.stringify(args))]); return backend(command, args); },
    isMac,
    el: node,
    toast: (message, kind) => toasts.push(kind ? [message, kind] : [message]),
  };
  page = { window: { Ditto, devicePixelRatio: pixelRatio }, document: { activeElement: null }, requestAnimationFrame: (run) => run(), setTimeout };
  vm.runInNewContext(source, page);
  // What popup.js's openDialog builds: a box with a title, the body, and a bar of buttons.
  const openDialog = (options) => {
    const box = node('div', `dialog${options.full ? ' full' : ''}`);
    const content = node('div', 'content');
    content.append(options.body);
    const actions = node('div', 'actions');
    const hint = node('span', 'hint', '');
    actions.append(hint);
    for (const button of options.buttons) {
      const made = node('button', `btn${button.primary ? ' primary' : ''}`, button.label);
      made.onClick = button.action;
      actions.append(made);
    }
    box.append(node('h2', null, options.title), content, actions);
    const dialog = { options, box, hint, closed: false, close() { dialog.closed = true; box.isConnected = false; } };
    dialogs.push(dialog);
    return dialog;
  };
  return { qr: Ditto.qr, calls, toasts, dialogs, openDialog };
}

// What `qr_code` answers (app/src/qr.rs): the clip's description, the picture, and how many
// modules wide the picture is.
const CODE = { description: '  https://github.com/sabrogden/Ditto\r\nsecond line ', image: 'data:image/png;base64,AAAA', modules: 41 };
const key = (name, extra = {}) => ({ key: name, altKey: false, ctrlKey: false, metaKey: false, shiftKey: false, preventDefault() { this.prevented = true; }, stopPropagation() { this.stopped = true; }, ...extra });
const settled = () => new Promise((done) => setTimeout(done, 0));

test('the menu item has the wording of Ditto and shows the clip it is given', async () => {
  const { qr, calls, dialogs, openDialog } = load(() => CODE);
  const item = qr.menuItem({ id: 7 }, openDialog);
  assert.equal(item.label, 'View as QRCode');
  assert.equal(item.disabled, false);
  assert.equal(qr.menuItem(undefined, openDialog).disabled, true);
  item.action();
  await settled();
  assert.deepEqual(calls, [['qr_code', { id: 7 }]]);
  assert.equal(dialogs.length, 1);
});

test('the dialog shows the code, names the clip and offers to copy and to save', async () => {
  const { qr, dialogs, openDialog } = load(() => CODE);
  await qr.view({ id: 7 }, openDialog);
  const { options, box, hint } = dialogs[0];
  assert.equal(options.title, 'QR Code');
  assert.equal(options.full, true);
  assert.deepEqual(Array.from(options.buttons, (b) => [b.label, !!b.primary]), [['Copy Image', false], ['Save Image…', false], ['Close', true]]);
  assert.equal(hint.textContent, 'Esc closes');
  const [frame, name, note] = options.body.children;
  const picture = frame.children[0];
  assert.deepEqual([picture.tagName, picture.src, picture.alt], ['IMG', CODE.image, 'QR code of https://github.com/sabrogden/Ditto']);
  assert.equal(name.textContent, 'https://github.com/sabrogden/Ditto\nsecond line');
  assert.equal(note.textContent, 'Make the window larger if a phone cannot read the code.');
  assert.equal(box.attributes['aria-label'], 'QR code of https://github.com/sabrogden/Ditto');
  assert.ok(box.className.split(' ').includes('qr-dialog'));
  assert.deepEqual(box.querySelectorAll('.actions .btn').map((b) => b.title), ['Copy the picture to the clipboard (Ctrl+C)', 'Save the picture as a PNG file (Ctrl+S)', undefined]);
  // The Close button closes.
  options.buttons[2].action();
  assert.equal(dialogs[0].closed, true);
});

test('copying and saving ask the app, and say what happened', async () => {
  const answers = { qr_code: () => CODE, qr_copy_image: () => null, qr_save_image: () => '/home/alex/qr-code-7.png' };
  const { qr, calls, toasts, dialogs, openDialog } = load((command) => answers[command]());
  await qr.view({ id: 7 }, openDialog);
  const [copy, save] = dialogs[0].options.buttons;
  await copy.action();
  await save.action();
  assert.deepEqual(calls.slice(1), [['qr_copy_image', { id: 7 }], ['qr_save_image', { id: 7 }]]);
  assert.deepEqual(toasts, [['Copied to the clipboard'], ['Saved to /home/alex/qr-code-7.png']]);
  // A save that was cancelled says nothing; one that failed says why.
  answers.qr_save_image = () => null;
  await save.action();
  assert.equal(toasts.length, 2);
  answers.qr_save_image = () => { throw 'the disk is full'; };
  answers.qr_copy_image = () => { throw 'not found: clip 7'; };
  await save.action();
  await copy.action();
  assert.deepEqual(toasts.slice(2), [['the disk is full', 'error'], ['not found: clip 7', 'error']]);
  assert.equal(dialogs[0].closed, false);
});

test('the keys of the dialog: copy, save, Enter on the focused button, Tab round the buttons', async () => {
  for (const isMac of [false, true]) {
    const { qr, calls, dialogs, openDialog } = load((command) => (command === 'qr_code' ? CODE : null), { isMac });
    await qr.view({ id: 7 }, openDialog);
    const { box } = dialogs[0];
    const [copy, save, close] = box.querySelectorAll('button');
    const modifier = isMac ? { metaKey: true } : { ctrlKey: true };
    const other = isMac ? { ctrlKey: true } : { metaKey: true };

    // The platform's own modifier, and only that one. The dialog's usual keys never see these.
    const c = key('c', modifier);
    box.fire('keydown', c);
    const s = key('S', modifier);
    box.fire('keydown', s);
    await settled();
    assert.deepEqual(calls.slice(1), [['qr_copy_image', { id: 7 }], ['qr_save_image', { id: 7 }]], `on ${isMac ? 'a Mac' : 'Windows and Linux'}`);
    assert.ok(c.prevented && c.stopped && s.prevented && s.stopped);
    for (const ignored of [key('c', other), key('c'), key('s', { ...modifier, altKey: true }), key('x', modifier)]) {
      box.fire('keydown', ignored);
      assert.ok(!ignored.stopped && !ignored.prevented);
    }
    await settled();
    assert.equal(calls.length, 3);

    // Enter presses the button with the focus, whichever it is.
    save.focus();
    const enter = key('Enter');
    box.fire('keydown', enter);
    assert.deepEqual([copy.clicked, save.clicked, close.clicked, enter.stopped], [0, 1, 0, true]);
    // With the focus on the dialog itself, Enter is left to the dialog (which presses Close).
    box.focus();
    const left = key('Enter');
    box.fire('keydown', left);
    assert.ok(!left.stopped);

    // Tab and Shift+Tab go round the three buttons and never leave.
    const visited = [];
    close.focus();
    for (const shiftKey of [false, false, false, false, true, true, true]) {
      const tab = key('Tab', { shiftKey });
      box.fire('keydown', tab);
      assert.ok(tab.prevented);
      visited.push(page.document.activeElement.textContent);
    }
    assert.deepEqual(visited, ['Copy Image', 'Save Image…', 'Close', 'Copy Image', 'Close', 'Save Image…', 'Copy Image']);
    box.focus();
    box.fire('keydown', key('Tab'));
    assert.equal(page.document.activeElement, copy);
    box.focus();
    box.fire('keydown', key('Tab', { shiftKey: true }));
    assert.equal(page.document.activeElement, close);
  }
});

test('a click beside the buttons leaves the keyboard with the dialog', async () => {
  const { qr, dialogs, openDialog } = load(() => CODE);
  await qr.view({ id: 7 }, openDialog);
  const { box } = dialogs[0];
  const [copy] = box.querySelectorAll('button');
  assert.equal(box.tabIndex, -1);
  // Focus moving inside the dialog is nobody's business.
  copy.focus();
  box.fire('focusout', { relatedTarget: box });
  await settled();
  assert.equal(page.document.activeElement, copy);
  // Focus leaving it is brought back, so that Esc still closes the dialog.
  page.document.activeElement = null;
  box.fire('focusout', { relatedTarget: null });
  await settled();
  assert.equal(page.document.activeElement, box);
  // Not once the dialog is closed.
  page.document.activeElement = null;
  dialogs[0].close();
  box.fire('focusout', { relatedTarget: null });
  await settled();
  assert.equal(page.document.activeElement, null);
});

test('the code is drawn in whole screen pixels and centred on them', async () => {
  // The room a 420 × 520 window leaves for the code starts between two pixels (the title above
  // it is not a whole number of pixels high); the code of 41 modules must not.
  const usual = { left: 25, top: 52.890625, width: 370, height: 371.734375 };
  const cases = [
    // [pixel ratio, room for the code, width of the picture, its left and top within the room]
    [1, usual, '369px', '1px', '1.109375px'], // 9 pixels a module, at 26, 54 on the screen
    [2, usual, '369px', '0.5px', '1.609375px'], // 18 screen pixels a module, at 51, 109
    [1.25, usual, '360.8px', '4.6px', '5.509375px'], // 11 screen pixels a module, at 37, 73
    [1, { left: 10, top: 10, width: 30, height: 200 }, '30px', '0px', '85px'], // no room for a pixel a module
    [1, { left: 10, top: 10.4, width: 300, height: 30.3 }, '30.3px', '135px', '0px'], // nor here: it fills the room and stays in it
  ];
  for (const [pixelRatio, rect, side, left, top] of cases) {
    const { qr, dialogs, openDialog } = load(() => CODE, { pixelRatio });
    // The room is known as soon as the dialog is built, as it is in a browser.
    const sized = (options) => { options.body.children[0].rect = rect; return openDialog(options); };
    await qr.view({ id: 7 }, sized);
    const [frame, , note] = dialogs[0].options.body.children;
    const picture = frame.children[0];
    const near = (got, want) => Math.abs(parseFloat(got) - parseFloat(want)) < 1e-6;
    assert.ok(near(picture.style.width, side) && near(picture.style.height, side), `at ×${pixelRatio}: ${picture.style.width} wide, wanted ${side}`);
    assert.ok(near(picture.style.left, left) && near(picture.style.top, top), `at ×${pixelRatio}: at ${picture.style.left}, ${picture.style.top}, wanted ${left}, ${top}`);
    // The note comes when a module is under three screen pixels.
    assert.equal(note.hidden, parseFloat(side) * pixelRatio / 41 >= 3, `the note at ×${pixelRatio} in ${rect.width} × ${rect.height}`);
  }
});

test('a module is as many whole pixels as fit, or less than one when there is no room', () => {
  const { qr } = load(() => null);
  assert.equal(qr.moduleWidth(370, 41), 9);
  assert.equal(qr.moduleWidth(369, 41), 9);
  assert.equal(qr.moduleWidth(368, 41), 8);
  assert.equal(qr.moduleWidth(41, 41), 1);
  assert.equal(qr.moduleWidth(740, 185), 4);
  // Not room for a pixel a module: the code still fits, whatever that looks like.
  assert.equal(qr.moduleWidth(92.5, 185), 0.5);
  for (const [available, modules] of [[0, 41], [-5, 41], [370, 0], [370, undefined], [NaN, 41], [undefined, undefined]]) {
    assert.equal(qr.moduleWidth(available, modules), 0);
  }
});

test('a clip without a code gets the reason and no dialog', async () => {
  const reason = 'this clip has no text to show as a QR code';
  const { qr, calls, toasts, dialogs, openDialog } = load(() => { throw reason; });
  assert.equal(await qr.view({ id: 9 }, openDialog), null);
  assert.deepEqual(calls, [['qr_code', { id: 9 }]]);
  assert.deepEqual(toasts, [[reason, 'error']]);
  assert.equal(dialogs.length, 0);
});

test('a backend without QR codes is left in peace', async () => {
  // The demo on the website answers commands it does not know with nothing.
  for (const answer of [null, undefined, {}, { description: 'no picture' }]) {
    const { qr, toasts, dialogs, openDialog } = load(() => answer);
    assert.equal(await qr.view({ id: 1 }, openDialog), null);
    assert.deepEqual(toasts, []);
    assert.equal(dialogs.length, 0);
  }
});

test('a clip with nothing but blanks in its description still has a name', async () => {
  const { qr, dialogs, openDialog } = load(() => ({ ...CODE, description: ' \r\n\t ' }));
  await qr.view({ id: 7 }, openDialog);
  const [frame, name] = dialogs[0].options.body.children;
  assert.equal(name.textContent, '(blank)');
  assert.equal(frame.children[0].alt, 'QR code of (blank)');
});

test('a long description is shown whole but read out in brief', async () => {
  // A description can be thousands of characters on one line; emoji are not cut in half.
  const description = `${'😀'.repeat(79)}ab${'c'.repeat(5000)}`;
  const { qr, dialogs, openDialog } = load(() => ({ ...CODE, description }));
  await qr.view({ id: 7 }, openDialog);
  const [frame, name] = dialogs[0].options.body.children;
  assert.equal(name.textContent, description);
  const label = `QR code of ${'😀'.repeat(79)}a…`;
  assert.equal(frame.children[0].alt, label);
  assert.equal(dialogs[0].box.attributes['aria-label'], label);
});
