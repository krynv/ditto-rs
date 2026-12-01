// The options of copying and pasting that Ditto has in its Advanced dialog: the filters that keep
// copies out of the history, the sound of a copy, the keystrokes for programs of their own and the
// smaller ones beside them. settings.js puts them in its pages. What they do is in the app
// (copy_paste.rs), which has the last word on every value.
'use strict';

(function () {
  const D = window.Ditto;
  const { invoke, el, toast, t, isMac } = D;
  const { mark } = D.i18n;

  // As in ditto-core's copy_paste.rs.
  const MAX_REGEX_FILTERS = 15;
  const MAX_PROGRAMS = 100;
  const MAX_STRING = 300;

  // The keystrokes of a program, in the order of Ditto's three defaults. Translated where they are shown.
  const STRINGS = [
    ['paste', 'paste_string', mark('Default paste string'), mark('Paste')],
    ['copy', 'copy_string', mark('Default copy string'), mark('Copy')],
    ['cut', 'cut_string', mark('Default cut string'), mark('Cut')],
  ];
  const DEFAULTS = isMac
    ? { paste_string: '@{VKEY86}', copy_string: '@{VKEY67}', cut_string: '@{VKEY88}' }
    : { paste_string: '^{VKEY86}', copy_string: '^{VKEY67}', cut_string: '^{VKEY88}' };

  /**
   * Give the settings everything that is edited here. The app always sends it; this is for a
   * backend that knows nothing of it.
   */
  function complete(settings) {
    const given = settings.copy_paste && typeof settings.copy_paste === 'object' ? settings.copy_paste : {};
    const list = (value) => (Array.isArray(value) ? value.filter((entry) => entry && typeof entry === 'object') : []);
    const filters = list(given.regex_filters);
    settings.copy_paste = {
      sound_on_copy: '', allow_back_to_back_duplicates: false, support_all_types: false, ignore_images_from: '', ...DEFAULTS,
      save_multi_pastes: false, update_order_on_ctrl_c: false, slugify_separator: '-', ...given,
      regex_filters: Array.from({ length: MAX_REGEX_FILTERS }, (_, i) => ({ regex: '', process_name: '', ...filters[i] })),
      program_strings: list(given.program_strings).map((entry) => ({ program: '', paste: '', copy: '', cut: '', ...entry })),
    };
  }

  /**
   * A control the Tab key gets to. Safari's engine, which draws the window on macOS, passes over
   * buttons and the like that do not say so themselves while the system's own setting for it is off.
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

  /** A field for something that is written for the program, not for people. */
  function field(value, onInput, maxLength) {
    const input = el('input');
    input.type = 'text';
    input.value = value;
    input.spellcheck = false;
    input.setAttribute('autocapitalize', 'off');
    input.setAttribute('autocorrect', 'off');
    if (maxLength) input.maxLength = maxLength;
    input.addEventListener('input', () => onInput(input.value));
    return input;
  }

  function labelled(label, input) {
    const wrap = el('label', 'field');
    wrap.append(el('span', null, label), input);
    return wrap;
  }

  /** What settings.js puts in its pages. `ctx` is what it builds them with. */
  function options({ saved, draft, info, section, text, check, changed }) {
    // The same for both, so that opening a page is not an unsaved change.
    complete(saved);
    complete(draft);
    const mine = () => draft.copy_paste;

    // ---- "Exclude clips by Regular Expressions" ----

    function filters() {
      // Closed to begin with, as in Ditto, unless there is something in it.
      const details = el('details', 'filters');
      const used = () => mine().regex_filters.filter((filter) => filter.regex).length;
      details.open = used() > 0;
      const count = el('span', 'hint', '');
      const showCount = () => { count.textContent = used() ? t('{count} of {max}', { count: used(), max: MAX_REGEX_FILTERS }) : ''; };
      showCount();
      const summary = reachable(el('summary'));
      summary.append(el('h2', null, t('Exclude clips by Regular Expressions')), count);

      const grid = el('div', 'filter-grid');
      mine().regex_filters.forEach((filter, i) => {
        const set = (name) => (value) => {
          changed(`copy_paste.regex_filters.${i}.${name}`, value);
          showCount();
        };
        const row = el('div', 'filter');
        row.append(
          labelled(t('{number} Regex', { number: i + 1 }), field(filter.regex, set('regex'))),
          labelled(t('{number} Process Name', { number: i + 1 }), field(filter.process_name, set('process_name'))),
        );
        grid.append(row);
      });
      details.append(
        summary,
        el('p', 'hint', t('If copied text matches this regular expression then the clip will not be saved to Ditto-RS')),
        el('p', 'hint', t('Process making the copy first must match this before the Regex will be applied (empty or * for all processes) (separate multiples by ;)')),
        grid,
      );
      return section(null, details);
    }

    // ---- "On copy play the sound" ----

    function sound() {
      const row = text('copy_paste.sound_on_copy', t('On copy play the sound'));
      const input = row.querySelector('input');
      input.setAttribute('aria-label', t('On copy play the sound'));
      const browse = button(t('Browse…'), 'btn', async () => {
        try {
          const chosen = await invoke('copy_paste_pick_sound');
          if (!chosen) return;
          input.value = chosen;
          changed('copy_paste.sound_on_copy', chosen);
        } catch (e) {
          toast(String(e), 'error');
        }
      });
      // The field and its button stay together when the row has to wrap.
      const picker = el('div', 'sound-picker');
      row.insertBefore(picker, input);
      picker.append(input, browse);
      return section(null, row);
    }

    // ---- "Send custom strokes Per Application" ----

    function programs() {
      const box = el('div', 'programs');
      // Says what has just been done, for people who do not see it happen.
      const status = el('p', 'hint', '');
      status.setAttribute('role', 'status');
      const commit = (next) => changed('copy_paste.program_strings', next);
      const nameOf = (entry) => entry.program.trim() || t('Program');

      function draw(focus) {
        box.textContent = '';
        const list = mine().program_strings;
        const deleters = [];
        list.forEach((entry, i) => {
          // The list is made anew with every change: an option is a value, not a place to write to.
          const set = (name) => (value) => commit(mine().program_strings.map((e, n) => (n === i ? { ...e, [name]: value } : e)));
          const row = el('div', 'program');
          row.setAttribute('role', 'group');
          row.setAttribute('aria-label', nameOf(entry));
          const name = field(entry.program, set('program'));
          row.append(labelled(t('Program'), name));
          for (const [key, , , label] of STRINGS) row.append(labelled(t(label), field(entry[key], set(key), MAX_STRING)));
          const del = button(t('Delete'), 'btn small danger', () => {
            const gone = nameOf(mine().program_strings[i]);
            commit(mine().program_strings.filter((_, n) => n !== i));
            draw(i);
            status.textContent = t('Deleted {name}', { name: gone });
          });
          deleters.push(del);
          row.append(del);
          box.append(row);
          if (focus === 'new' && i === list.length - 1) name.focus();
        });
        const add = button(t('Add'), 'btn', () => {
          commit([...mine().program_strings, { program: '', paste: '', copy: '', cut: '' }]);
          status.textContent = '';
          draw('new');
        });
        add.disabled = list.length >= MAX_PROGRAMS;
        const bar = el('div', 'buttons');
        bar.append(add);
        box.append(bar);
        // Nothing that had the keyboard is left without passing it on.
        if (typeof focus === 'number') (deleters[Math.min(focus, deleters.length - 1)] || add).focus();
      }

      draw();
      const all = el('div');
      all.append(box, status);
      return all;
    }

    function keystrokes() {
      const win = isMac ? '⌘' : info && info.os === 'linux' ? 'Super' : 'Win';
      return section(
        t('Send custom strokes Per Application'),
        ...STRINGS.map(([, path, label]) => text(`copy_paste.${path}`, t(label))),
        el('p', 'hint', t('^ stands for Ctrl, % for Alt, + for Shift and @ for {win}, each with the key that follows. ~ is Enter. {insert} and {f5} are keys by their names, {vkey} is the key V on every keyboard and {delay} waits a tenth of a second.', { win, insert: '{INS}', f5: '{F5}', vkey: '{VKEY86}', delay: '{DELAY100}' })),
        programs(),
        el('p', 'hint', t('Names look like chrome.exe (Windows), Safari (macOS) or firefox (Linux). A field that is left empty stands for the default.')),
      );
    }

    return {
      backToBack: () => check('copy_paste.allow_back_to_back_duplicates', t('Allow back to back duplicates (if allowing duplicates)')),
      allTypes: () => check('copy_paste.support_all_types', t('Support all types ignoring supported type list (default: false)')),
      pictures: () => text('copy_paste.ignore_images_from', t('Ignore CF_DIB when a clip is detected as text content'), {
        hint: t('Case insensitive. Recommended option is "{programs}"', { programs: info && info.os === 'macos' ? 'Microsoft Excel; Microsoft OneNote; Microsoft PowerPoint' : 'excel.exe; onenote.exe; powerpnt.exe' }),
      }),
      order: () => check('copy_paste.update_order_on_ctrl_c', t('Update clip order on {keys}', { keys: isMac ? '⌘C' : 'Ctrl+C' })),
      multiPastes: () => check('copy_paste.save_multi_pastes', t('Save Multi-Pastes')),
      slug: () => text('copy_paste.slugify_separator', t('Slugify Separator (default: -)')),
      sound,
      filters,
      keystrokes,
    };
  }

  D.copyPaste = { options, complete, MAX_REGEX_FILTERS, MAX_PROGRAMS };
})();
