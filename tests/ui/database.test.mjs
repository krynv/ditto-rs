// Tests of the place of the history in the options, of Backup and Restore Database and of the
// statistics (ui/database.js), by themselves and in the options window (ui/settings.js):
//   node --test "tests/ui/*.test.mjs"
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { makePage } from './fake-page.mjs';
import { openPopup, tick } from './popup-page.mjs';

const clone = (v) => JSON.parse(JSON.stringify(v));
const OWN = '/home/me/.local/share/ditto-rs/history.db';
const viewer = { database_path: '', position: null, size: [300, 300], text_editor: '', rtf_editor: '', image_editor: '', save_delay_after_load_seconds: 3, save_delay_after_save_seconds: 3, update_description: true };

/** The Database page of the options window. `program` answers what the window asks for. */
async function options({ settings = {}, info = {}, program = {}, found = {} } = {}) {
  const calls = [];
  const state = {
    settings: {
      language: 'en', theme: 'light', font_size: 13, ui_zoom: 100, window_width: 420, window_height: 520, last_position: null, max_entries: 500, limit_entries: true, expire_entries: true, expire_days: 5,
      hotkey_activate: '', position_hotkeys: [], search_scopes: {}, quick_paste_keyboard: { keys: {}, double_keystroke_timeout_ms: 350 }, viewer: { ...viewer }, ...settings,
    },
    info: { os: 'linux', version: '1', data_dir: '/home/me/.local/share/ditto-rs', db_path: OWN, database_problem: null, hotkey_problems: [], portable: false, can_paste: true, zoom_supported: true, ...info },
  };
  if (settings.viewer) state.settings.viewer = { ...viewer, ...settings.viewer };
  const answers = {
    get_settings: () => clone(state.settings),
    app_info: () => ({ ...state.info }),
    save_settings: ({ settings: next }) => {
      // The place of the history is for database_move alone, as in the app.
      state.settings = { ...clone(next), viewer: { ...next.viewer, database_path: state.settings.viewer.database_path } };
      return { settings: clone(state.settings), warnings: [] };
    },
    stats: () => ({ clips: 3, groups: 0, data_bytes: 1, db_bytes: 1, total_copies: 1, total_pastes: 1, since: 1, oldest_clip: 1 }),
    more_stats: () => ({ trip: { copies: 12, pastes: 34, since: 86400000 }, last_started: Date.now() - 93780000, clips_sent: 5, clips_received: 6 }),
    database_look: ({ path }) => ({ path, found: found[path] || 'missing', current: path === state.info.db_path && !state.info.database_problem, can_copy: !state.info.database_problem }),
    database_resolve: ({ path }) => (path.includes('$HOME') ? path.replace('$HOME', '/home/me') : null),
    database_move: ({ path, how }) => {
      const before = state.info.db_path;
      state.settings.viewer.database_path = path === OWN ? '' : path;
      const lost = !!state.info.database_problem;
      Object.assign(state.info, { db_path: path.replace('$HOME', '/home/me'), database_problem: null });
      return { settings: clone(state.settings), path: state.info.db_path, before: lost ? null : before, notes: how === 'open' ? ['A note.'] : [] };
    },
    ...program,
  };
  const page = makePage(['shortcuts.js', 'shortcuts-options.js', 'copy_paste.js', 'database.js', 'external-editors.js', 'settings.js'], {
    html: 'settings.html',
    invoke: async (command, args) => { calls.push([command, args]); return answers[command] ? answers[command](args) : null; },
  });
  await tick(6);
  const nav = page.document.getElementById('nav');
  const pageEl = page.document.getElementById('page');
  const o = Object.assign(page, {
    state, pageEl, answers,
    all: (command) => calls.filter(([c]) => c === command).map(([, args]) => args),
    clear: () => { calls.length = 0; },
    go: async (id) => { nav.querySelectorAll('button').find((b) => b.dataset.page === id).click(); await tick(6); },
    field: () => pageEl.querySelectorAll('input').find((i) => i.getAttribute('aria-label') === 'Database Path'),
    hint: () => o.field().closest('.row').querySelector('.hint').textContent,
    type: async (text) => { const f = o.field(); f.value = text; f.fire('input'); await tick(); },
    button: (label) => page.document.body.querySelectorAll('button').find((b) => b.textContent === label),
    press: async (label) => { o.button(label).click(); await tick(8); },
    save: async () => { page.document.getElementById('save').click(); await tick(10); },
    dirty: () => !page.document.getElementById('save').disabled,
    status: () => page.document.getElementById('save-status').textContent,
    question: () => page.document.body.querySelector('.question-box'),
    asks: () => (o.question() ? o.question().querySelector('p').textContent : ''),
    choices: () => o.question().querySelectorAll('button').map((b) => b.textContent),
    toast: () => (page.document.getElementById('toast') || { textContent: '' }).textContent,
  });
  await o.go('database');
  return o;
}

