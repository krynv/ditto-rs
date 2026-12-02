// The Database page of the options as far as the place of the history goes (Ditto: "Database Path" of
// its General page), "Backup Database" and "Restore Database", and Ditto's Stats page.
// settings.js only calls in here; popup.js has the two commands in its menu.
'use strict';

(function () {
  const D = window.Ditto;
  const { invoke, el, toast, t } = D;

  /** What the app says about a backup or a restore ({ text, error }), unless it has said so itself. */
  async function run(command) {
    try {
      const outcome = await invoke(command);
      if (outcome && outcome.text) toast(outcome.text, outcome.error ? 'error' : undefined);
    } catch (e) {
      toast(String(e), 'error');
    }
  }
  const backup = () => run('backup_database');
  const restore = () => run('restore_database');

  /** Ditto's two entries in the menus of its windows. */
  const menuItems = () => [
    { label: t('Backup Database'), action: backup },
    { label: t('Restore Database'), action: restore },
  ];

  /** A path in a text: where the text goes from right to left, the path does not. */
  const inText = (path) => (D.i18n.direction === 'rtl' ? `\u2066${path}\u2069` : path);

  // ---- the path ---------------------------------------------------------------------------------

  /** What the field says: what was typed if there is a variable in it, or else the whole path. */
  function shownPath(saved, info) {
    const typed = (saved.viewer && saved.viewer.database_path) || '';
    return /[%$~]/.test(typed) ? typed : info.db_path;
  }

  /** "Database Path", with its button and the line that says what the variables in it come to. */
  function pathRow({ draft, saved, info, changed }) {
    const row = el('div', 'row');
    const name = el('span', 'label', t('Database Path'));
    const input = el('input');
    input.type = 'text';
    input.spellcheck = false;
    input.setAttribute('aria-label', t('Database Path'));
    const typed = draft.viewer.database_path;
    input.value = typed !== saved.viewer.database_path ? typed : shownPath(saved, info);
    const browse = el('button', 'btn', t('Browse…'));
    browse.title = t('Open Database');
    const hint = el('p', 'hint');
    const variables = info.os === 'windows' ? '%APPDATA%, %USERPROFILE%' : '$HOME, ~';
    let asked = 0;
    const showResolved = async () => {
      asked += 1;
      const mine = asked;
      const resolved = await Promise.resolve(invoke('database_resolve', { path: input.value })).catch(() => null);
      if (mine === asked) hint.textContent = resolved || `${t('Environment Variables')}: ${variables}`;
    };
    const edited = () => {
      const value = input.value.trim();
      // Emptied, it changes nothing, as in Ditto.
      changed('viewer.database_path', !value || value === shownPath(saved, info) ? saved.viewer.database_path : value);
      showResolved();
    };
    input.addEventListener('input', edited);
    browse.addEventListener('click', async () => {
      try {
        const chosen = await invoke('database_browse');
        if (!chosen) return;
        input.value = chosen;
        edited();
      } catch (e) {
        toast(String(e), 'error');
      }
    });
    const picker = el('div', 'path-picker');
    picker.append(input, browse);
    row.append(name, picker, hint);
    showResolved();
    return row;
  }

  /** Ask something over the page. Answers with the `id` of the choice, or null. */
  function ask(message, choices) {
    return new Promise((answer) => {
      const before = document.activeElement;
      const layer = el('div', 'question-layer');
      const box = el('div', 'question-box');
      box.setAttribute('role', 'alertdialog');
      box.setAttribute('aria-modal', 'true');
      const words = el('p', null, message);
      words.id = 'question-words';
      box.setAttribute('aria-labelledby', words.id);
      const buttons = el('div', 'buttons');
      const done = (id) => {
        layer.remove();
        if (before && before.focus) before.focus();
        answer(id);
      };
      for (const { id, label, primary } of choices) {
        const b = el('button', `btn${primary ? ' primary' : ''}`, label);
        b.addEventListener('click', () => done(id));
        buttons.append(b);
      }
      box.append(words, buttons);
      layer.append(box);
      layer.addEventListener('keydown', (e) => {
        e.stopPropagation();
        if (e.key !== 'Escape') return;
        e.preventDefault();
        done(null);
      });
      document.body.append(layer);
      buttons.querySelector('.btn').focus();
    });
  }

  /** What has to be known before the history can be anywhere else (Ditto: COptionsGeneral::OnApply). */
  async function plan(path) {
    const look = await invoke('database_look', { path });
    if (!look || look.current) return null;
    switch (look.found) {
      case 'history': return { path, how: 'open' };
      case 'dittos': throw new Error(t('This is a database of Ditto. “Import Ditto Database…” brings its clips over.'));
      case 'newer': throw new Error(t('{path} was made by a newer version of Ditto-RS.', { path: inText(look.path) }));
      case 'invalid': throw new Error(t('Invalid Database'));
      default: {
        const how = await ask(`${t('The database {path} does not exist.', { path: inText(look.path) })} ${t('Create a new database?')}`, [
          ...(look.can_copy ? [{ id: 'copy', label: t('Copy this history there'), primary: true }] : []),
          { id: 'create', label: t('Create a new database'), primary: !look.can_copy },
          { id: null, label: t('Cancel') },
        ]);
        return how ? { path, how } : false;
      }
    }
  }

  /**
   * Before the options are saved: what is to be done about the path in them. Nothing (null), it is not
   * to be saved after all (false), or { path, how } for move().
   */
  async function beforeSave({ draft, saved }) {
    const typed = draft.viewer ? String(draft.viewer.database_path || '').trim() : '';
    if (!typed || typed === saved.viewer.database_path) return null;
    return plan(typed);
  }

  /** Go over to another history. Answers with the settings there are then, and says what has become of the one before. */
  async function move({ path, how }) {
    const moved = await invoke('database_move', { path, how });
    const text = [t('The database is {path} now.', { path: inText(moved.path) })];
    if (moved.before) text.push(t('The database from before is still at {path}.', { path: inText(moved.before) }));
    return { settings: moved.settings, text: [...text, ...moved.notes].join(' ') };
  }

  /** The "Location" of the page. `moved` is told how a change went that does not wait for "Save". */
  function location({ draft, saved, info, changed, moved }) {
    // Options of a version without the field have nothing to edit.
    if (!draft.viewer) return [el('div', 'path', info.db_path)];
    const parts = [pathRow({ draft, saved, info, changed })];
    if (info.database_problem) {
      const note = el('div', 'database-problem');
      note.setAttribute('role', 'alert');
      note.append(el('p', null, `${t('Ditto-RS was unable to open its database, waiting until it can be opened. Update the path in Options if needed. Path:')} ${inText(info.db_path)}`), el('p', 'hint', info.database_problem));
      const open = el('button', 'btn', t('Open Database'));
      open.addEventListener('click', async () => {
        open.disabled = true;
        try {
          const what = await plan(String(draft.viewer.database_path).trim() || info.db_path);
          if (what) moved(await move(what));
        } catch (e) {
          toast(e.message || String(e), 'error');
        } finally {
          open.disabled = false;
        }
      });
      note.append(open);
      parts.push(note);
    }
    return parts;
  }

  /**
   * What the app has changed by itself (another history was opened, a window was moved) is not part
   * of the unsaved edits. Limits that were raised for a history's sake would otherwise be lowered
   * again with the next "Save", and its clips deleted.
   */
  function adoptApplied(draft, before, applied) {
    const adopt = (to, from, now, key) => { if (JSON.stringify(to[key]) === JSON.stringify(from[key])) to[key] = now[key]; };
    for (const key of ['max_entries', 'expire_entries']) adopt(draft, before, applied, key);
    // The number of the next dragged file counts on by itself.
    if (draft.clip_tools && before.clip_tools && applied.clip_tools) adopt(draft.clip_tools, before.clip_tools, applied.clip_tools, 'drag_number');
    if (!draft.viewer || !before.viewer || !applied.viewer) return;
    for (const key of ['database_path', 'position', 'size']) adopt(draft.viewer, before.viewer, applied.viewer, key);
  }

  // ---- statistics ---------------------------------------------------------------------------------

  /** How long that is in days, hours and minutes, as Ditto writes it. */
  function span(ms) {
    const minutes = Math.max(0, Math.floor(ms / 60000));
    return `${Math.floor(minutes / 1440)}.${Math.floor(minutes / 60) % 24}.${minutes % 60} (D.H.M)`;
  }

  /**
   * The history that "Remove All" has emptied while this window is open ({ database }). Ditto empties
   * "Saved Copies" and "Saved Copy Data" then and gives the size of the file in KB until its options
   * are opened again.
   */
  let removed = null;

  /** Ditto's figures of what is saved, its "Remove All" beside them and the size of the history. */
  function savedSection({ section, stat, redraw }, all, more) {
    const emptied = !!removed && removed.database === more.database;
    const grid = el('div', 'stats');
    grid.append(
      stat(t('Saved Copies'), emptied ? '' : String(more.saved.copies)),
      stat(t('Saved Copy Data'), emptied ? '' : String(more.saved.copy_data)),
      stat(t('Database Size'), emptied ? `${Math.floor(all.db_bytes / 1024)} KB` : D.formatBytes(all.db_bytes)),
    );
    const removeAll = el('button', 'btn danger', t('Remove All'));
    removeAll.addEventListener('click', async () => {
      const sure = await ask(t('This will remove all Copy Entries!\n\nContinue?'), [{ id: 'ok', label: t('OK'), primary: true }, { id: null, label: t('Cancel') }]);
      if (sure !== 'ok') return;
      removeAll.disabled = true;
      const before = removed;
      // Already now: the page is drawn again when the windows are told, which may be before the answer.
      removed = { database: more.database };
      try {
        await invoke('remove_all');
      } catch (e) {
        removed = before;
        toast(String(e), 'error');
      }
      redraw();
    });
    const buttons = el('div', 'buttons');
    buttons.append(removeAll);
    return section(null, grid, buttons);
  }

  /**
   * Ditto's Stats page: the odometer, the trip odometer, what is saved and what there is since the
   * program was started. `stat` builds one figure.
   */
  async function statistics({ section, stat, redraw }) {
    const [all, more] = await Promise.all([invoke('stats'), invoke('more_stats')]);
    const counted = el('div', 'stats');
    counted.append(stat(t('Copies'), String(all.total_copies)), stat(t('Pastes'), String(all.total_pastes)));
    const odometer = section(t('Odometer'), counted, el('p', 'hint', t('Counting since {since}.', { since: D.formatDate(all.since) })));
    if (!more) return [odometer];
    const { trip } = more;
    const grid = el('div', 'stats');
    grid.append(stat(t('Copies'), String(trip.copies)), stat(t('Pastes'), String(trip.pastes)));
    const reset = el('button', 'btn', t('Reset'));
    reset.addEventListener('click', async () => {
      try {
        await invoke('reset_trip');
        redraw();
      } catch (e) {
        toast(String(e), 'error');
      }
    });
    const buttons = el('div', 'buttons');
    buttons.append(reset);
    const since = trip.since ? el('p', 'hint', t('Counting since {since}.', { since: D.formatDate(trip.since) })) : null;

    const start = el('div', 'stats');
    start.append(stat(t('Clips Sent'), String(more.clips_sent)), stat(t('Clips Received'), String(more.clips_received)));
    const started = el('p', 'hint', `${t('Last Started')}: ${D.formatDate(more.last_started)}  -  ${span(Date.now() - more.last_started)}`);
    return [
      odometer,
      section(t('Trip Odometer'), grid, since, buttons),
      more.saved ? savedSection({ section, stat, redraw }, all, more) : null,
      section(t('Since Last Start'), start, started),
    ];
  }

  D.database = { backup, restore, inText, menuItems, location, beforeSave, move, adoptApplied, statistics, span, shownPath };
})();
