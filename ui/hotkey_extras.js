// The hot keys beside the one that opens the window (Ditto: the rest of its "Keyboard Shortcuts"
// page, the hot keys of clips and groups, and "Mouse Click" on its "Quick Paste Keyboard" page).
// Both windows load this file: settings.js and shortcuts-options.js take their fields from it, and
// popup.js the hot keys that work in its window.
'use strict';

(function () {
  const D = window.Ditto;
  const { invoke, listen, isMac, el, toast, t } = D;

  const on = (event, handler) => Promise.resolve().then(() => listen(event, handler)).catch(() => {});

  /** A hot key and whether it works everywhere, as Ditto shows it. */
  const shownKey = (accelerator, global) => `${D.prettyAccelerator(accelerator)}${global ? ` - ${t('Global Shortcut Key')}` : ''}`;

  // ---- in the quick-paste window ---------------------------------------------------------------

  const MODIFIER_NAMES = { ctrl: 'Ctrl', control: 'Ctrl', alt: 'Alt', option: 'Alt', shift: 'Shift', super: 'Super', cmd: 'Super', command: 'Super', meta: 'Super', cmdorctrl: isMac ? 'Super' : 'Ctrl', commandorcontrol: isMac ? 'Super' : 'Ctrl' };
  const MODIFIER_ORDER = ['Ctrl', 'Alt', 'Shift', 'Super'];

  /** An accelerator as the fields record it, however it was written: "Ctrl+Alt+KeyV". */
  function canonical(accelerator) {
    const parts = String(accelerator || '').split('+').map((part) => part.trim());
    const key = parts.pop();
    const mods = new Set(parts.map((part) => MODIFIER_NAMES[part.toLowerCase()] || part));
    return [...MODIFIER_ORDER.filter((m) => mods.has(m)), ...[...mods].filter((m) => !MODIFIER_ORDER.includes(m)), key].join('+');
  }

  /**
   * The hot keys in the window. `ctx` is what popup.js lends: its state and what it can do.
   *
   * Every hot key of a clip or a group works in the window, the global ones too (Ditto: m_Accels of
   * its list). Of two that are the same the one that moves into a group goes first, as the last one
   * Ditto loads.
   */
  function inWindow(ctx) {
    const K = D.shortcuts;
    const { S } = ctx;
    let stored = [];
    let byKey = new Map();
    // The modifiers of the hot key that opened the window are still held (Ditto: m_bModifersMoveActive).
    let held = false;
    // Where the window was before a group's hot key opened it (Ditto: m_oldGroupID).
    let before = null;

    /** Ask for them. Whether there was an answer. */
    async function load() {
      let answer = null;
      try {
        answer = await invoke('window_hotkeys');
      } catch (e) {
        /* there are none, then */
      }
      const before = JSON.stringify(stored);
      stored = Array.isArray(answer) ? answer : [];
      byKey = new Map(stored.map((h) => [canonical(h.accelerator), h]));
      // The rows say whose they are.
      if (JSON.stringify(stored) !== before) ctx.redraw();
      return Array.isArray(answer);
    }

    const ofGroup = (id) => stored.filter((h) => h.of !== 'clip' && h.id === id);
    let timer = null;
    const loadSoon = () => { clearTimeout(timer); timer = setTimeout(load, 40); };

    function carryOut(hotkey) {
      if (hotkey.of === 'clip') {
        ctx.paste({ ids: [hotkey.id] });
      } else if (hotkey.of === 'group') {
        ctx.openGroup({ id: hotkey.id });
      } else {
        // "Save/Move To Group": here it is the selection that goes there.
        const ids = ctx.selectedIds();
        if (ids.length) ctx.call('move_to_group', { ids, group_id: hotkey.id }, t('Moved to {group}', { group: ctx.groupName(hotkey.id) })).catch(() => {});
      }
    }

    /** A key was pressed. Whether it is a clip's or a group's hot key. */
    function key(e) {
      if (e.isComposing) return false;
      const hotkey = byKey.get(D.acceleratorFromEvent(e) || '');
      if (!hotkey) return false;
      // Keys one must be able to rely on keep their meaning. In Ditto the list has the keyboard until
      // something is searched for: a key that types is a hot key as long as there is no text.
      const press = K.pressOf(e);
      const types = press ? K.kindOf(press) === 'types' : [...(e.key || '')].length === 1;
      if (types ? ctx.searchText() : K.kindOf(press) === 'fixed') return false;
      if (!e.repeat) carryOut(hotkey);
      return true;
    }

    /**
     * A global hot key was pressed in the window, where it is a key like any other: a clip's or a
     * group's, or one that a command has there.
     */
    function pressed(accelerator) {
      const hotkey = byKey.get(canonical(accelerator));
      if (hotkey) carryOut(hotkey);
      else if (K.fromAccelerator(accelerator)) ctx.press(K.fromAccelerator(accelerator));
    }

    /**
     * The keys that work while the modifiers of the hot key are held, whichever those are (Ditto:
     * m_modifierKeyActions). Whether it was one of them.
     */
    function heldKey(e) {
      if (!held) return false;
      switch (e.key) {
        case 'ArrowUp': ctx.moveCursor(S.cursor - 1); return true;
        case 'ArrowDown': ctx.moveCursor(S.cursor + 1); return true;
        case 'Home': ctx.moveCursor(0); return true;
        case 'End': ctx.moveCursor(S.items.length - 1); return true;
        case 'Escape':
          // Letting go does not paste any more.
          held = false;
          Promise.resolve(invoke('hotkeys_let_go')).catch(() => {});
          return true;
        default: return false;
      }
    }

    const isOpen = (id) => !S.starred && S.scope.kind === 'group' && S.scope.id === id;

    function enter(id) {
      if (isOpen(id)) return;
      before = S.scope;
      S.scope = { kind: 'group', id };
    }

    /** The window was shown. It goes back to where it was before a group's hot key, if it was hidden since. */
    function shown({ again, held: modifiers }) {
      held = !!modifiers;
      if (!again && before) {
        const there = before;
        before = null;
        if (there.kind !== 'group' || S.groups.some((g) => g.id === there.id)) S.scope = there;
      }
    }

    /** The group that the window opens with, if a group's hot key has opened it. Whether one has. */
    function toGroup({ group }) {
      if (group == null) return false;
      enter(group);
      return true;
    }

    /** A group's hot key was pressed and the window is there. */
    function goTo(id) {
      if (id == null || ctx.dialogOpen() || isOpen(id)) return;
      const there = S.scope;
      ctx.openGroup({ id });
      before = there;
    }

    // "Saved new clip ..." comes while another program is in front, and so is told again when the
    // window is opened next. (Ditto shows it beside its icon in the task bar.)
    let missed = null;
    on('hotkey-message', (e) => {
      if (!e.payload) return;
      toast(e.payload);
      missed = document.hasFocus() ? null : { text: e.payload, at: Date.now() };
    });
    on('popup-shown', () => {
      const message = missed;
      missed = null;
      if (message && Date.now() - message.at < 10 * 60 * 1000) setTimeout(() => toast(message.text), 400);
    });

    on('popup-hotkey-pressed', (e) => { if (!ctx.dialogOpen()) pressed(e.payload); });
    on('popup-open-group', (e) => goTo(e.payload));
    on('popup-keys-up', () => { held = false; });
    on('clips-changed', loadSoon);
    on('groups-changed', loadSoon);
    window.addEventListener('blur', () => { held = false; });
    load();

    return {
      key,
      heldKey,
      shown,
      toGroup,
      goTo,
      /** Somebody went somewhere else, and that is where the window stays. */
      stay() { before = null; },
      /** Where the window goes back to when it is opened next, if a group's hot key took it elsewhere. */
      returnsTo: () => before,
      isGlobal: (clip) => stored.some((h) => h.of === 'clip' && h.id === clip.id && h.global),
      shownKey,
      /** The hot key that opens a group. */
      shownKeyOfGroup: (id) => ofGroup(id).filter((h) => h.of === 'group').map((h) => shownKey(h.accelerator, h.global))[0] || '',
      groupHasKey: (id) => ofGroup(id).length > 0,
      /** "Remove Hot Key", which takes both from a group. */
      removeFromGroup: (group) => ctx.call('set_group_properties', { id: group.id, properties: { name: group.name, hotkey: null, hotkey_global: false, move_hotkey: null, move_global: false } }),
      load,
    };
  }

  /** "Properties" of a group (Ditto: "Copy Properties" of one). */
  async function groupProperties(ctx, id) {
    const keys = await ctx.call('group_properties', { id });
    const name = el('input');
    name.type = 'text';
    name.value = ctx.groupName(id) || '';
    const open = D.hotkeyField(t('Hot Key'), keys && keys.hotkey, keys && keys.hotkey_global);
    const move = D.hotkeyField(t('Save/Move To Group'), keys && keys.move_hotkey, keys && keys.move_global);
    const body = el('div', 'properties');
    body.append(ctx.field(t('Item title'), name), open.node, move.node);
    let dialog;
    const save = async () => {
      if (!name.value.trim()) {
        name.focus();
        return;
      }
      try {
        const problems = await invoke('set_group_properties', {
          id,
          properties: { name: name.value, hotkey: open.value || null, hotkey_global: open.global, move_hotkey: move.value || null, move_global: move.global },
        });
        dialog.close();
        (problems || []).forEach((p) => toast(p, 'error'));
      } catch (e) {
        toast(String(e), 'error');
      }
    };
    dialog = ctx.openDialog({
      title: t('Properties'),
      body,
      buttons: [
        { label: t('Cancel'), action: () => dialog.close() },
        { label: t('Save'), primary: true, action: save },
      ],
      initialFocus: name,
    });
  }

  // ---- the Keyboard page of the options ----------------------------------------------------------

  const DEFAULTS = { activate_2: '', activate_3: '', save_clipboard: '', copy_and_save_clipboard: '', copy_and_save_delay_ms: 1000, mouse: {} };

  /**
   * Give `settings.hotkeys_more` everything that is edited here. The app always sends it; this is
   * for a backend that knows nothing of it.
   */
  function complete(settings) {
    const given = settings.hotkeys_more && typeof settings.hotkeys_more === 'object' ? settings.hotkeys_more : {};
    settings.hotkeys_more = { ...DEFAULTS, ...given };
  }

  /** The rows of the page in Ditto's order: those that follow "Activate Ditto", and those that follow "Text Only Paste". */
  function optionRows({ saved, draft, hotkey, number }) {
    complete(saved);
    complete(draft);
    return {
      activate: [hotkey('hotkeys_more.activate_2', t('Open Ditto-RS')), hotkey('hotkeys_more.activate_3', t('Open Ditto-RS'))],
      save: [
        hotkey('hotkeys_more.save_clipboard', t('Save Current Clipboard')),
        hotkey('hotkeys_more.copy_and_save_clipboard', t('Copy And Save Current Clipboard')),
        number('hotkeys_more.copy_and_save_delay_ms', t('Copy and save clipboard delay (ms)'), { min: 0, max: 60000, step: 100 }),
      ],
    };
  }

  // ---- "Mouse Click" (shortcuts-options.js) --------------------------------------------------------

  /** The modifiers that a click can have, as Ditto offers them: Shift, Control and Alt. */
  const clickModifiers = () => (isMac
    ? [['Shift', '⇧', t('Shift')], ['Mod', '⌘', t('Command')], ['Alt', '⌥', t('Option')]]
    : [['Shift', 'Shift', 'Shift'], ['Mod', 'Ctrl', 'Ctrl'], ['Alt', 'Alt', 'Alt']]);

  let ids = 0;

  /**
   * One press of a shortcut: a list with the clicks and, behind it, what can be held down. `first` is
   * the entry above the clicks: "Keyboard Shortcut" where `field` takes keys, or that there is none.
   * `onChange` is told the click, or '' when it is the first entry.
   */
  function pressField({ label, first, field = null, onChange, key }) {
    const K = D.shortcuts;
    const list = el('select');
    list.append(new Option(first, ''), ...[...K.CLICKS].map(([id, name]) => new Option(t(name), id)));
    list.setAttribute('aria-label', label);
    list.dataset.shortcut = key;
    const boxes = clickModifiers().map(([mod, shown, spoken]) => {
      const input = el('input');
      input.type = 'checkbox';
      input.dataset.shortcut = `${key}-${mod.toLowerCase()}`;
      input.setAttribute('aria-label', `${label}: ${spoken}`);
      const box = el('label', 'check');
      box.append(input, shown);
      return { mod, input, box };
    });
    const held = el('span', 'click-modifiers');
    held.append(...boxes.map((b) => b.box));
    const node = el('span', 'press-field');
    node.id = `press-field-${++ids}`;
    node.append(list, ...(field ? [field] : []), held);

    const value = () => (list.value ? [...boxes.filter((b) => b.input.checked).map((b) => b.mod), list.value].join('+') : '');
    // Whoever is told draws it again (`set`).
    for (const control of [list, ...boxes.map((b) => b.input)]) control.addEventListener('change', () => onChange(value()));

    return {
      node,
      list,
      /** Show a press of a shortcut: a click, a key or ''. */
      set(press) {
        const click = K.isClick(press);
        const parts = click ? press.split('+') : [''];
        list.value = parts.pop();
        boxes.forEach((b) => { b.input.checked = parts.includes(b.mod); });
        held.hidden = !click;
        if (field) field.setValue(click ? '' : press);
        if (field) field.hidden = click;
      },
    };
  }

  /**
   * The shortcuts of a command that begin with a click, below those that begin with a key. `ctx` is
   * what shortcuts-options.js lends: `clicks()` and `put(list)` of the selected command, `keyField`
   * for a second press and `say` for the line that tells what happened.
   */
  function clickEditor(ctx) {
    const K = D.shortcuts;
    const box = el('div', 'click-editor');

    function row(index) {
      const name = index ? `${t('Mouse Click')} ${index + 1}` : t('Mouse Click');
      const s = { clicks: '', withSecond: false };
      const node = el('div', 'shortcut-slot');
      node.setAttribute('role', 'group');
      node.setAttribute('aria-label', name);
      const parts = () => s.clicks.split(' ');
      const put = (first, second) => {
        const next = [first, first && second].filter(Boolean).join(' ');
        const others = rows.filter((r) => r.s !== s).map((r) => r.s.clicks);
        if (next && others.includes(next)) {
          ctx.say(t('{keys} is already a shortcut of this command.', { keys: K.inText(K.display(next)) }), true);
          draw();
          return;
        }
        if (!first) s.withSecond = false;
        ctx.say('');
        ctx.put(rows.map((r) => (r.s === s ? next : r.s.clicks)).filter(Boolean));
      };
      const first = pressField({ label: `${name}, ${t('First Keypress')}`, first: t('No shortcut'), onChange: (click) => put(click, parts()[1]), key: `click-${index}` });
      const keys = ctx.keyField(`${name}, ${t('Second Keypress')}`, (key) => put(parts()[0], key));
      const second = pressField({ label: `${name}, ${t('Second Keypress')}`, first: t('Keyboard Shortcut'), field: keys, onChange: (click) => put(parts()[0], click), key: `click-second-${index}` });
      const check = el('input');
      check.type = 'checkbox';
      check.dataset.shortcut = `click-check-${index}`;
      const checkLabel = el('label', 'check');
      checkLabel.append(check, t('Enable Second Keypress'));
      check.addEventListener('change', () => {
        s.withSecond = check.checked;
        if (!s.withSecond && parts()[1]) put(parts()[0], '');
        else draw();
      });
      const top = el('div', 'shortcut-slot-row');
      top.append(el('span', 'shortcut-slot-label', name), first.node);
      const more = el('div', 'shortcut-slot-row second');
      more.append(checkLabel, second.node);
      node.append(top, more);
      return {
        s, node, first,
        draw(clicks) {
          s.clicks = clicks;
          const [one = '', two = ''] = clicks.split(' ');
          if (two) s.withSecond = true;
          if (!one) s.withSecond = false;
          first.set(one);
          second.set(two);
          check.checked = s.withSecond;
          more.hidden = !one;
          second.node.hidden = !s.withSecond;
        },
      };
    }
    const rows = Array.from({ length: K.MAX_CLICKS }, (_, i) => row(i));
    box.append(...rows.map((r) => r.node));

    function draw() {
      const clicks = ctx.clicks();
      rows.forEach((r, i) => {
        r.draw(clicks[i] || '');
        // The second one comes after the first.
        r.node.hidden = i > clicks.length;
      });
    }

    return {
      node: box,
      draw,
      /** Another command was selected. */
      forget() { rows.forEach((r) => { r.s.withSecond = false; }); },
      focus(clicks) { (rows.find((r) => r.s.clicks === clicks) || rows[0]).first.list.focus(); },
    };
  }

  D.hotkeyExtras = { inWindow, groupProperties, shownKey, canonical, complete, optionRows, pressField, clickEditor };
})();