// ---- the path -------------------------------------------------------------------------------------

test('the field shows where the history is, and nothing is changed by that', async () => {
  let o = await options();
  assert.deepEqual([o.field().value, o.dirty(), o.hint()], [OWN, false, 'Environment Variables: $HOME, ~']);
  o = await options({ info: { os: 'windows' } });
  assert.equal(o.hint(), 'Environment Variables: %APPDATA%, %USERPROFILE%');
  // With variables in it as it was typed, and what they come to below.
  o = await options({ settings: { viewer: { database_path: '$HOME/clips.db' } }, info: { db_path: '/home/me/clips.db' } });
  assert.deepEqual([o.field().value, o.hint(), o.dirty()], ['$HOME/clips.db', '/home/me/clips.db', false]);
  o = await options({ settings: { viewer: { database_path: 'clips.db' } }, info: { db_path: '/home/me/.local/share/ditto-rs/clips.db' } });
  assert.equal(o.field().value, '/home/me/.local/share/ditto-rs/clips.db');
});

test('a path that is typed is a change until it is what it was, or empty', async () => {
  const o = await options();
  await o.type('$HOME/sync/clips.db');
  assert.deepEqual([o.dirty(), o.hint()], [true, '/home/me/sync/clips.db']);
  await o.type(`  ${OWN} `);
  assert.equal(o.dirty(), false);
  await o.type('/x.db');
  await o.type('');
  assert.equal(o.dirty(), false, 'emptied, it changes nothing, as in Ditto');
});

test('a history that is there is gone over to', async () => {
  const o = await options({ found: { '/sync/clips.db': 'history' } });
  await o.type('/sync/clips.db');
  await o.save();
  assert.deepEqual([o.asks(), o.all('database_move')], ['', [{ path: '/sync/clips.db', how: 'open' }]]);
  assert.equal(o.status(), `The database is /sync/clips.db now. The database from before is still at ${OWN}. A note.`);
  assert.deepEqual([o.field().value, o.dirty()], ['/sync/clips.db', false]);
  // And back again.
  o.answers.database_look = ({ path }) => ({ path, found: 'history', current: false, can_copy: true });
  await o.type(OWN);
  await o.save();
  assert.deepEqual([o.all('database_move')[1], o.state.settings.viewer.database_path, o.field().value], [{ path: OWN, how: 'open' }, '', OWN]);
});

test('where there is none it is asked what is to become of this one', async () => {
  for (const [choice, how] of [['Copy this history there', 'copy'], ['Create a new database', 'create']]) {
    const o = await options();
    await o.type('/sync/clips.db');
    await o.save();
    assert.equal(o.asks(), 'The database /sync/clips.db does not exist. Create a new database?');
    assert.deepEqual(o.choices(), ['Copy this history there', 'Create a new database', 'Cancel']);
    assert.deepEqual([o.all('save_settings'), o.all('database_move'), o.document.activeElement.textContent], [[], [], 'Copy this history there'], 'nothing has been done yet');
    await o.press(choice);
    assert.deepEqual([o.all('database_move'), o.question()], [[{ path: '/sync/clips.db', how }], null]);
  }
});

