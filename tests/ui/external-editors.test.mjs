// Tests of the programs that clips are edited with, in the options (ui/external-editors.js):
//   node --test "tests/ui/*.test.mjs"
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { makePage } from './fake-page.mjs';
import { tick } from './popup-page.mjs';

/** The section, built with stand-ins for the helpers of settings.js. */
function open({ viewer = { text_editor: '', rtf_editor: '', image_editor: '' }, pick = () => null } = {}) {
  const calls = [];
  const changes = [];
  const page = makePage(['external-editors.js'], { invoke: async (command) => { calls.push(command); return pick(); } });
  const { el, externalEditors } = page.Ditto;
  const row = (label, input) => {
    const node = el('div', 'row');
    node.append(el('span', 'label', label), input);
    return node;
  };
  const built = externalEditors.options({
    draft: { viewer },
    changed: (path, value) => changes.push([path, value]),
    section: (title, ...children) => { const node = el('section'); node.append(el('h2', null, title), ...children.filter(Boolean)); return node; },
    text: (path, label, { placeholder }) => row(label, Object.assign(el('input'), { path, placeholder, value: viewer[path.split('.')[1]] })),
    number: (path, label, more) => row(label, Object.assign(el('input'), { path, ...more })),
    check: (path, label) => row(label, Object.assign(el('input'), { path, type: 'checkbox' })),
  });
  if (built) page.document.body.append(built);
  return { page, built, calls, changes, rows: () => built.querySelectorAll('.row'), field: (label) => built.querySelectorAll('.row').find((r) => r.querySelector('.label').textContent === label) };
}

test('the programs and the delays have the names Ditto has for them', () => {
  const o = open();
  assert.equal(o.built.querySelector('h2').textContent, 'Edit Clip');
  assert.deepEqual(o.rows().map((r) => [r.querySelector('.label').textContent, r.querySelector('input').path]), [
    ['Text editor path', 'viewer.text_editor'],
    ['RTF editor path', 'viewer.rtf_editor'],
    ['Image editor path', 'viewer.image_editor'],
    ['Clip edit save delay after load', 'viewer.save_delay_after_load_seconds'],
    ['Clip edit save delay after Save', 'viewer.save_delay_after_save_seconds'],
    ['Update description on clip edit', 'viewer.update_description'],
  ]);
  // What happens without a program: a picture is never edited here.
  assert.deepEqual(['Text', 'RTF', 'Image'].map((kind) => o.field(`${kind} editor path`).querySelector('input').placeholder), ['None: edit in Ditto-RS', 'None: edit in Ditto-RS', "None: the system's program"]);
  assert.deepEqual([o.field('Clip edit save delay after load').querySelector('input').max, o.field('Clip edit save delay after load').querySelector('input').suffix], [3600, 'seconds']);
});

test('a program can be picked', async () => {
  for (const [kind, path] of [['Text', 'viewer.text_editor'], ['RTF', 'viewer.rtf_editor'], ['Image', 'viewer.image_editor']]) {
    const o = open({ pick: () => '/Applications/An Editor.app' });
    const row = o.field(`${kind} editor path`);
    const browse = row.querySelector('button');
    assert.deepEqual([browse.textContent, browse.getAttribute('aria-label')], ['Browse…', `${kind} editor path: Browse…`]);
    browse.click();
    await tick();
    assert.deepEqual([o.calls, o.changes, row.querySelector('input').value], [['pick_program'], [[path, '/Applications/An Editor.app']], '/Applications/An Editor.app']);
  }
});

test('none is picked, or it goes wrong: nothing is changed', async () => {
  for (const pick of [() => null, () => { throw new Error('no dialog'); }]) {
    const o = open({ pick, viewer: { text_editor: '/usr/bin/x', rtf_editor: '', image_editor: '' } });
    const row = o.field('Text editor path');
    row.querySelector('button').click();
    await tick();
    assert.deepEqual([o.changes, row.querySelector('input').value], [[], '/usr/bin/x']);
  }
});

test('options of a version without them show none', () => {
  const page = makePage(['external-editors.js']);
  assert.equal(page.Ditto.externalEditors.options({ draft: {} }), null);
});
