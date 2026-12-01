// Tests of the formats in Clip Properties (ui/clip-formats.js), in the quick-paste window:
//   node --test "tests/ui/*.test.mjs"
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { clip, openPopup, tick } from './popup-page.mjs';

const FORMATS = [{ name: 'text', size: 11 }, { name: 'rtf', size: 2048 }, { name: 'html', size: 300 }];

/** Clip Properties of a clip with these formats. */
async function properties({ formats = FORMATS, program = {} } = {}) {
  const p = await openPopup({
    clips: [clip(7), clip(8)],
    program: { clip_details: ({ id }) => ({ summary: clip(id), formats, files: [], text: 'x' }), clip_format_md5: ({ name }) => `md5 of ${name}`, ...program },
  });
  await p.press('Enter', 'alt');
  await p.pass(0);
  const list = p.layer.querySelector('.formats');
  const line = list.parent.querySelector('.line');
  return Object.assign(p, {
    list,
    rows: () => list.options.map((row) => (row.selected ? `[${row.text}]` : row.text)),
    select: async (...names) => { for (const row of list.options) row.selected = names.includes(row.value); list.fire('change'); await tick(); },
    button: line.querySelector('.btn'),
    md5: line.querySelector('input'),
    save: () => p.click(p.layer.querySelectorAll('button').find((b) => b.textContent === 'Save')),
  });
}

test('the formats are listed with their sizes, sorted, and the last one is selected', async () => {
  const p = await properties();
  assert.deepEqual(p.rows(), ['html, 300 B', 'rtf, 2.0 KB', '[text, 11 B]']);
  assert.deepEqual([p.list.multiple, p.md5.value, p.md5.readOnly, p.button.textContent, p.button.disabled], [true, 'md5 of text', true, 'Delete', false]);
  assert.deepEqual(p.all('clip_format_md5'), [{ id: 7, name: 'text' }]);
  const labels = p.list.parent.querySelectorAll('label');
  assert.deepEqual(labels.map((l) => [l.textContent, l.htmlFor]), [['Copy Formats', p.list.id], ['Selected format MD5', p.md5.id]]);
});

test('the MD5 is that of the one that is selected, or of the last of several', async () => {
  const p = await properties();
  await p.select('html');
  assert.equal(p.md5.value, 'md5 of html');
  await p.select('html', 'rtf');
  assert.equal(p.md5.value, 'md5 of rtf');
  await p.select();
  assert.deepEqual([p.md5.value, p.button.disabled], ['', true]);
});

test('an answer that comes too late is not shown for another format', async () => {
  const waiting = [];
  const p = await properties({ program: { clip_format_md5: ({ name }) => new Promise((done) => { waiting.push(() => done(`md5 of ${name}`)); }) } });
  await p.select('html');
  waiting[1]();
  await tick();
  waiting[0]();
  await tick();
  assert.equal(p.md5.value, 'md5 of html');
});

test('formats are deleted when the properties are saved', async () => {
  const p = await properties();
  await p.click(p.button);
  assert.deepEqual([p.rows(), p.md5.value, p.all('delete_clip_formats')], [['html, 300 B', '[rtf, 2.0 KB]'], 'md5 of rtf', []]);
  await p.save();
  assert.deepEqual([p.all('delete_clip_formats'), p.dialog()], [[{ id: 7, names: ['text'] }], '']);
});

test('Enter on the button is for the button, and anywhere else it saves', async () => {
  const p = await properties();
  p.button.focus();
  assert.equal((await p.press('Enter')).prevented, false, 'the browser presses it');
  assert.equal(p.all('update_clip_properties').length, 0);
  p.list.focus();
  await p.press('Enter');
  assert.deepEqual([p.all('update_clip_properties').length, p.dialog()], [1, '']);
});

test('several of them at once', async () => {
  const p = await properties();
  await p.select('html', 'text');
  await p.click(p.button);
  assert.deepEqual(p.rows(), ['[rtf, 2.0 KB]']);
  await p.save();
  assert.deepEqual(p.all('delete_clip_formats'), [{ id: 7, names: ['html', 'text'] }]);
});

test('nothing is deleted if the properties are not saved, or if none was', async () => {
  let p = await properties();
  await p.click(p.button);
  await p.press('Escape');
  assert.deepEqual([p.dialog(), p.all('delete_clip_formats')], ['', []]);
  p = await properties();
  await p.save();
  assert.deepEqual([p.dialog(), p.all('update_clip_properties').length, p.all('delete_clip_formats')], ['', 1, []]);
});

test('a title of several lines is not saved as one unless it is changed', async () => {
  const program = { clip_details: () => ({ summary: clip(7, { description: 'one\ntwo' }), formats: FORMATS, files: [], text: 'x' }) };
  let p = await properties({ program });
  await p.save();
  assert.equal(p.all('update_clip_properties')[0].properties.description, 'one\ntwo');
  p = await properties({ program });
  p.layer.querySelectorAll('input')[0].value = 'three';
  await p.save();
  assert.equal(p.all('update_clip_properties')[0].properties.description, 'three');
});

test('a clip keeps one of them', async () => {
  const p = await properties({ formats: [{ name: 'text', size: 1 }] });
  await p.click(p.button);
  assert.deepEqual([p.rows(), p.toast()], [['[text, 1 B]'], 'a clip cannot be empty']);
  await p.save();
  assert.deepEqual(p.all('delete_clip_formats'), []);
});

test('the dialog stays when a format cannot be deleted', async () => {
  const p = await properties({ program: { delete_clip_formats: () => { throw new Error('the database is locked'); } } });
  await p.click(p.button);
  await p.save();
  assert.equal(p.dialog(), 'Clip Properties');
  assert.match(p.toast(), /the database is locked/);
});