test('cancelled, nothing is saved and what was typed is still there', async () => {
  for (const cancel of [(o) => o.press('Cancel'), async (o) => { o.key('Escape'); await tick(6); }]) {
    const o = await options();
    await o.type('/sync/clips.db');
    await o.save();
    await cancel(o);
    assert.deepEqual([o.question(), o.all('save_settings'), o.all('database_move'), o.field().value, o.dirty()], [null, [], [], '/sync/clips.db', true]);
  }
});

test('what is no history is not opened, and it is said why', async () => {
  for (const [found, said] of [
    ['invalid', 'Invalid Database'],
    ['dittos', 'This is a database of Ditto. “Import Ditto Database…” brings its clips over.'],
    ['newer', '/x.db was made by a newer version of Ditto-RS.'],
  ]) {
    const o = await options({ found: { '/x.db': found } });
    await o.type('/x.db');
    await o.save();
    assert.deepEqual([o.status(), o.all('save_settings'), o.all('database_move'), o.field().value, o.dirty()], [said, [], [], '/x.db', true]);
  }
});

test('a history that cannot be had after all leaves everything as it is', async () => {
  const o = await options({ found: { '/x.db': 'history' }, program: { database_move: () => { throw 'Close the editor first: what is in it is a clip of this database.'; } } });
  await o.type('/x.db');
  await o.save();
  assert.deepEqual([o.status(), o.field().value, o.dirty()], ['Close the editor first: what is in it is a clip of this database.', '/x.db', true], 'and it can be tried again');
  assert.equal(o.state.settings.viewer.database_path, '');
});

test('other options are saved without a word about the history', async () => {
  const o = await options({ settings: { viewer: { database_path: '$HOME/clips.db' } }, info: { db_path: '/home/me/clips.db' } });
  await o.go('quick');
  const box = o.pageEl.querySelectorAll('label').find((l) => l.textContent === 'Update description on clip edit').querySelector('input');
  box.click();
  await o.save();
  assert.deepEqual([o.all('database_look'), o.all('database_move'), o.all('save_settings').length, o.status()], [[], [], 1, 'Saved']);
  assert.equal(o.all('save_settings')[0].settings.viewer.update_description, false);
});

test('the same place, typed another way, is no change', async () => {
  const o = await options({ program: { database_look: ({ path }) => ({ path, found: 'history', current: true, can_copy: true }) } });
  await o.type('../ditto-rs/history.db');
  await o.save();
  assert.deepEqual([o.all('database_move'), o.status(), o.field().value], [[], 'Saved', OWN]);
});

test('a history can be picked', async () => {
  const o = await options({ found: { '/picked.db': 'history' }, program: { database_browse: () => '/picked.db' } });
  await o.press('Browse…');
  assert.deepEqual([o.field().value, o.dirty()], ['/picked.db', true]);
  await o.save();
  assert.deepEqual(o.all('database_move'), [{ path: '/picked.db', how: 'open' }]);
  const none = await options({ program: { database_browse: () => null } });
  await none.press('Browse…');
  assert.deepEqual([none.field().value, none.dirty()], [OWN, false]);
});

// ---- while it cannot be opened --------------------------------------------------------------------

const WAITING = { settings: { viewer: { database_path: '/disk/clips.db' } }, info: { db_path: '/disk/clips.db', database_problem: 'unable to open database file' } };

test('a history that cannot be opened is named, and can be opened from there', async () => {
  const o = await options({ ...WAITING, found: { '/disk/clips.db': 'history' } });
  const note = o.pageEl.querySelector('.database-problem');
  assert.match(note.textContent, /^Ditto-RS was unable to open its database, waiting until it can be opened\. Update the path in Options if needed\. Path: \/disk\/clips\.db/);
  assert.match(note.textContent, /unable to open database file/);
  await o.press('Open Database');
  assert.deepEqual(o.all('database_move'), [{ path: '/disk/clips.db', how: 'open' }]);
  assert.equal(o.pageEl.querySelector('.database-problem'), null);
});

