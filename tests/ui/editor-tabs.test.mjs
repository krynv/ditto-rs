// Tests of the editor with several clips in it (ui/editor-tabs.js), in the quick-paste window:
//   node --test "tests/ui/*.test.mjs"
// What is in one tab, the text and its toolbar, is editor.js.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { clip, openPopup, tick } from './popup-page.mjs';

/** The window with the editor open on the first `count` clips, and what can be done there. */
async function edit(count = 1, options = {}) {
  const p = await openPopup(options);
  for (let i = 1; i < count; i++) await p.press('ArrowDown', 'shift');
  await p.press('F2');
  await p.pass(0);
  return withEditor(p);
}

function withEditor(p) {
  const strip = () => p.layer.querySelectorAll('.editor-tab');
  const row = () => p.layer.querySelectorAll('.actions').find((a) => !a.hidden);
  return Object.assign(p, {
    tabs: () => strip().map((b) => (b.getAttribute('aria-selected') === 'true' ? `[${b.textContent}]` : b.textContent)),
    tab: (i) => p.click(strip()[i]),
    area: () => p.layer.querySelectorAll('textarea').find((a) => !a.closest('.editor').classList.contains('away')),
    write: (text) => { p.area().value = text; },
    tool: (label) => p.click(p.layer.querySelectorAll('button').find((b) => b.getAttribute('aria-label') === label)),
    asks: () => (row() && row().querySelector('.question') ? row().querySelector('.question').textContent : ''),
    answer: (label) => p.click(row().querySelectorAll('button').find((b) => b.textContent === label)),
    // The question about the properties of a new clip.
    asked: () => p.layer.querySelector('.editor-over'),
    field: (label) => p.asked().querySelectorAll('label').find((l) => l.textContent.startsWith(label)).querySelectorAll('input, select')[0],
    saved: () => ['new_clip', 'update_clip_text', 'update_clip_rich', 'update_clip_properties', 'copy_clips'].flatMap((c) => p.all(c).map((args) => [c, args])),
  });
}

test('the selected clips are in one tab each', async () => {
  const p = await edit(3);
  assert.deepEqual(p.all('edit_clips'), [{ ids: [1, 2, 3] }]);
  assert.deepEqual([p.dialog(), p.tabs(), p.area().value], ['Edit Clip', ['clip 1', 'clip 2', '[clip 3]'], 'the text of 3']);
  assert.equal(p.document.activeElement, p.area(), 'and the keyboard is in the text');
  await p.tab(0);
  assert.deepEqual([p.tabs(), p.area().value, p.document.activeElement], [['[clip 1]', 'clip 2', 'clip 3'], 'the text of 1', p.area()]);
});

test('a tab has the first characters of the clip for a name', async () => {
  const p = await edit(2, { clips: [clip(1, { description: '\n  a line that is longer than that\nand another' }), clip(2, { description: '🎉🎉🎉🎉🎉🎉🎉🎉🎉🎉🎉🎉🎉🎉🎉🎉🎉' })] });
  assert.deepEqual(p.tabs(), ['a line that is ', `[${'🎉'.repeat(15)}]`]);
});

test('what is written in one tab stays in it', async () => {
  const p = await edit(2);
  p.write('second');
  await p.tab(0);
  p.write('first');
  await p.tab(1);
  assert.equal(p.area().value, 'second');
  await p.press('Enter', 'ctrl');
  assert.deepEqual([p.saved(), p.tabs(), p.area().value], [[['update_clip_text', { id: 2, text: 'second' }]], ['[clip 1]'], 'first']);
});

test('Save keeps the tab open, and what was saved is no change any more', async () => {
  const p = await edit();
  p.write('Other text\nof two lines');
  await p.press('s', 'ctrl');
  assert.deepEqual(p.saved(), [['update_clip_text', { id: 1, text: 'Other text\nof two lines' }]]);
  assert.deepEqual([p.dialog(), p.tabs(), p.toast()], ['Edit Clip', ['[Other text]'], 'Saved']);
  p.clear();
  await p.press('s', 'ctrl');
  await p.tool('Save All');
  assert.deepEqual(p.saved(), [], 'there is nothing to save');
  await p.press('Escape');
  assert.deepEqual([p.dialog(), p.all('set_editing')], ['', [{ on: false }]], 'and nothing to ask');
});

