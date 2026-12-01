// Tests of ui/import_export.js (Ditto's "Import Clip(s)" and "Export Clip(s)") without a browser and
// without npm packages:
//   node --test "tests/ui/*.test.mjs"
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { createRequire } from 'node:module';
import vm from 'node:vm';

const file = (path) => readFileSync(new URL(`../../${path}`, import.meta.url), 'utf8');
const source = file('ui/import_export.js');
// The translator of the interface (ui/i18n.js), which the page loads before this script.
const i18n = createRequire(import.meta.url)('../../ui/i18n.js');

/** The script on a stand-in page. `backend(command, args)` answers what it asks of the app. */
function load(backend = () => null) {
  const calls = [];
  const toasts = [];
  const translator = i18n.createI18n();
  const Ditto = {
    t: translator.t,
    invoke: async (command, args) => {
      // Copied: made inside the script, it is an object of another realm.
      calls.push(args === undefined ? [command] : [command, JSON.parse(JSON.stringify(args))]);
      return backend(command, args);
    },
    toast: (message, kind) => toasts.push(kind ? [message, kind] : [message]),
  };
  vm.runInNewContext(source, { window: { Ditto } });
  return { importExport: Ditto.importExport, calls, toasts };
}

const settled = () => new Promise((done) => setTimeout(done, 0));

test('the submenu has the place and the wording of Ditto', () => {
  const { importExport, calls } = load();
  const menu = importExport.menu([7, 5]);
  assert.equal(menu.label, 'Import/Export');
  assert.deepEqual(Array.from(menu.submenu(), (item) => [item.label, !!item.disabled]), [['Import Clip(s)', false], ['Export Clip(s)', false]]);
  // There is always something to import, but not always something to export.
  assert.deepEqual(Array.from(importExport.menu([]).submenu(), (item) => !!item.disabled), [false, true]);
  assert.equal(importExport.importItem().label, 'Import Clip(s)');
  // The shortcuts are those of the commands.
  const keys = (id) => `the keys of ${id}`;
  assert.deepEqual(Array.from(importExport.menu([1], keys).submenu(), (item) => item.shortcut), ['the keys of import_clips', 'the keys of export_clips']);
  assert.deepEqual(calls, [], 'showing a menu asks nothing of the app');
});

test('the app is asked to import, and to export the selected clips in their order', async () => {
  const { importExport, calls, toasts } = load();
  const [importClips, exportClips] = importExport.menu([7, 5, 9]).submenu();
  importClips.action();
  exportClips.action();
  importExport.importItem().action();
  await settled();
  assert.deepEqual(calls, [['import_clips'], ['export_clips', { ids: [7, 5, 9] }], ['import_clips']]);
  // No answer: nothing was chosen, or the app has shown how it went. (So answers the demo, too.)
  assert.deepEqual(toasts, []);
});

test('how it went is shown, good or bad', async () => {
  const answers = { import_clips: { text: 'Successfully imported 2 clips', error: false }, export_clips: { text: 'cannot be written', error: true } };
  const { importExport, toasts } = load((command) => answers[command]);
  importExport.menu([1]).submenu().forEach((item) => item.action());
  await settled();
  assert.deepEqual(toasts, [['Successfully imported 2 clips'], ['cannot be written', 'error']]);
});

test('a command that fails says why', async () => {
  const { importExport, toasts } = load(() => { throw 'not this time'; });
  importExport.menu([1]).submenu().forEach((item) => item.action());
  await settled();
  assert.deepEqual(toasts, [['not this time', 'error'], ['not this time', 'error']]);
});

test('the entries are in the menus Ditto has them in', () => {
  // popup.js needs a whole page to run; where it puts the entries can be read off.
  const popup = file('ui/popup.js');
  const menuOf = (name, next) => popup.slice(popup.indexOf(`function ${name}(`), popup.indexOf(`function ${next}(`));
  const clipMenu = menuOf('clipMenuItems', 'quickProperty');
  assert.match(clipMenu, /D\.importExport\.menu\(selectedIds\(\), keys\)/);
  // The last submenu, as in Ditto; what Ditto-RS had stays.
  assert.ok(clipMenu.indexOf("t('Properties…')") < clipMenu.indexOf('D.importExport.menu'));
  assert.match(clipMenu, /t\('Save To File…'\)/);
  // "Import Clip(s)" stands above "New Clip".
  const systemMenu = menuOf('systemMenuItems', 'groupMenuItems');
  assert.match(systemMenu, /D\.importExport\.importItem\(keys\)\] : \[\]\),\s*\{ label: t\('New Clip'\)/);
  assert.match(systemMenu, /t\('Import Ditto Database…'\)/);
  assert.match(menuOf('openContextMenu', 'importDitto'), /D\.importExport\.importItem\(menuKeys\)/);
  // The page loads the script before the one that uses it, and the demo answers its commands.
  const page = file('ui/index.html');
  assert.ok(page.indexOf('src="i18n.js"') < page.indexOf('src="import_export.js"') && page.indexOf('src="import_export.js"') < page.indexOf('src="popup.js"'));
  assert.ok(page.includes('src="import_export.js"'));
  const demo = file('site/demo/mock.js');
  for (const command of ['import_clips', 'export_clips']) assert.ok(demo.includes(`${command}: `), command);
});