test('another one can be begun, but none is copied from nothing', async () => {
  const o = await options(WAITING);
  await o.press('Open Database');
  assert.deepEqual([o.asks(), o.choices()], ['The database /disk/clips.db does not exist. Create a new database?', ['Create a new database', 'Cancel']]);
  await o.press('Create a new database');
  assert.deepEqual(o.all('database_move'), [{ path: '/disk/clips.db', how: 'create' }]);
  assert.equal(o.status(), 'The database is /disk/clips.db now.', 'nothing is said about one that is not there');
});

test('what went wrong is said, and it can be tried again', async () => {
  const o = await options({ ...WAITING, found: { '/disk/clips.db': 'invalid' } });
  await o.press('Open Database');
  assert.deepEqual([o.toast(), o.button('Open Database').disabled, o.all('database_move')], ['Invalid Database', false, []]);
});

test('once it can be opened the page shows it', async () => {
  const o = await options(WAITING);
  o.state.info.database_problem = null;
  await o.emit('database-changed');
  await tick(6);
  assert.equal(o.pageEl.querySelector('.database-problem'), null);
});

test('the quick-paste window says so as well', async () => {
  const p = await openPopup({ info: { database_problem: 'x', db_path: '/disk/clips.db' } });
  const banner = p.document.getElementById('banner');
  assert.equal(banner.hidden, false);
  assert.match(banner.textContent, /^Ditto-RS was unable to open its database, .* Path: \/disk\/clips\.dbOptions…$/);
  await p.click(banner.querySelector('button'));
  assert.equal(p.all('open_settings').length, 1);
});

// ---- what the app has changed by itself -----------------------------------------------------------

test('limits that were raised for a history are not lowered again by unsaved edits', async () => {
  const o = await options();
  await o.go('quick');
  o.pageEl.querySelectorAll('label').find((l) => l.textContent === 'Update description on clip edit').querySelector('input').click();
  assert.equal(o.dirty(), true);
  // A backup is restored from the tray meanwhile.
  Object.assign(o.state.settings, { max_entries: 4000, expire_entries: false, viewer: { ...o.state.settings.viewer, database_path: 'history 2.db', position: [5, 6], size: [400, 400] } });
  await o.emit('settings-changed', clone(o.state.settings));
  await tick(6);
  await o.save();
  const { settings } = o.all('save_settings')[0];
  assert.deepEqual([settings.max_entries, settings.expire_entries, settings.viewer.database_path, settings.viewer.position, settings.viewer.size, settings.viewer.update_description], [4000, false, 'history 2.db', [5, 6], [400, 400], false]);
  assert.deepEqual([o.all('database_look'), o.all('database_move')], [[], []], 'the path in the field is not taken for one that was typed');
});

test('what the user is changing stays as it was typed', async () => {
  const o = await options();
  await o.type('/mine.db');
  await o.emit('settings-changed', { ...clone(o.state.settings), viewer: { ...viewer, database_path: 'history 2.db' } });
  await tick(6);
  assert.equal(o.field().value, '/mine.db');
});

// ---- backup and restore -----------------------------------------------------------------------------

test('Backup and Restore Database say how it went', async () => {
  const o = await options({ program: { backup_database: () => ({ text: 'Backup written to /x.zdb', error: false }), restore_database: () => null } });
  await o.press('Backup Database');
  assert.equal(o.toast(), 'Backup written to /x.zdb');
  await o.press('Restore Database');
  assert.deepEqual([o.all('restore_database').length, o.toast()], [1, 'Backup written to /x.zdb'], 'nothing was chosen, or the app has said it');
  o.answers.restore_database = () => ({ text: '/x.zdb is not a backup of a database.', error: true });
  await o.press('Restore Database');
  assert.deepEqual([o.toast(), o.document.getElementById('toast').className.includes('error')], ['/x.zdb is not a backup of a database.', true]);
});