test('Save All saves every tab that was changed', async () => {
  const p = await edit(3);
  p.write('third');
  await p.tab(0);
  p.write('first');
  await p.press('S', 'ctrl', 'shift');
  assert.deepEqual(p.saved(), [['update_clip_text', { id: 1, text: 'first' }], ['update_clip_text', { id: 3, text: 'third' }]]);
  assert.deepEqual([p.tabs(), p.toast()], [['[first]', 'clip 2', 'third'], 'Saved']);
});

test('a name that is not updated stays', async () => {
  const p = await edit();
  const box = p.layer.querySelectorAll('input').find((i) => i.type === 'checkbox');
  assert.deepEqual([box.checked, box.parent.textContent], [true, 'Update clip description on save?']);
  await p.click(box);
  assert.equal(p.all('save_settings')[0].settings.viewer.update_description, false);
  assert.equal(p.all('save_settings')[0].settings.viewer.scale_images, true, 'the rest is as it was');
  p.write('other');
  await p.press('s', 'ctrl');
  assert.deepEqual([p.saved().length, p.tabs()], [1, ['[clip 1]']]);
  // It is remembered.
  await p.press('Escape');
  await p.press('F2');
  assert.equal(p.layer.querySelectorAll('input').find((i) => i.type === 'checkbox').checked, false);
});

test('a new clip is begun beside the others, and its properties are asked for when it is saved', async () => {
  const p = await edit(1, { groups: [{ id: 5, name: 'Work', parent_id: null, clip_count: 0 }] });
  await p.press('n', 'ctrl');
  assert.deepEqual([p.dialog(), p.tabs(), p.area().value], ['New Clip', ['clip 1', '[New]'], '']);
  await p.press('Escape');
  assert.deepEqual([p.dialog(), p.tabs()], ['Edit Clip', ['[clip 1]']], 'an empty one is closed unasked');
  await p.tool('New Clip');
  p.write('Groceries\nmilk');
  await p.press('s', 'ctrl');
  assert.equal(p.asked().querySelector('h2').textContent, 'Clip Properties');
  assert.deepEqual([p.field('Item title').value, p.document.activeElement, p.saved()], ['Groceriesmilk', p.field('Item title'), []]);
  // The rest of the window cannot be reached meanwhile, and comes back.
  assert.ok(p.asked().parent.children.filter((c) => c !== p.asked()).every((c) => c.inert));
  await p.press('Escape');
  assert.deepEqual([p.asked(), p.saved(), p.tabs(), p.area().value], [null, [], ['clip 1', '[New]'], 'Groceries\nmilk'], 'nothing is saved and nothing lost');
  assert.ok(p.area().closest('.editor-page').inert === false && p.document.activeElement === p.area());

  await p.press('s', 'ctrl');
  await p.press('Enter');
  assert.deepEqual(p.saved(), [['new_clip', { text: 'Groceries\nmilk', html: null, group_id: null }]], 'what was left as it is is not saved');
  assert.deepEqual([p.dialog(), p.tabs()], ['Edit Clip', ['clip 1', '[Groceries]']]);
  // From then on it is a clip like any other.
  p.clear();
  p.write('Groceries\nmilk, eggs');
  await p.press('s', 'ctrl');
  assert.deepEqual(p.saved(), [['update_clip_text', { id: 9, text: 'Groceries\nmilk, eggs' }]]);
});

test('the properties that were given to a new clip are saved with it', async () => {
  const clips = [clip(1), clip(9, { description: 'made of the text', quick_paste_text: 'from before', hotkey: 'Ctrl+Alt+KeyK' })];
  const p = withEditor(await openPopup({ clips, groups: [{ id: 5, name: 'Work', parent_id: null, clip_count: 0 }] }));
  await p.press('n', 'ctrl');
  await p.pass(0);
  p.write('text');
  await p.press('Enter', 'ctrl');
  p.field('Item title').value = 'A title';
  await p.click(p.field('Never auto delete'));
  p.field('Group').value = '5';
  await p.press('Enter');
  assert.deepEqual(p.saved(), [
    ['new_clip', { text: 'text', html: null, group_id: 5 }],
    // The same text may have been there before: what it had and was not asked about, it keeps.
    ['update_clip_properties', { id: 9, properties: { description: 'A title', quick_paste_text: 'from before', never_auto_delete: true, hotkey: 'Ctrl+Alt+KeyK' } }],
  ]);
  assert.equal(p.dialog(), '', 'saved and closed');
});

