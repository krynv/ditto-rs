// "Quick Paste Keyboard" on the Keyboard page of the Options window (Ditto: the options page of
// that name, QuickPasteKeyboard.cpp): the list of commands with their keys, the keys of the
// selected command to change, and the table of what the keys do. What commands and shortcuts are
// is in shortcuts.js; settings.js only hooks this in.
'use strict';

(function () {
  const D = window.Ditto;
  const { el, t, isMac } = D;
  const K = D.shortcuts;

  // What is remembered while the Options window is open, also when the page is drawn again.
  const view = { selected: 'edit_clip', filter: '', scroll: null, focus: '', live: null };

  /**
   * Give the settings everything that is edited here. The app always sends it; this is for a
   * backend that knows nothing of it.
   */
  function complete(settings) {
    const given = settings.quick_paste_keyboard && typeof settings.quick_paste_keyboard === 'object' ? settings.quick_paste_keyboard : {};
    settings.quick_paste_keyboard = { ...given, keys: given.keys || {}, double_keystroke_timeout_ms: K.timeout(settings) };
  }

  /** An element that others are named by, or pointed at. */
  let ids = 0;
  function withId(node) {
    node.id = node.id || `shortcut-${++ids}`;
    return node;
  }

  /** A control that the keyboard finds again when the page is drawn again (after saving, say). */
  function keyed(node, key) {
    node.dataset.shortcut = key;
    return node;
  }

  /** Put these elements in a box, in place of what is in it. */
  function fill(box, ...nodes) {
    box.textContent = '';
    box.append(...nodes);
  }

  function button(label, action) {
    const b = el('button', 'btn', label);
    b.type = 'button';
    b.addEventListener('click', action);
    return b;
  }

  /** Say what a button is about. The word on it goes first, so that it can be said to a voice control. */
  const about = (b, what) => b.setAttribute('aria-label', `${b.textContent}: ${what}`);

  /** Scroll a list, and nothing around it, so that one of its rows can be seen. */
  function keepInView(list, row) {
    if (row.offsetTop < list.scrollTop) list.scrollTop = row.offsetTop;
    else if (row.offsetTop + row.offsetHeight > list.scrollTop + list.clientHeight) list.scrollTop = row.offsetTop + row.offsetHeight - list.clientHeight;
  }

  /** The two sections of the page, built with the helpers of settings.js. */
  function sections({ saved, draft, changed, section, number }) {
    // The same for both, so that opening the page is not an unsaved change.
    complete(saved);
    complete(draft);
    if (D.hotkeyExtras) [saved, draft].forEach(D.hotkeyExtras.complete);
    // Where the keyboard is, if it is here and the page is only drawn again (twice in a row when
    // it is saved).
    const focused = view.live && view.live.list.isConnected && document.activeElement && document.activeElement.dataset && document.activeElement.dataset.shortcut;
    if (focused) view.focus = focused;

    const collator = new Intl.Collator(D.i18n.language, { numeric: true, sensitivity: 'base' });
    // As in Ditto the list is in alphabetical order.
    const items = K.commands(draft).map((command) => ({ command, id: command.id, name: K.nameOf(command) })).sort((a, b) => collator.compare(a.name, b.name));
    const byId = new Map(items.map((item) => [item.id, item]));
    if (!byId.has(view.selected)) view.selected = items[0].id;

    const nameOf = (id) => (byId.has(id) ? byId.get(id).name : id);
    const keysOf = (item) => K.keysOf(draft, item.command);
    /** Its clicks too, which have fields of their own (hotkey_extras.js). */
    const allOf = (item) => K.allOf(draft, item.command);
    const selected = () => byId.get(view.selected);
    let conflicts = K.conflicts(draft);

    // ---- the list of commands ----

    const list = keyed(el('div', 'shortcut-list'), 'list');
    list.tabIndex = 0;
    list.setAttribute('role', 'listbox');
    list.setAttribute('aria-label', t('Commands of the quick-paste window'));
    const shown = () => items.filter((item) => !item.row.hidden);

    for (const item of items) {
      item.row = withId(el('div', 'shortcut-row'));
      item.row.setAttribute('role', 'option');
      item.keys = el('span', 'shortcut-keys');
      item.tags = el('span', 'shortcut-tags');
      item.row.append(el('span', 'shortcut-name', item.name), item.tags, item.keys);
      item.row.addEventListener('click', () => select(item));
      list.append(item.row);
    }

    function drawRow(item) {
      const keys = allOf(item);
      const always = alwaysOf(item) ? t('Always: {keys}', { keys: K.inText(alwaysOf(item)) }) : '';
      const isChanged = !K.isDefault(draft, item.command);
      const inConflict = conflicts.has(item.id);
      fill(item.keys, ...(always ? [el('span', 'shortcut-always', always)] : []), ...keys.map((text) => el('kbd', null, K.display(text))));
      const tags = [inConflict && ['conflict', t('Conflict')], isChanged && ['changed', t('changed')]].filter(Boolean);
      fill(item.tags, ...tags.map(([kind, text]) => el('span', `shortcut-tag ${kind}`, text)));
      item.row.classList.toggle('conflict', inConflict);
      // What is read out: "Edit Clip, Ctrl E, F2, changed".
      const said = [item.name, always, ...keys.map(K.spoken), always || keys.length ? '' : t('No shortcut'), ...tags.map(([, text]) => text)];
      item.row.setAttribute('aria-label', said.filter(Boolean).join(', '));
    }

    /** The key that always carries a command out, in words, or ''. */
    function alwaysOf(item) {
      const fixed = K.FIXED.find((f) => f.command === item.id);
      return fixed ? fixed.keys() : '';
    }

    function drawSelection() {
      for (const item of items) {
        const on = item.id === view.selected;
        item.row.classList.toggle('selected', on);
        item.row.setAttribute('aria-selected', String(on));
      }
      const { row } = selected();
      if (row.hidden) list.removeAttribute('aria-activedescendant');
      else list.setAttribute('aria-activedescendant', row.id);
    }

    function select(item) {
      view.selected = item.id;
      drawSelection();
      keepInView(list, item.row);
      drawEditor();
    }

    // What has been typed in the list to get to a command by its name.
    let typed = '';
    let typedAt = 0;
    function typeAhead(key) {
      const now = Date.now();
      typed = (now - typedAt < 900 ? typed : '') + key.toLocaleLowerCase();
      typedAt = now;
      const rows = shown();
      const at = rows.indexOf(selected());
      // One letter again and again goes through the commands that begin with it.
      const same = [...typed].every((c) => c === typed[0]);
      const wanted = same ? typed[0] : typed;
      const order = [...rows.slice(at + (same ? 1 : 0)), ...rows.slice(0, Math.max(0, at + (same ? 1 : 0)))];
      const found = order.find((item) => item.name.toLocaleLowerCase().startsWith(wanted));
      if (found) select(found);
    }

    list.addEventListener('scroll', () => { view.scroll = list.scrollTop; });
    list.addEventListener('keydown', (e) => {
      if (e.ctrlKey || e.metaKey || e.altKey) return;
      const rows = shown();
      const at = rows.indexOf(selected());
      const page = Math.max(1, Math.floor(list.clientHeight / Math.max(1, selected().row.offsetHeight)) - 1);
      const to = { ArrowDown: at + 1, ArrowUp: at - 1, PageDown: at + page, PageUp: at - page, Home: 0, End: rows.length - 1 }[e.key];
      if (to !== undefined) {
        if (rows.length) {
          select(rows[Math.min(rows.length - 1, Math.max(0, to))]);
          // The list itself may be partly out of sight.
          selected().row.scrollIntoView({ block: 'nearest' });
        }
      } else if (e.key === 'Enter') {
        slots[0].first.focus();
      } else if (e.key.length === 1) {
        typeAhead(e.key);
      } else {
        return;
      }
      e.preventDefault();
    });

    // ---- finding a command ----

    const find = keyed(el('input'), 'find');
    find.type = 'text';
    find.spellcheck = false;
    find.value = view.filter;
    const findLabel = withId(el('span', 'label', t('Find a command or a key')));
    find.setAttribute('aria-labelledby', findLabel.id);
    const count = el('span', 'suffix');
    count.setAttribute('role', 'status');
    const findRow = el('div', 'row');
    findRow.append(findLabel, find, count);
    const nothing = el('p', 'hint shortcut-nothing');
    nothing.setAttribute('role', 'status');

    /** Show the commands that are looked for. The selected one stays while its keys are being changed. */
    function filter(keepSelected = false) {
      const words = view.filter.toLocaleLowerCase().split(/\s+/).filter(Boolean);
      for (const item of items) {
        const text = [item.name, ...allOf(item).map(K.display), alwaysOf(item)].join('\n').toLocaleLowerCase();
        item.row.hidden = !words.every((word) => text.includes(word)) && !(keepSelected && item.id === view.selected);
      }
      const rows = shown();
      count.textContent = words.length ? `${rows.length} / ${items.length}` : '';
      nothing.textContent = rows.length ? '' : t('No command matches “{query}”', { query: view.filter.trim() });
      if (rows.length && selected().row.hidden) select(rows[0]);
      else drawSelection();
    }
    find.addEventListener('input', () => {
      view.filter = find.value;
      filter();
    });
    find.addEventListener('keydown', (e) => {
      if (e.key === 'ArrowDown' || e.key === 'Enter') {
        e.preventDefault();
        list.focus();
      } else if (e.key === 'Escape' && find.value) {
        e.preventDefault();
        find.value = '';
        view.filter = '';
        filter();
      }
    });

    // ---- the selected command ----

    const editor = el('div', 'shortcut-editor');
    editor.setAttribute('role', 'group');
    const title = withId(el('h3'));
    editor.setAttribute('aria-labelledby', title.id);
    const details = el('p', 'hint');
    // What happened to a key that was pressed, also for those who do not see the page.
    const status = el('p', 'shortcut-status');
    status.setAttribute('role', 'status');
    const problems = el('div', 'shortcut-problems');

    /** Say something about the last key, or nothing. */
    function say(text, bad = false) {
      status.textContent = text;
      status.classList.toggle('bad', bad);
    }

    /** The first and the second key of one of the two shortcuts of the selected command. */
    function slot(index) {
      const label = t('Shortcut {number}', { number: index + 1 });
      const s = { index, box: el('div', 'shortcut-slot'), withSecond: false, keys: '' };
      s.box.setAttribute('role', 'group');
      s.box.setAttribute('aria-label', label);

      const parts = () => s.keys.split(' ').filter(Boolean);
      /** The shortcut with another first (0) or second (1) key. Without a first key there is none. */
      const withKey = (which, key) => {
        const [first, second] = which ? [parts()[0], key] : [key, parts()[1]];
        return first ? [first, second].filter(Boolean).join(' ') : '';
      };
      const takenBy = (keys) => (slots.some((other) => other !== s && other.keys === keys) ? t('{keys} is already a shortcut of this command.', { keys: K.inText(K.display(keys)) }) : '');
      const putClick = (click) => {
        const taken = click && takenBy(withKey(1, click));
        if (!taken) put(s, withKey(1, click));
        else drawSlots();
        if (taken) say(taken, true);
      };
      const field = (which, name) => D.hotkeyInput('', (key) => put(s, withKey(which, key)), {
        label: `${label}, ${name}`,
        // The interface size goes first in the window, and where its keys are depends on the
        // keyboard: on a French one Ctrl+6 is Ctrl+-. Any other key that cannot be in a shortcut
        // (AltGr with a letter, say) is refused too, so that it does not look as if nothing had
        // been pressed.
        read: (e) => ['Mod+-', '', 'Mod+Plus'][D.zoomKey(e) + 1] || K.pressOf(e) || (D.acceleratorFromEvent(e) ? 'unknown' : null),
        show: K.display,
        speak: K.spoken,
        refuse: (key) => K.problem(key, which === 1) || takenBy(withKey(which, key)),
        onRefuse: (reason) => say(reason, true),
      });
      s.first = keyed(field(0, t('First Keypress')), `first-${index}`);
      s.second = keyed(field(1, t('Second Keypress')), `second-${index}`);
      // Which can be a click as well.
      s.either = D.hotkeyExtras
        ? D.hotkeyExtras.pressField({ label: `${label}, ${t('Second Keypress')}`, first: t('Keyboard Shortcut'), field: s.second, onChange: putClick, key: `second-click-${index}` })
        : { node: s.second, set: (key) => s.second.setValue(key) };

      s.check = keyed(el('input'), `check-${index}`);
      s.check.type = 'checkbox';
      const checkLabel = el('label', 'check');
      checkLabel.append(s.check, t('Enable Second Keypress'));
      s.check.addEventListener('change', () => {
        s.withSecond = s.check.checked;
        if (!s.withSecond && parts().length > 1) put(s, parts()[0]);
        else drawSlots();
      });

      s.remove = keyed(button(t('Remove'), () => {
        put(s, '');
        say(t('The shortcut was removed.'));
        // The button may have nothing left to remove: the field beside it takes the keyboard.
        (s.box.hidden ? slots[0] : s).first.focus();
      }), `remove-${index}`);
      about(s.remove, label);
      const row = el('div', 'shortcut-slot-row');
      row.append(el('span', 'shortcut-slot-label', label), s.first, s.remove);
      const more = el('div', 'shortcut-slot-row second');
      more.append(checkLabel, s.either.node);
      s.box.append(row, more);
      return s;
    }
    const slots = [slot(0), slot(1)];

    // The shortcuts that begin with a click (Ditto: "Mouse Click").
    const clicks = D.hotkeyExtras && D.hotkeyExtras.clickEditor({
      clicks: () => K.clicksOf(draft, selected().command),
      put: (list) => {
        assignClicks(selected(), list);
        announceConflicts(selected(), list);
      },
      keyField: (label, onChange) => D.hotkeyInput('', onChange, {
        label,
        read: (e) => ['Mod+-', '', 'Mod+Plus'][D.zoomKey(e) + 1] || K.pressOf(e) || (D.acceleratorFromEvent(e) ? 'unknown' : null),
        show: K.display,
        speak: K.spoken,
        refuse: (key) => K.problem(key, true),
        onRefuse: (reason) => say(reason, true),
      }),
      say,
    });

    /** What is in the way of these shortcuts stands below; who cannot see it is told. */
    function announceConflicts(item, list) {
      const found = (conflicts.get(item.id) || []).filter((c) => list.includes(c.keys));
      if (found.length) D.announce(found.map(conflictText).join(' '));
    }

    /** Other keys for one of the shortcuts of the selected command. An empty one closes the gap. */
    function put(changedSlot, keys) {
      const item = selected();
      const next = slots.map((s) => (s === changedSlot ? keys : s.keys)).filter(Boolean);
      if (!keys && changedSlot.index === 0) [slots[0].withSecond, slots[1].withSecond] = [slots[1].withSecond, false];
      assign(item, next);
      say('');
      announceConflicts(item, [keys]);
    }

    function assign(item, keys) {
      store(K.assign(draft, item.command, keys));
    }

    function assignClicks(item, list) {
      changed('hotkeys_more.mouse', K.assignClicks(draft, item.command, list));
      refresh();
    }

    function store(keyboard) {
      changed('quick_paste_keyboard', keyboard);
      refresh();
    }

    function drawSlots() {
      const item = selected();
      const keys = keysOf(item);
      slots.forEach((s, i) => {
        s.keys = keys[i] || '';
        const [first = '', second = ''] = s.keys.split(' ');
        if (second) s.withSecond = true;
        if (!first) s.withSecond = false;
        s.first.setValue(first);
        s.either.set(second);
        s.check.checked = s.withSecond;
        s.check.disabled = !first;
        s.either.node.hidden = !s.withSecond;
        s.remove.disabled = !first;
      });
      // The second shortcut comes after the first one.
      slots[1].box.hidden = !keys.length;
      if (clicks) clicks.draw();
    }

    // Both have nothing left to do afterwards, so something else takes the keyboard.
    const reset = keyed(button(t('Reset'), () => {
      for (const s of slots) s.withSecond = false;
      if (clicks) clicks.forget();
      if (clicks) assignClicks(selected(), K.defaultClicks(selected().command));
      assign(selected(), K.defaults(selected().command));
      say(t('The default keys are back.'));
      slots[0].first.focus();
    }), 'reset');
    const resetAll = keyed(button(t('Reset All'), () => {
      for (const s of slots) s.withSecond = false;
      if (clicks) clicks.forget();
      if (clicks) changed('hotkeys_more.mouse', {});
      store(K.resetAll(draft));
      say(t('All commands have their default keys again.'));
      list.focus();
    }), 'reset-all');

    function conflictText(c) {
      const keys = K.inText(K.display(c.keys));
      const other = nameOf(c.other);
      switch (c.kind) {
        case 'same': return t('{keys} is also a shortcut of “{other}”. Only “{winner}” gets it.', { keys, other, winner: nameOf(c.winner) });
        case 'waits': return t('{keys} is also the first key of {longer} (“{other}”): it waits a moment to see whether the second one follows.', { keys, longer: K.inText(K.display(c.longer)), other });
        case 'delays': return t('{shorter} (“{other}”) waits a moment, because {keys} begins with it.', { shorter: K.inText(K.display(c.shorter)), other, keys });
        default: return t('{keys} is the global hot key “{name}”, which goes first.', { keys: K.inText(K.display(c.press)), name: c.name });
      }
    }

    function drawProblems() {
      const item = selected();
      fill(problems, ...(conflicts.get(item.id) || []).map((c) => {
        const line = el('div', 'shortcut-problem');
        line.append(el('p', null, conflictText(c)));
        if (c.kind === 'same') {
          const other = byId.get(c.other);
          line.append(button(t('Remove it from “{command}”', { command: other.name }), () => {
            const click = K.beginsWithClick(c.keys);
            if (click) assignClicks(other, K.clicksOf(draft, other.command).filter((keys) => keys !== c.keys));
            else assign(other, keysOf(other).filter((keys) => keys !== c.keys));
            say(t('{keys} has been removed from “{command}”.', { keys: K.inText(K.display(c.keys)), command: other.name }));
            if (click) clicks.focus(c.keys);
            else slots[Math.max(0, slots.findIndex((s) => s.keys === c.keys))].first.focus();
          }));
        }
        return line;
      }));
    }

    function drawEditor() {
      const item = selected();
      title.textContent = item.name;
      for (const s of slots) s.withSecond = false;
      if (clicks) clicks.forget();
      say('');
      drawDetails();
    }

    function drawDetails() {
      const item = selected();
      const always = alwaysOf(item);
      const standard = [...K.defaults(item.command), ...K.defaultClicks(item.command)].map(K.display).join(', ');
      const standards = standard ? K.inText(standard) : t('No shortcut');
      details.textContent = [always && t('Always: {keys}', { keys: K.inText(always) }), t('Default: {keys}', { keys: standards })].filter(Boolean).join(' - ');
      about(reset, item.name);
      reset.disabled = K.isDefault(draft, item.command);
      resetAll.disabled = items.every((other) => K.isDefault(draft, other.command));
      drawSlots();
      drawProblems();
    }

    const buttons = el('div', 'buttons');
    buttons.append(reset, resetAll);
    editor.append(title, details, el('p', 'shortcut-lead', t('Shortcuts for selected command:')), ...slots.map((s) => s.box), ...(clicks ? [clicks.node] : []), status, problems, buttons);

    // ---- the table of keys ----

    const table = el('table', 'keys');
    const head = el('thead');
    const headRow = el('tr');
    for (const text of [t('Hot Key'), t('Action'), '']) {
      const cell = el(text ? 'th' : 'td', null, text);
      if (text) cell.scope = 'col';
      headRow.append(cell);
    }
    head.append(headRow);
    const body = el('tbody');
    table.append(head, body);

    /** What the keys do in the window, with the ones the commands have now. */
    function drawTable() {
      const of = (id) => allOf(byId.get(id)).map(K.display);
      const either = (id) => {
        const keys = of(id);
        // The words of the line as it was written for F2.
        return keys.length === 2 ? [t('F2 or {shortcut}', { shortcut: keys[0] }).replace('F2', () => keys[1])] : keys;
      };
      const positions = Array.from({ length: 10 }, (_, i) => byId.get(`paste_position_${i + 1}`));
      const allDefault = positions.every((item) => K.isDefault(draft, item.command));
      const ten = allDefault ? [`${of('paste_position_1')[0]} … ${of('paste_position_10')[0]}`] : positions.flatMap((item) => keysOf(item).slice(0, 1).map(K.display));
      const fixed = new Map(K.FIXED.map((f) => [f.what, f]));
      const always = (what) => {
        const f = fixed.get(what);
        fixed.delete(what);
        return [[f.keys()], t(what), true];
      };
      // More keys for what a fixed key does.
      const ifAny = (id, what) => (of(id).length ? [[of(id), what]] : []);
      // A row is keys, what they do, and whether that is fixed.
      const rows = [
        always('Paste the selected clip(s)'),
        ...ifAny('paste_selected', t('Paste the selected clip(s)')),
        [of('paste_selected_plain_text'), t('Paste as plain text')],
        [ten, t('Paste clip 1 to 10')],
        always('Move the selection'),
        always('Select several clips (pasted together)'),
        always('Delete the selected clip(s)'),
        ...ifAny('delete_selected', t('Delete the selected clip(s)')),
        [either('edit_clip'), t('Edit clip')],
        [of('compare_selected_clips'), t('Compare selected clips')],
        [of('view_full_description'), t('View the full clip')],
        [of('new_clip'), t('New clip')],
        [[...of('new_group_selection'), ...of('new_group')].length ? [[of('new_group_selection')[0] || '-', of('new_group')[0] || '-'].join(' / ')] : [], t('New group from the selection / new group')],
        [of('view_groups'), t('Switch group')],
        [of('copy_selection'), t('Copy to the clipboard without pasting')],
        [of('clip_properties'), t('Clip properties')],
        [of('toggle_show_persistent'), t('Keep the window open')],
        always('Clear the search, then close'),
        ...ifAny('close_window', t('Clear the search, then close')),
        ...ifAny('show_context_menu', t('Show Context Menu')),
      ];
      // The rest of what is fixed, in its order.
      for (const f of K.FIXED) if (fixed.has(f.what) && !f.hidden) rows.push([[f.keys()], t(f.what), true]);
      fill(body, ...rows.map(([keys, what, isFixed]) => {
        const row = el('tr');
        const cell = el('td');
        if (keys.length) keys.forEach((text, i) => cell.append(...(i ? [' '] : []), el('kbd', null, text)));
        else cell.append(el('span', 'muted', t('No shortcut')));
        row.append(cell, el('td', null, what), el('td', 'shortcut-fixed', isFixed ? t('fixed') : ''));
        return row;
      }));
    }

    // ---- all together ----

    /** After a change of the settings, here or elsewhere on the page. */
    function refresh() {
      conflicts = K.conflicts(draft);
      items.forEach(drawRow);
      warning.hidden = !conflicts.size;
      filter(true);
      drawDetails();
      drawTable();
    }

    const pageOf = (node) => node.closest('.section');
    const warning = el('p', 'shortcut-warning', t('Some keys are used more than once. Look for “Conflict” in the list.'));
    const grid = el('div', 'shortcut-grid');
    const left = el('div');
    left.append(list, nothing);
    grid.append(left, editor);

    title.textContent = selected().name;
    refresh();
    view.live = { refresh, list };
    // Once the page is on the screen: the list where it was or, the first time, at the selected
    // command, and the keyboard where it was.
    const scroll = view.scroll;
    requestAnimationFrame(() => {
      if (view.live.list !== list) return; // drawn again meanwhile
      const { focus } = view;
      view.focus = '';
      if (!list.isConnected) return;
      if (scroll !== null) list.scrollTop = scroll;
      else if (!selected().row.hidden) keepInView(list, selected().row);
      const control = focus && document.activeElement === document.body && pageOf(list).querySelector(`[data-shortcut="${focus}"]`);
      if (control) control.focus({ preventScroll: true });
    });

    return [
      section(
        t('Quick Paste Keyboard'),
        el('p', 'hint', t('Choose a command, then click a field or press Enter on it and press the keys. A command can have two shortcuts and a shortcut can be two keys pressed one after the other. The first shortcut is the one the menus show.')),
        findRow,
        warning,
        grid,
        number('quick_paste_keyboard.double_keystroke_timeout_ms', t('Double shortcut keystroke timeout'), { min: K.TIMEOUT_MS.min, max: K.TIMEOUT_MS.max, step: 50, suffix: 'ms' }),
        el('p', 'hint', t('This is how long a shortcut of two keys waits for the second one.')),
      ),
      section(
        t('In the quick-paste window'),
        table,
        el('p', 'hint', t('What is marked “fixed” cannot be assigned, so that you can always search, choose, paste and close. The keys of dialogs and of the compare window are fixed as well.')),
        isMac ? el('p', 'hint', t('With a digit ⌃ does the same as ⌘.')) : null,
      ),
    ];
  }

  /** Another option has changed, a global hot key perhaps. */
  function optionChanged() {
    if (view.live && view.live.list.isConnected) view.live.refresh();
  }

  D.shortcutOptions = { sections, optionChanged };
})();