test('they are in the menu of the quick-paste window, where Ditto has them', async () => {
  const p = await openPopup({ program: { backup_database: () => ({ text: 'Backup written to /x.zdb', error: false }) } });
  await p.press('F9');
  await p.click(p.document.getElementById('menu-button'));
  const items = p.menus.at(-1);
  const names = items.map((i) => (i.item === 'Separator' ? '-' : i.text));
  const at = names.indexOf('Backup Database');
  assert.deepEqual(names.slice(at - 2, at + 4), ['Quick Options', '-', 'Backup Database', 'Restore Database', '-', 'Import Ditto Database…']);
  await items[at].action();
  await tick();
  assert.deepEqual([p.all('backup_database').length, p.toast()], [1, 'Backup written to /x.zdb']);
});

test('another history in the quick-paste window: nothing is left of the one before', async () => {
  const p = await openPopup({ info: { description_window: true } });
  await p.press('F3');
  p.clear();
  await p.emit('database-changed');
  await tick(6);
  assert.deepEqual([p.all('viewer_hide').length, p.all('list_clips').length >= 1, p.all('list_groups').length >= 1], [1, true, true]);
});

// ---- statistics -------------------------------------------------------------------------------------

test('the trip odometer and what there is since the last start', async () => {
  const o = await options();
  const section = (title) => o.pageEl.querySelectorAll('.section').find((s) => s.querySelector('h2') && s.querySelector('h2').textContent === title);
  const figures = (title) => section(title).querySelectorAll('.stat').map((s) => [s.querySelector('.name').textContent, s.querySelector('.value').textContent]);
  assert.deepEqual(figures('Trip Odometer'), [['Copies', '12'], ['Pastes', '34']]);
  assert.deepEqual(figures('Since Last Start'), [['Clips Sent', '5'], ['Clips Received', '6']]);
  assert.match(section('Since Last Start').textContent, /Last Started: .+ {2}- {2}1\.2\.3 \(D\.H\.M\)$/, 'a day, two hours and three minutes');
  assert.match(section('Trip Odometer').textContent, /Counting since/);
  o.answers.more_stats = () => ({ trip: { copies: 0, pastes: 0, since: 1 }, last_started: 1, clips_sent: 0, clips_received: 0 });
  await o.press('Reset');
  assert.equal(o.all('reset_trip').length, 1);
  assert.deepEqual(figures('Trip Odometer'), [['Copies', '0'], ['Pastes', '0']]);
});

/** The Stats page with a history of three clips and a group, and what "Remove All" does to it as the app does. */
async function stats({ removeAll = null } = {}) {
  const history = { saved: { copies: 4, copy_data: 9 }, db_bytes: 2048000, database: 1 };
  const o = await options({
    program: {
      stats: () => ({ clips: history.saved.copies - 1, groups: 1, data_bytes: 1, db_bytes: history.db_bytes, total_copies: 7, total_pastes: 3, since: 1, oldest_clip: 1 }),
      more_stats: () => ({ trip: { copies: 12, pastes: 34, since: 86400000 }, saved: { ...history.saved }, database: history.database, last_started: Date.now(), clips_sent: 5, clips_received: 6 }),
      remove_all: async () => {
        if (removeAll) return removeAll();
        Object.assign(history, { saved: { copies: 0, copy_data: 0 }, db_bytes: 45000 });
        // The app tells the windows before it answers.
        await o.emit('database-changed');
        return null;
      },
    },
  });
  const sections = () => o.pageEl.querySelectorAll('.section');
  const titled = (s) => (s.querySelector('h2') ? s.querySelector('h2').textContent : '');
  const figures = (s) => s.querySelectorAll('.stat').map((f) => [f.querySelector('.name').textContent, f.querySelector('.value').textContent]);
  return Object.assign(o, { history, titles: () => sections().map(titled), figures: (title) => figures(sections().find((s) => titled(s) === title)), saved: () => figures(sections().find((s) => s.querySelector('.stat') && !titled(s))) });
}