test('a new clip goes into the group that is shown unless another is chosen', async () => {
  const p = withEditor(await openPopup({ groups: [{ id: 5, name: 'Work', parent_id: null, clip_count: 0 }] }));
  await p.press('g', 'ctrl');
  await p.menus.at(-1).find((i) => (i.text || '').includes('Work')).action();
  await tick();
  await p.press('n', 'ctrl');
  await p.pass(0);
  p.write('text');
  await p.press('Enter', 'ctrl');
  assert.equal(p.field('Group').value, '5');
  p.field('Group').value = '';
  await p.press('Enter');
  assert.equal(p.all('new_clip')[0].group_id, null);
});

test('closing a tab closes nothing else, and asks if it was changed', async () => {
  const p = await edit(3);
  await p.tab(1);
  await p.press('Escape');
  assert.deepEqual([p.tabs(), p.asks()], [['[clip 1]', 'clip 3'], '']);
  p.write('changed');
  await p.tool('Close Current Tab');
  assert.equal(p.asks(), "Do you want to save changes to 'clip 1'");
  // Nothing else can be pressed until it is answered.
  assert.equal(p.layer.querySelector('.content').inert, true);
  await p.answer('Cancel');
  assert.deepEqual([p.tabs(), p.area().value, p.layer.querySelector('.content').inert], [['[clip 1]', 'clip 3'], 'changed', false]);
  await p.press('Escape');
  await p.answer('No');
  assert.deepEqual([p.tabs(), p.saved()], [['[clip 3]'], []]);
  p.write('third');
  await p.press('Escape');
  await p.answer('Yes');
  assert.deepEqual([p.dialog(), p.saved()], ['', [['update_clip_text', { id: 3, text: 'third' }]]]);
});

test('closing the window asks tab by tab, until one is to stay', async () => {
  const p = await edit(3);
  p.write('third');
  await p.tab(0);
  p.write('first');
  await p.tool('Close Window');
  assert.equal(p.asks(), "Do you want to save changes to 'clip 1'");
  await p.answer('Yes');
  // The second was not changed. It is closed without a word.
  assert.deepEqual([p.asks(), p.tabs(), p.saved()], ["Do you want to save changes to 'clip 3'", ['[clip 3]'], [['update_clip_text', { id: 1, text: 'first' }]]]);
  await p.answer('Cancel');
  assert.deepEqual([p.tabs(), p.area().value], [['[clip 3]'], 'third']);
  await p.tool('Close Window');
  await p.answer('No');
  assert.deepEqual([p.dialog(), p.saved().length], ['', 1]);
});

test('a new clip that is not saved after all keeps the window open', async () => {
  const p = await edit();
  await p.press('n', 'ctrl');
  p.write('new');
  await p.tool('Close Window');
  assert.equal(p.asks(), "Do you want to save changes to 'new'", 'the first one was not changed');
  await p.answer('Yes');
  await p.press('Escape');
  assert.deepEqual([p.tabs(), p.area().value, p.saved()], [['[New]'], 'new', []]);
});

test('the tabs can be reached with the keyboard', async () => {
  for (const isMac of [false, true]) {
    const p = await edit(3, { isMac });
    const active = () => p.tabs().findIndex((name) => name.startsWith('['));
    await p.pressAt('Backquote', { ctrlKey: true });
    assert.equal(active(), 0);
    await p.pressAt('Backquote', { ctrlKey: true });
    assert.equal(active(), 1);
    await p.pressAt('Backquote', { ctrlKey: true, shiftKey: true });
    await p.pressAt('Backquote', { ctrlKey: true, shiftKey: true });
    assert.equal(active(), 2);
    const main = isMac ? 'meta' : 'ctrl';
    await p.press('2', main);
    assert.equal(active(), 1);
    await p.press('9', main);
    assert.equal(active(), 1, 'there is no ninth');
    // And the strip itself with the arrows.
    p.layer.querySelectorAll('.editor-tab')[1].focus();
    await p.press('ArrowRight');
    assert.deepEqual([active(), p.document.activeElement], [2, p.layer.querySelectorAll('.editor-tab')[2]]);
    await p.press('ArrowRight');
    await p.press('ArrowLeft');
    await p.press('ArrowLeft');
    assert.equal(active(), 1);
  }
});

test('a tab in which something is undone is shown', async () => {
  const p = await edit(3);
  p.layer.querySelectorAll('textarea')[1].fire('input', { inputType: 'historyUndo' });
  assert.deepEqual([p.tabs(), p.document.activeElement], [['clip 1', '[clip 2]', 'clip 3'], p.area()]);
});

