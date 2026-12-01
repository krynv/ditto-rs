// Custom clipboard formats: the list under "Supported types" in Options - General, and the panel
// that adds to it (Ditto: Options > Supported Types and its dialog "Add Supported Type").
// settings.js only hooks it in. What a format may be called is decided by the app
// (ditto-core's custom_formats.rs).
'use strict';

(function () {
  const D = window.Ditto;
  const { invoke, el, t } = D;
  const { mark } = D.i18n;

  // As in ditto-core's custom_formats.rs, which has the last word on both.
  const MAX_FORMATS = 24;
  const MAX_NAME_LENGTH = 249;

  // The choices of Ditto's dialog, in its order. They are translated where they are shown.
  const SOURCES = [
    ['current', mark('Current Clipboard Types')],
    ['primary', mark('Primary Clipboard Types')],
    ['custom', mark('Custom Clipboard Type')],
  ];

  // What a format is called by on each system.
  const NAME_HINTS = {
    windows: mark('On Windows a format goes by the name it is registered with, such as XML Spreadsheet.'),
    macos: mark('On macOS a format goes by its uniform type identifier, such as com.adobe.pdf.'),
    linux: mark('On Linux a format goes by its MIME type, such as image/svg+xml.'),
  };

  /** The order of Ditto's list: by the alphabet, whatever the capitals. */
  function sorted(names) {
    const compare = (a, b) => (a < b ? -1 : a > b ? 1 : 0);
    return [...names].sort((a, b) => compare(a.toLowerCase(), b.toLowerCase()) || compare(a, b));
  }

  /**
   * Give the settings a list to edit. The app always sends one; this is for a backend that knows
   * nothing of custom formats.
   */
  function complete(settings) {
    const given = settings.custom_formats && typeof settings.custom_formats === 'object' ? settings.custom_formats : {};
    settings.custom_formats = { ...given, names: Array.isArray(given.names) ? given.names.filter((name) => typeof name === 'string') : [] };
  }

  /** A format's name. It is written by programs: it goes into the page as text and nothing else. */
  const nameOf = (name) => el('span', 'type-name', name);

  /**
   * A control the Tab key gets to. Safari's engine, which draws the window on macOS, passes over
   * buttons and boxes that do not say so themselves while the system's own setting for it is off.
   */
  function reachable(node) {
    node.tabIndex = 0;
    return node;
  }

  function button(label, className, action) {
    const node = reachable(el('button', className, label));
    node.type = 'button';
    node.addEventListener('click', action);
    return node;
  }

  /**
   * What stands below the tick boxes. `ctx` is what settings.js builds its own page with:
   * { saved, draft, info, changed }. The list is a part of the draft like any other option: what
   * is added or deleted here takes effect when it is saved.
   */
  function list({ saved, draft, info, changed }) {
    // The same for both, so that opening the page is not an unsaved change.
    complete(saved);
    complete(draft);
    const names = () => draft.custom_formats.names;
    const commit = (next) => changed('custom_formats', { ...draft.custom_formats, names: sorted(next) });

    const root = el('div', 'types');
    const listBox = el('div');
    const panelBox = el('div');
    // Says what has just been done, for people who do not see it happen.
    const status = el('p', 'hint', '');
    status.setAttribute('role', 'status');
    let panel = null;

    // ---- the list ----

    function remove(index) {
      const name = names()[index];
      commit(names().filter((_, i) => i !== index));
      draw(index);
      status.textContent = t('Deleted {name}', { name });
    }

    /** Draw the list. `focus`: 'add', or the place of the format whose button gets the keyboard. */
    function draw(focus) {
      listBox.textContent = '';
      const current = names();
      const buttons = [];
      if (current.length) {
        const items = el('ul', 'type-list');
        // Safari takes a list without bullets for no list at all unless it is told.
        items.setAttribute('role', 'list');
        items.setAttribute('aria-label', t('Other formats'));
        current.forEach((name, index) => {
          const item = el('li');
          const del = button(t('Delete'), 'btn small danger', () => remove(index));
          del.setAttribute('aria-label', t('Delete {name}', { name }));
          buttons.push(del);
          item.append(nameOf(name), del);
          items.append(item);
        });
        listBox.append(items);
      } else {
        listBox.append(el('p', 'hint', t('No other formats are saved.')));
      }
      const bar = el('div', 'buttons');
      const add = button(t('Add'), 'btn', open);
      add.setAttribute('aria-label', t('Add Supported Type'));
      add.setAttribute('aria-expanded', panel ? 'true' : 'false');
      add.disabled = !!panel || current.length >= MAX_FORMATS;
      bar.append(add, el('span', 'hint', t('{count} of {max}', { count: current.length, max: MAX_FORMATS })));
      listBox.append(bar);
      if (focus === undefined) return;
      // Nothing that had the keyboard is left without passing it on.
      if (typeof focus === 'number' && buttons.length) buttons[Math.min(focus, buttons.length - 1)].focus();
      else if (!add.disabled) add.focus();
      else if (buttons.length) buttons[0].focus();
      else if (panel) panel.focus();
    }

    // ---- "Add Supported Type" ----

    function open() {
      panel = editor();
      status.textContent = '';
      panelBox.textContent = '';
      panelBox.append(panel.node);
      draw();
      panel.start();
    }

    function close(message) {
      panel = null;
      panelBox.textContent = '';
      draw('add');
      status.textContent = message || '';
    }

    function editor() {
      const node = el('div', 'friend-editor type-editor');
      const title = el('h3', null, t('Add Supported Type'));
      title.id = 'type-editor-title';
      node.setAttribute('role', 'group');
      node.setAttribute('aria-labelledby', title.id);
      const area = el('div', 'type-area');
      const error = el('p', 'bad', '');
      error.setAttribute('role', 'alert');
      error.hidden = true;

      let source = 'current';
      let asked = 0;
      let ticks = [];
      let input = null;

      const clear = () => {
        error.textContent = '';
        error.hidden = true;
        if (input) input.removeAttribute('aria-invalid');
      };
      const fail = (message, control) => {
        error.textContent = message;
        error.hidden = false;
        if (control && control === input) input.setAttribute('aria-invalid', 'true');
        if (control) control.focus();
      };

      const again = button(t('Refresh'), 'btn', async () => {
        await show('current');
        status.textContent = error.hidden ? t('The list was read again.') : '';
      });

      /** Show the formats to choose from, or the field for a name. */
      async function show(which) {
        source = which;
        asked += 1;
        const mine = asked;
        clear();
        ticks = [];
        input = null;
        area.textContent = '';
        again.hidden = which !== 'current';
        if (which === 'custom') {
          area.append(...customField());
          return;
        }
        area.append(el('p', 'hint', t('Loading…')));
        let offered = [];
        let problem = '';
        try {
          // The only time the app looks at what is on the clipboard for this, and only at names.
          offered = await invoke('custom_format_choices', { source: which, listed: names() });
        } catch (e) {
          problem = String(e);
        }
        // Something else was chosen meanwhile, or the panel was closed.
        if (mine !== asked || !panel || panel.node !== node) return;
        area.textContent = '';
        if (problem) fail(problem);
        else area.append(...choices(Array.isArray(offered) ? offered.filter((offer) => offer && typeof offer.name === 'string') : []));
      }

      function choices(offered) {
        const free = offered.filter((offer) => !offer.note);
        const others = offered.filter((offer) => offer.note);
        const nodes = [];
        if (free.length) {
          const group = el('div', 'type-choices');
          group.setAttribute('role', 'group');
          group.setAttribute('aria-label', t(SOURCES.find(([id]) => id === source)[1]));
          for (const { name } of free) {
            const label = el('label', 'check');
            const tick = reachable(el('input'));
            tick.type = 'checkbox';
            tick.value = name;
            tick.addEventListener('change', clear);
            label.append(tick, nameOf(name));
            // Ditto adds what is double-clicked in its list.
            label.addEventListener('dblclick', () => {
              tick.checked = true;
              add();
            });
            ticks.push(tick);
            group.append(label);
          }
          nodes.push(group);
        } else {
          nodes.push(el('p', 'hint', source === 'current' && !offered.length ? t('There is nothing on the clipboard.') : t('None of these formats can be added.')));
        }
        if (others.length) {
          const details = el('details', 'type-others');
          details.append(reachable(el('summary', null, t('Formats that cannot be added'))));
          const reasons = el('ul');
          for (const offer of others) reasons.append(el('li', null, offer.note));
          details.append(reasons);
          nodes.push(details);
        }
        return nodes;
      }

      function customField() {
        input = el('input');
        input.type = 'text';
        input.maxLength = MAX_NAME_LENGTH;
        input.spellcheck = false;
        input.setAttribute('autocapitalize', 'off');
        input.setAttribute('autocorrect', 'off');
        input.addEventListener('input', clear);
        const label = el('label', 'field');
        label.append(el('span', null, t('Custom Clipboard Type')), input);
        const hint = el('p', 'hint', t(NAME_HINTS[info && info.os] || NAME_HINTS.linux));
        hint.id = 'type-name-hint';
        input.setAttribute('aria-describedby', hint.id);
        return [label, hint];
      }

      async function add() {
        clear();
        let chosen = [];
        if (source === 'custom') {
          const field = input;
          let name = null;
          let problem = '';
          try {
            name = await invoke('custom_format_check', { name: field.value, listed: names() });
          } catch (e) {
            problem = String(e);
          }
          if (field !== input || !panel || panel.node !== node) return;
          if (problem) {
            fail(problem, field);
            return;
          }
          if (typeof name !== 'string' || !name) {
            fail(t('This version of Ditto-RS cannot save other formats.'), field);
            return;
          }
          chosen = [name];
        } else {
          chosen = ticks.filter((tick) => tick.checked).map((tick) => tick.value);
          if (!chosen.length) {
            fail(t('Tick the formats to add.'), ticks[0]);
            return;
          }
        }
        const next = [...new Set([...names(), ...chosen])];
        if (next.length > MAX_FORMATS) {
          fail(t('The list is full. It can hold {max} formats.', { max: MAX_FORMATS }));
          return;
        }
        commit(next);
        close(t('Added {names}', { names: chosen.join(', ') }));
      }

      const sources = el('div', 'type-sources');
      sources.setAttribute('role', 'radiogroup');
      sources.setAttribute('aria-labelledby', title.id);
      let first = null;
      for (const [id, label] of SOURCES) {
        const wrap = el('label', 'check');
        const radio = reachable(el('input'));
        radio.type = 'radio';
        radio.name = 'type-source';
        radio.value = id;
        radio.checked = id === source;
        radio.addEventListener('change', () => {
          if (radio.checked) show(id);
        });
        // Ditto puts the keyboard in the field. Only for the mouse: with the arrow keys one
        // passes by here on the way to the next choice.
        radio.addEventListener('click', (e) => {
          if (e.detail > 0 && id === 'custom' && input) input.focus();
        });
        if (!first) first = radio;
        wrap.append(radio, t(label));
        sources.append(wrap);
      }

      const bar = el('div', 'buttons');
      bar.append(button(t('Add'), 'btn primary', add), button(t('Cancel'), 'btn', () => close()), again);
      node.addEventListener('keydown', (e) => {
        if (e.key === 'Escape') {
          e.preventDefault();
          close();
        } else if (e.key === 'Enter' && e.target === input && input) {
          e.preventDefault();
          add();
        }
      });
      node.append(title, sources, area, error, bar);
      return {
        node,
        focus: () => first.focus(),
        start() {
          first.focus();
          show(source);
        },
      };
    }

    draw();
    root.append(
      el('p', 'hint', t('Programs put other formats on the clipboard too, such as the cells of a spreadsheet with their formulas. The formats added here are saved as well and pasted with the clip.')),
      listBox,
      panelBox,
      status,
    );
    return root;
  }

  D.customFormats = { list, MAX_FORMATS };
})();