test("Ditto's Stats page: the odometer, the trip odometer, what is saved and what there is since the last start", async () => {
  const o = await stats();
  assert.deepEqual(o.titles(), ['Odometer', 'Trip Odometer', '', 'Since Last Start', 'Location', '']);
  assert.deepEqual(o.figures('Odometer'), [['Copies', '7'], ['Pastes', '3']]);
  assert.match(o.pageEl.querySelectorAll('.section')[0].textContent, /Counting since/);
  // Ditto counts the groups among the copies: they are rows of the same table there.
  assert.deepEqual(o.saved(), [['Saved Copies', '4'], ['Saved Copy Data', '9'], ['Database Size', '2.0 MB']]);
  assert.deepEqual(o.figures('Since Last Start'), [['Clips Sent', '5'], ['Clips Received', '6']]);
  // "Clear History" is not Ditto's: "Delete All Non Used Clips" in the tray menu and the window does what it did.
  assert.deepEqual([o.button('Clear History'), o.titles().includes('Statistics')], [undefined, false]);
});

test('Remove All asks as Ditto does, and only OK removes anything', async () => {
  const o = await stats();
  await o.press('Remove All');
  assert.equal(o.asks(), 'This will remove all Copy Entries!\n\nContinue?');
  assert.deepEqual([o.choices(), o.document.activeElement.textContent], [['OK', 'Cancel'], 'OK']);
  await o.press('Cancel');
  o.button('Remove All').click();
  await tick(6);
  o.key('Escape');
  await tick(6);
  assert.deepEqual([o.question(), o.all('remove_all'), o.saved()[0]], [null, [], ['Saved Copies', '4']]);

  await o.press('Remove All');
  await o.press('OK');
  assert.equal(o.all('remove_all').length, 1);
  // As in Ditto: the two figures are emptied and the size of the file, small again, is given in KB.
  assert.deepEqual(o.saved(), [['Saved Copies', ''], ['Saved Copy Data', ''], ['Database Size', '43 KB']]);
  assert.deepEqual(o.figures('Odometer'), [['Copies', '7'], ['Pastes', '3']], 'what was counted stays');
  // They stay empty while the window is open, after another page has been shown as well.
  await o.go('about');
  await o.go('database');
  assert.deepEqual(o.saved()[0], ['Saved Copies', '']);
  // Until another history is open.
  o.history.database = 2;
  await o.emit('database-changed');
  await tick(6);
  assert.deepEqual(o.saved(), [['Saved Copies', '0'], ['Saved Copy Data', '0'], ['Database Size', '44 KB']]);
});

test('Remove All that cannot be done says why, and the figures stay', async () => {
  // The app's answer is the text of the error.
  const o = await stats({ removeAll: () => { throw 'Close the editor first: what is in it is a clip of this database.'; } });
  await o.press('Remove All');
  await o.press('OK');
  assert.equal(o.toast(), 'Close the editor first: what is in it is a clip of this database.');
  assert.deepEqual(o.saved(), [['Saved Copies', '4'], ['Saved Copy Data', '9'], ['Database Size', '2.0 MB']]);
  assert.equal(o.button('Remove All').disabled, false);
});

test('how long that is, as Ditto writes it', async () => {
  const { D } = { D: makePage(['database.js']).Ditto };
  assert.deepEqual([0, 59999, 60000, 3600000, 86399999, 90061000, -5].map(D.database.span), ['0.0.0 (D.H.M)', '0.0.0 (D.H.M)', '0.0.1 (D.H.M)', '0.1.0 (D.H.M)', '0.23.59 (D.H.M)', '1.1.1 (D.H.M)', '0.0.0 (D.H.M)']);
});

test('an app that knows none of it shows the page as it was', async () => {
  const o = await options({ program: { more_stats: () => null }, settings: { viewer: undefined } });
  o.state.settings.viewer = undefined;
  await o.emit('settings-changed', clone(o.state.settings));
  await tick(6);
  assert.deepEqual([o.field(), o.pageEl.querySelector('.path').textContent], [undefined, OWN]);
});