test('Shift+Esc and its button save, close and put the clip on the clipboard', async () => {
  const p = await edit(2);
  p.write('second');
  await p.press('Escape', 'shift');
  assert.deepEqual([p.saved(), p.tabs()], [[['update_clip_text', { id: 2, text: 'second' }], ['copy_clips', { ids: [2], plain_text: false }]], ['[clip 1]']]);
  p.clear();
  await p.tool('Save, Close and place on clipboard');
  assert.deepEqual([p.saved(), p.dialog()], [[['copy_clips', { ids: [1], plain_text: false }]], '']);
});

test('a clip that cannot be saved stays open', async () => {
  const p = await edit(2, { program: { update_clip_text: ({ id }) => { if (id === 2) throw new Error('clip not found'); } } });
  p.write('second');
  for (const save of [() => p.press('s', 'ctrl'), () => p.press('Enter', 'ctrl'), () => p.press('Escape', 'shift')]) {
    await save();
    assert.deepEqual([p.tabs(), p.area().value, p.toast()], [['clip 1', '[clip 2]'], 'second', "Error saving clip 'clip 2': Error: clip not found"]);
  }
  assert.equal(p.all('copy_clips').length, 0);
});

test('a save that takes its time is not made twice', async () => {
  let finish;
  const p = await edit(1, { program: { update_clip_text: () => new Promise((done) => { finish = done; }) } });
  p.write('other');
  await p.press('s', 'ctrl');
  await p.press('s', 'ctrl');
  await p.press('Enter', 'ctrl');
  assert.equal(p.saved().length, 1);
  finish();
  await tick();
  assert.deepEqual([p.saved().length, p.dialog()], [1, ''], 'and the tab is closed when it is done');
});

test('what is written while it is being saved is not lost', async () => {
  let finish;
  const p = await edit(1, { program: { update_clip_text: () => new Promise((done) => { finish = done; }) } });
  p.write('first');
  await p.press('s', 'ctrl');
  p.write('first and more');
  finish();
  await tick();
  await p.press('Escape');
  assert.equal(p.asks(), "Do you want to save changes to 'first'");
  await p.answer('Yes');
  assert.deepEqual(p.all('update_clip_text').map((a) => a.text), ['first', 'first and more']);
});

test('clips that other programs edit are not in it', async () => {
  const editing = (answer) => ({ program: { edit_clips: () => ({ own: [], opened: 0, not_editable: 0, problems: [], ...answer }) } });
  let p = await edit(2, editing({ opened: 2 }));
  assert.deepEqual([p.dialog(), p.toast(), p.all('set_editing')], ['', '', []]);
  p = await edit(2, editing({ own: [2], opened: 1 }));
  assert.deepEqual(p.tabs(), ['[clip 2]']);
  p = await edit(1, editing({ not_editable: 1 }));
  assert.deepEqual([p.dialog(), p.toast()], ['', 'This clip cannot be edited']);
  p = await edit(2, editing({ not_editable: 1, opened: 1 }));
  assert.equal(p.toast(), '');
  p = await edit(1, editing({ problems: ['The editor could not be started: no such file'] }));
  assert.deepEqual([p.dialog(), p.toast()], ['', 'The editor could not be started: no such file']);
  // A new clip has no place here either if there is a program for text.
  p = await openPopup({ program: { edit_new_clip: () => true } });
  await p.press('n', 'ctrl');
  assert.equal(p.dialog(), '');
});

test('what is being edited is still there when the window comes back', async () => {
  const p = await edit(2);
  await p.tab(0);
  p.write('half');
  p.search.focus();
  await p.emit('popup-shown', {});
  await tick();
  assert.deepEqual([p.tabs(), p.area().value, p.document.activeElement], [['[clip 1]', 'clip 2'], 'half', p.area()]);
  // So is the question about a new clip.
  await p.press('n', 'ctrl');
  p.write('new');
  await p.press('s', 'ctrl');
  p.search.focus();
  await p.emit('popup-shown', {});
  await tick();
  assert.equal(p.document.activeElement, p.field('Item title'));
});

test('the toolbar has the names and the order of Ditto', async () => {
  const p = await edit();
  const tools = p.layer.querySelector('.editor-tools').querySelectorAll('button');
  assert.deepEqual(tools.map((b) => b.title), ['New Clip (Ctrl+N)', 'Save (Ctrl+S)', 'Save All (Ctrl+Shift+S)', 'Save, Close and place on clipboard (Shift+Esc)', 'Close Current Tab (Esc)', 'Close Window']);
  const mac = (await edit(1, { isMac: true })).layer.querySelector('.editor-tools').querySelectorAll('button');
  assert.deepEqual(mac.slice(0, 3).map((b) => b.title), ['New Clip (⌘N)', 'Save (⌘S)', 'Save All (⇧⌘S)']);
});
