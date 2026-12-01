// Options window: one page per Ditto options tab, edited as a draft and saved together.
'use strict';

(function () {
  const D = window.Ditto;
  const { invoke, listen, el, toast, t, tn } = D;
  const { mark } = D.i18n;

  let saved = null;
  let draft = null;
  let info = null;
  let languages = { strings: 0, languages: [] };
  let current = 'general';
  // Ditto's own ten labels, so that its translations of them apply.
  const POSITIONS = [mark('Position 1'), mark('Position 2'), mark('Position 3'), mark('Position 4'), mark('Position 5'), mark('Position 6'), mark('Position 7'), mark('Position 8'), mark('Position 9'), mark('Position 10')];
  const pageEl = document.getElementById('page');

  const clone = (v) => JSON.parse(JSON.stringify(v));
  const get = (obj, path) => path.split('.').reduce((o, k) => (o == null ? o : o[k]), obj);
  const set = (obj, path, value) => {
    const keys = path.split('.');
    let o = obj;
    keys.slice(0, -1).forEach((k) => { o = o[k]; });
    o[keys[keys.length - 1]] = value;
  };

  // ---- form controls --------------------------------------------------------------------

  function changed(path, value) {
    set(draft, path, value);
    if (path === 'theme' || path === 'font_size') D.applyAppearance(draft);
    // A hot key may be in the way of a shortcut now.
    if (path !== 'quick_paste_keyboard' && path !== 'hotkeys_more.mouse') D.shortcutOptions.optionChanged();
    refreshDependents();
    updateSaveBar();
  }

  // [element, path]: the element is enabled only while the setting at `path` is on.
  const dependents = [];
  function refreshDependents() {
    for (const [node, path] of dependents) node.disabled = !get(draft, path);
  }

  /** Name `control` after the visible `label` node (and after itself too when it shows a value of its own). */
  let labelIds = 0;
  function nameAfter(control, label, { withOwnText = false } = {}) {
    label.id = label.id || `label-${++labelIds}`;
    if (withOwnText) control.id = control.id || `control-${labelIds}`;
    control.setAttribute('aria-labelledby', withOwnText ? `${label.id} ${control.id}` : label.id);
    return control;
  }

  function check(path, label, hint) {
    const row = el('div', 'row');
    const lab = el('label', 'check');
    const input = el('input');
    input.type = 'checkbox';
    input.checked = !!get(draft, path);
    input.addEventListener('change', () => changed(path, input.checked));
    lab.append(input, label);
    row.append(lab);
    if (hint) row.append(el('p', 'hint', hint));
    return row;
  }

  function numberInput(path, { min = 0, max = 1e9, step = 1, scale = 1 } = {}) {
    const input = el('input');
    input.type = 'number';
    input.min = String(min);
    input.max = String(max);
    input.step = String(step);
    input.value = String(Math.round((get(draft, path) / scale) * 100) / 100);
    input.addEventListener('change', () => {
      let v = Number(input.value);
      if (!Number.isFinite(v)) v = min;
      v = Math.min(max, Math.max(min, v));
      input.value = String(v);
      changed(path, Math.round(v * scale));
    });
    return input;
  }

  function number(path, label, opts = {}) {
    const row = el('div', 'row');
    const name = el('span', 'label', label);
    row.append(name, nameAfter(numberInput(path, opts), name));
    if (opts.suffix) row.append(el('span', 'suffix', opts.suffix));
    return row;
  }

  /** A checkbox followed by the number it enables ("Maximum number of saved copies [500]"). */
  function checkNumber(flagPath, label, numPath, opts = {}) {
    const row = el('div', 'row');
    const lab = el('label', 'check label');
    const box = el('input');
    box.type = 'checkbox';
    box.checked = !!get(draft, flagPath);
    box.addEventListener('change', () => changed(flagPath, box.checked));
    lab.append(box, label);
    const input = nameAfter(numberInput(numPath, opts), lab);
    dependents.push([input, flagPath]);
    row.append(lab, input);
    if (opts.suffix) row.append(el('span', 'suffix', opts.suffix));
    return row;
  }

  /** Destructive actions need a second click within a few seconds. */
  function confirmClick(button, fn) {
    // Read when the button is pressed: its text may have been translated since.
    let label = button.textContent;
    let armed = false;
    let timer = null;
    button.addEventListener('click', async () => {
      if (!armed) {
        armed = true;
        label = button.textContent;
        button.textContent = t('Click again to confirm');
        timer = setTimeout(() => { armed = false; button.textContent = label; }, 3500);
        return;
      }
      clearTimeout(timer);
      armed = false;
      button.textContent = label;
      await fn();
    });
  }

  function text(path, label, { placeholder = '', hint } = {}) {
    const row = el('div', 'row');
    const name = el('span', 'label', label);
    row.append(name);
    const input = nameAfter(el('input'), name);
    input.type = 'text';
    input.placeholder = placeholder;
    input.value = get(draft, path) || '';
    input.spellcheck = false;
    input.addEventListener('input', () => changed(path, input.value));
    row.append(input);
    if (hint) row.append(el('p', 'hint', hint));
    return row;
  }

  function select(path, label, options) {
    const row = el('div', 'row');
    const name = el('span', 'label', label);
    row.append(name);
    const input = nameAfter(el('select'), name);
    for (const [value, text] of options) input.append(new Option(text, String(value)));
    input.value = String(get(draft, path));
    input.addEventListener('change', () => {
      const raw = input.value;
      const typed = options.find(([v]) => String(v) === raw);
      changed(path, typed ? typed[0] : raw);
    });
    row.append(input);
    return row;
  }

  function hotkey(path, label) {
    const row = el('div', 'row');
    const name = el('span', 'label', label);
    // The field shows the shortcut itself, so it is named "label, shortcut".
    row.append(name, nameAfter(D.hotkeyInput(get(draft, path), (v) => changed(path, v)), name, { withOwnText: true }));
    return row;
  }

  function section(title, ...children) {
    const box = el('section', 'section');
    if (title) box.append(el('h2', null, title));
    box.append(...children.filter(Boolean));
    return box;
  }

  function header(title, lead) {
    const frag = document.createDocumentFragment();
    frag.append(el('h1', null, title));
    if (lead) frag.append(el('p', 'lead', lead));
    return frag;
  }

  /** "Interface size" zooms both windows. Unlike the other options it applies at once. */
  async function setZoom(percent) {
    if (percent === saved.ui_zoom) return;
    try {
      adoptAppliedSettings(await invoke('set_ui_zoom', { percent }));
      render();
      updateSaveBar();
    } catch (e) {
      updateSaveBar(t(String(e)), 'error');
    }
  }

  /** Settings the app changed by itself are not part of the unsaved edits. */
  function adoptAppliedSettings(applied) {
    D.database.adoptApplied(draft, saved, applied);
    saved = applied;
    for (const key of ['ui_zoom', 'window_width', 'window_height', 'last_position']) draft[key] = applied[key];
    if (D.friends) D.friends.adoptApplied(draft, applied);
  }

  function interfaceSize() {
    if (!info.zoom_supported) return null;
    const row = el('div', 'row');
    row.append(el('span', 'label', t('Interface size')));
    const input = el('select');
    const sizes = [...new Set([...D.ZOOM_STEPS, saved.ui_zoom])].sort((a, b) => a - b);
    for (const z of sizes) input.append(new Option(`${z}%`, String(z)));
    input.value = String(saved.ui_zoom);
    input.addEventListener('change', () => setZoom(Number(input.value)));
    const mod = D.isMac ? '⌘' : 'Ctrl+';
    row.append(input, el('p', 'hint', t('Makes everything larger or smaller: text, pictures and both windows. It applies straight away. You can also press {larger} and {smaller} in either window.', { larger: `${mod}+`, smaller: `${mod}-` })));
    return row;
  }

  /** Which engine reads the text in images here, and how far it has got. */
  function imageTextStatus() {
    const line = el('p', 'hint', '');
    invoke('image_text_status')
      .then((s) => {
        if (!s.available) {
          line.textContent = t(s.detail, { languages: s.languages });
          return;
        }
        const progress = s.waiting
          ? ` ${tn('Reading {count} more image in the background.', 'Reading {count} more images in the background.', s.waiting, { count: D.i18n.number(s.waiting) })}`
          : s.read ? ` ${tn('{count} image read.', '{count} images read.', s.read, { count: D.i18n.number(s.read) })}` : '';
        line.textContent = `${s.engine}: ${t(s.detail, { languages: s.languages })}${progress}`;
      })
      .catch(() => {});
    return line;
  }

  // ---- pages ----------------------------------------------------------------------------

  /** The language of the interface (Ditto: the Language list of its General page). It applies when saved. */
  function languagePicker() {
    const row = select('language', t('Language'), languages.languages.map((l) => [l.code, l.name === l.english_name ? l.name : `${l.name} - ${l.english_name}`]));
    // Who translated the language chosen and how much of the interface (Ditto: "About" beside its list).
    // What Ditto's language file gives as its author is put down as it is written there: a name,
    // several names, a sentence.
    const credit = el('p', 'hint', '');
    credit.setAttribute('role', 'status');
    const showCredit = () => {
      const chosen = languages.languages.find((l) => l.code === draft.language);
      const parts = [];
      if (chosen && chosen.translators) {
        const { translators, translated, machine } = chosen;
        const strings = languages.strings;
        parts.push(t("{translated} of {strings} texts come from Ditto's translators. Credit: {translators}.", { translated, strings, translators }));
        if (translated + (machine || 0) < strings) parts.push(t('The rest is shown in English.'));
      }
      credit.textContent = parts.join(' ');
      credit.hidden = !credit.textContent;
    };
    // After the list's own listener, which puts the choice in the draft.
    row.querySelector('select').addEventListener('change', showCredit);
    showCredit();
    row.append(credit);
    return row;
  }

  // Options of copying and pasting (copy_paste.js), beside those they belong to.
  const copyPaste = () => D.copyPaste.options({ saved, draft, info, section, text, check, changed });

  // Options that a backend which knows nothing of them does not have.
  const advanced = (rows) => (draft.advanced ? rows() : []);

  function pageGeneral() {
    const more = copyPaste();
    const types = el('div', 'chips');
    types.append(
      check('capture.text', t('Plain text')),
      check('capture.html', 'HTML'),
      check('capture.rtf', t('Rich text (RTF)')),
      check('capture.images', t('Images')),
      check('capture.files', t('File lists')),
    );
    const imageText = check('read_image_text', t('Read the text in images so search can find them'), t('Screenshots and other image clips are read on this computer. Nothing is sent anywhere.'));
    imageText.append(imageTextStatus());
    return [
      header(t('General'), t('What Ditto-RS saves and for how long.')),
      section(null, languagePicker(), check('start_on_login', t('Start Ditto-RS when you log in')), ...advanced(() => [check('advanced.show_tray_icon', t('Display Icon in System Tray'))])),
      section(
        t('History'),
        checkNumber('limit_entries', t('Maximum number of saved copies'), 'max_entries', { min: 1, max: 1000000 }),
        checkNumber('expire_entries', t('Paste entries expire after'), 'expire_days', { min: 1, max: 36500, suffix: t('days') }),
        el('p', 'hint', t('Clips that are sticky, in a group, have a hot key or are marked "never auto delete" are always kept.')),
        check('allow_duplicates', t('Allow duplicates'), t('Off: copying something that is already saved moves the existing clip to the top.')),
        more.backToBack(),
        number('max_clip_bytes', t('Skip copies larger than'), { min: 0, max: 10000, step: 1, scale: 1048576, suffix: t('MB (0 = no limit)') }),
        number('description_chars', t('Characters shown in the list'), { min: 16, max: 100000 }),
        ...advanced(() => [
          number('advanced.save_clipboard_delay_ms', t('Save clipboard delay'), { min: 0, max: 10000, step: 10, suffix: 'ms' }),
          number('ignore_copies_faster_ms', t('Ignore copies faster than'), { min: 0, max: 10000, step: 50, suffix: 'ms' }),
        ]),
      ),
      // Ditto's own list of other formats is in custom_formats.js.
      section(t('Supported types'), types, D.customFormats && D.customFormats.list({ saved, draft, info, changed }), more.allTypes()),
      section(t('Text in images'), imageText),
      section(
        t('Applications'),
        text('copy_app_include', t('Only save copies made in'), { placeholder: '*' }),
        text('copy_app_exclude', t('Never save copies made in'), {
          placeholder: t('e.g. KeePassXC; 1Password*'),
          hint: t('Separate names with a semicolon. * and ? are wildcards. Names look like chrome.exe (Windows), Safari (macOS) or firefox (Linux).'),
        }),
        check('respect_privacy_markers', t('Skip copies that password managers mark as secret'), t('Honours Clipboard Viewer Ignore / ExcludeClipboardContentFromMonitorProcessing (Windows), org.nspasteboard.ConcealedType (macOS) and x-kde-passwordManagerHint (Linux).')),
        more.pictures(),
      ),
      more.sound(),
      more.filters(),
    ];
  }

  function pageKeyboard() {
    const more = copyPaste();
    const hot = D.hotkeyExtras ? D.hotkeyExtras.optionRows({ saved, draft, hotkey, number }) : { activate: [], save: [] };
    const grid = el('div', 'grid2');
    for (let i = 0; i < 10; i++) grid.append(hotkey(`position_hotkeys.${i}`, t(POSITIONS[i])));
    return [
      header(t('Keyboard'), t('Global hot keys work in every app. Click a field and press the combination; Backspace clears it.')),
      section(
        t('Global hot keys'),
        hotkey('hotkey_activate', t('Open Ditto-RS')),
        ...hot.activate,
        hotkey('hotkey_text_only_paste', t('Paste clipboard as plain text')),
        ...hot.save,
        ...advanced(() => [check('advanced.hide_on_hotkey_if_visible', t('Hide the window on the hot key if it is visible'))]),
        check('hotkey_again_moves_selection', t('Pressing "Open Ditto-RS" again with its modifiers still held moves the selection down. Letting go of them pastes.')),
        check('move_to_top_on_paste', t('Move clips to the top of the list on paste')),
        more.order(),
      ),
      section(
        t('Paste positions (global hot keys for the last ten copies)'),
        grid,
        check('position_hotkeys_send_paste', t('Paste right away (otherwise only put the clip on the clipboard)')),
        check('position_hotkeys_move_to_top', t('Move clips to the top of the list on paste')),
      ),
      // Ditto's "Quick Paste Keyboard" page, and what the keys do (shortcuts-options.js).
      ...D.shortcutOptions.sections({ saved, draft, changed, section, number }),
      more.keystrokes(),
      info && info.os === 'linux'
        ? section(null, el('p', 'hint', t('Wayland does not let apps register global hot keys. Bind “ditto-rs --show” to a shortcut in your desktop keyboard settings instead.')))
        : null,
    ];
  }

  function pageQuickPaste() {
    const more = copyPaste();
    const scopes = el('div', 'chips');
    scopes.append(
      check('search_scopes.description', t('Description')),
      check('search_scopes.full_text', t('Full text')),
      check('search_scopes.quick_paste', t('Quick paste text')),
    );
    // Ditto's other options of the window are in window_look-options.js.
    const look = D.windowOptions && draft.window ? D.windowOptions : null;
    const page = { draft, info, changed, nameAfter, section, check, number, checkNumber, select, render };
    return [
      header(t('Quick Paste'), t('The window that opens with the hot key.')),
      section(
        t('Appearance'),
        look ? look.theme(page) : select('theme', t('Theme'), [['system', t('Same as the system')], ['light', t('Light')], ['dark', t('Dark')]]),
        interfaceSize(),
        number('font_size', t('Clip text size'), { min: 9, max: 24, suffix: 'px' }),
        number('lines_per_clip', t('Lines per clip'), { min: 1, max: 5 }),
        look ? look.position(page) : select('popup_position', t('Open the window'), [['at_cursor', t('At the mouse cursor')], ['at_previous_position', t('Where it was last')], ['center_of_screen', t('In the middle of the screen')]]),
        check('show_quick_paste_numbers', t('Show numbers for the first ten clips')),
        check('show_pasted_indicator', t('Show indicator a clip has been pasted')),
        check('show_thumbnails', t('Show thumbnails')),
        check('draw_rtf', t('Draw RTF Text')),
        check('show_leading_whitespace', t('Show leading whitespace')),
      ),
      section(
        t('Behaviour'),
        check('paste_after_selection', t('Paste into the previous app after choosing a clip'), t('Off: the clip is only put on the clipboard.')),
        number('paste_delay_ms', t('Wait before pasting'), { min: 0, max: 2000, step: 10, suffix: 'ms' }),
        ...advanced(() => [number('advanced.send_keys_delay_ms', t('Send keys delay'), { min: 0, max: 1000, step: 5, suffix: 'ms' })]),
        check('find_as_you_type', t('Find as you type')),
        ...advanced(() => [
          check('advanced.regex_case_insensitive', t('Regex case insensitive search')),
          number('advanced.selected_index', t('Selected index (the first row is 0)'), { min: 0, max: 99 }),
        ]),
        check('prompt_on_delete', t('Prompt when deleting clips')),
        check('show_grouped_in_main', t('Show clips that are in groups in main list')),
        check('keep_open_on_blur', t('Keep the window open when it loses focus')),
        ...(draft.clip_tools ? [check('clip_tools.file_drop_on_drag', t('Add file drop when dragging clips'))] : []),
      ),
      ...(look ? look.sections(page) : []),
      section(
        t('Pasting several clips'),
        text('multi_paste_separator', t('Separator'), { hint: t('[LF] = new line, [TAB] = tab, [CR] = carriage return.') }),
        check('multi_paste_reverse', t('Paste the oldest clip first')),
        more.multiPastes(),
      ),
      section(t('Special Paste'), more.slug()),
      section(
        t('Search'),
        select('search_mode', t('Mode'), [['wildcard', t('Wildcard (AND / OR / NOT, "phrases", *)')], ['contains', t('Contains text')], ['regex', t('Regular expression')]]),
        el('p', 'hint', t('Search in:')),
        scopes,
        el('p', 'hint', t('Start a search with /f to search the full text or with /q for quick paste text.')),
      ),
      D.compare && D.compare.options({ section, text, check, changed, draft }),
      D.externalEditors && D.externalEditors.options({ section, text, check, number, changed, draft }),
    ];
  }

  function stat(name, value) {
    const box = el('div', 'stat');
    box.append(el('div', 'value', value), el('div', 'name', name));
    return box;
  }

  async function pageDatabase() {
    const stats = await invoke('stats');
    const grid = el('div', 'stats');
    grid.append(
      stat(t('Clips'), String(stats.clips)),
      stat(t('Groups'), String(stats.groups)),
      stat(t('Clip data'), D.formatBytes(stats.data_bytes)),
      stat(t('Database file'), D.formatBytes(stats.db_bytes)),
      stat(t('Copies saved'), String(stats.total_copies)),
      stat(t('Pastes'), String(stats.total_pastes)),
    );
    const since = el('p', 'hint', stats.oldest_clip
      ? t('Counting since {since} - oldest clip from {oldest}.', { since: D.formatDate(stats.since), oldest: D.formatDate(stats.oldest_clip) })
      : t('Counting since {since}.', { since: D.formatDate(stats.since) }));

    const where = D.database.location({ draft, saved, info, changed, moved: afterMove });
    const more = await D.database.statistics({ section, stat, redraw: render });

    const buttons = el('div', 'buttons');
    const run = (b, fn) => async () => {
      b.disabled = true;
      try {
        await fn();
      } catch (e) {
        toast(String(e), 'error');
      } finally {
        b.disabled = false;
      }
    };
    const button = (label, fn, { cls, confirm } = {}) => {
      const b = el('button', `btn${cls ? ` ${cls}` : ''}`, label);
      if (confirm) confirmClick(b, run(b, fn));
      else b.addEventListener('click', run(b, fn));
      buttons.append(b);
    };
    button(t('Compact Database'), async () => {
      await invoke('compact_database');
      toast(t('Database compacted'));
      render();
    });
    button(t('Backup Database'), D.database.backup);
    button(t('Restore Database'), D.database.restore);
    button(t('Import Ditto Database…'), async () => {
      const r = await invoke('import_ditto_database');
      if (r) {
        toast(t('Imported {clips} clip(s) and {groups} group(s); skipped {duplicates} duplicate(s)', { clips: r.clips_imported, groups: r.groups_imported, duplicates: r.duplicates_skipped }));
        render();
      }
    });
    button(t('Clear History'), async () => {
      const n = await invoke('clear_history');
      toast(t('Deleted {count} clip(s); sticky, grouped, hot-keyed and protected clips were kept', { count: n }));
      render();
    }, { cls: 'danger', confirm: true });

    const portable = info.portable ? el('span', 'badge', t('Portable mode')) : null;
    return [
      header(t('Database'), t('Your clips are stored locally in a SQLite database.')),
      section(t('Statistics'), grid, since),
      ...more,
      section(t('Location'), ...where, portable, el('p', 'hint', t('Data folder: {path}', { path: info.data_dir })), buttons),
      section(null, el('p', 'hint', t('Moving from Ditto on Windows? “Import Ditto Database…” reads Ditto.db (usually in %APPDATA%\\Ditto) and brings over clips, groups, sticky clips, quick paste text and hot keys.'))),
    ];
  }

  function pageAbout() {
    const perm = el('div', 'row');
    if (info.os === 'macos') {
      perm.append(el('span', 'label', t('Paste into other apps')));
      perm.append(el('span', info.can_paste ? 'ok' : 'bad', info.can_paste ? t('Allowed') : t('Accessibility access needed')));
      if (!info.can_paste) {
        const b = el('button', 'btn', t('Allow…'));
        b.addEventListener('click', async () => {
          await invoke('request_paste_permission');
          info = await invoke('app_info');
          render();
        });
        perm.append(b);
      }
    }
    const problems = info.hotkey_problems.length ? el('ul', 'warning-list') : null;
    if (problems) info.hotkey_problems.forEach((p) => problems.append(el('li', null, D.prettyProblem(p))));
    const credit = el('p');
    // One sentence with the name in it: the translation says where the name goes.
    const [before, after] = t('Ditto-RS is an independent, cross-platform re-creation of {ditto} (github.com/sabrogden/Ditto), the Windows clipboard manager by Scott Brogden and contributors, licensed under the GPL-3.0. It is written in Rust with Tauri.').split('{ditto}');
    credit.append(before, el('strong', null, 'Ditto'), after || '');
    return [
      header(t('About'), null),
      section(
        null,
        el('p', null, `Ditto-RS ${info.version} - ${info.os}`),
        credit,
        perm.childNodes.length ? perm : null,
        problems ? el('p', 'hint', t('Hot keys that could not be registered:')) : null,
        problems,
      ),
    ];
  }

  // Ditto's "Copy Buffers" page is built in copy_buffers.js from the helpers above.
  const pageCopyBuffers = () => D.copyBuffers.optionsPage({ saved, draft, info, header, section, hotkey, check, number });

  const PAGES = [
    ['general', mark('General'), pageGeneral],
    ['keyboard', mark('Keyboard'), pageKeyboard],
    ...(D.copyBuffers ? [['buffers', mark('Copy Buffers'), pageCopyBuffers]] : []),
    ['quick', mark('Quick Paste'), pageQuickPaste],
    ...(D.friends ? [['friends', mark('Friends'), () => D.friends.page({ draft, changed, check, text, number, section, header })]] : []),
    // Ditto's "On Copy Scripts" and "On Paste Scripts" (scripts.js).
    ...(D.scripts ? [['scripts', mark('Scripts'), () => D.scripts.page({ draft, changed, header, section })]] : []),
    ['database', mark('Database'), pageDatabase],
    ['about', mark('About'), pageAbout],
  ];

  let shownPage = null;

  async function render() {
    dependents.length = 0;
    const page = PAGES.find(([id]) => id === current);
    const nodes = await page[2]();
    // Redrawing the page that is already shown must not jump back to its top.
    const scrollTop = shownPage === current ? pageEl.scrollTop : 0;
    pageEl.textContent = '';
    pageEl.append(...nodes.filter(Boolean));
    pageEl.scrollTop = scrollTop;
    shownPage = current;
    refreshDependents();
    for (const b of document.querySelectorAll('#nav button')) {
      b.setAttribute('aria-current', b.dataset.page === current ? 'page' : 'false');
    }
  }

  function renderNav() {
    const nav = document.getElementById('nav');
    nav.textContent = ''; // drawn again when the language changes
    const brand = el('div', 'brand');
    const logo = el('img');
    logo.src = 'icon.png';
    logo.alt = '';
    brand.append(logo, 'Ditto-RS');
    nav.append(brand);
    for (const [id, title] of PAGES) {
      const b = el('button', null, t(title));
      b.dataset.page = id;
      b.addEventListener('click', () => {
        current = id;
        render();
      });
      nav.append(b);
    }
  }

  // ---- save bar --------------------------------------------------------------------------

  const isDirty = () => JSON.stringify(draft) !== JSON.stringify(saved);

  // The message below is about hotkeys and nothing else.
  let aboutHotkeys = false;

  function updateSaveBar(message, kind) {
    aboutHotkeys = false;
    const dirty = isDirty();
    document.getElementById('save').disabled = !dirty;
    document.getElementById('revert').disabled = !dirty;
    const status = document.getElementById('save-status');
    status.className = 'save-status';
    if (message) {
      status.textContent = message;
      if (kind) status.classList.add(kind);
    } else if (dirty) {
      status.textContent = t('Unsaved changes');
      status.classList.add('dirty');
    } else {
      status.textContent = '';
    }
  }

  /** Another history is open: what the options are now, and what there is to say about that. */
  async function afterMove({ settings, text }) {
    adoptAppliedSettings(settings);
    draft.viewer.database_path = settings.viewer.database_path;
    info = await invoke('app_info');
    render();
    updateSaveBar(text, 'note');
  }

  async function save() {
    let move = null;
    try {
      // Another place for the database is looked at, and asked about, before anything is saved.
      move = await D.database.beforeSave({ draft, saved });
      if (move === false) return;
      const res = await invoke('save_settings', { settings: draft });
      saved = res.settings;
      draft = clone(saved);
      info = await invoke('app_info');
      D.applyAppearance(saved);
      await D.setLanguage(saved.language);
      if (res.warnings.length) {
        updateSaveBar(t('Saved, but: {warnings}', { warnings: D.prettyProblem(res.warnings.join(' - ')) }), 'error');
        aboutHotkeys = res.warnings.every((w) => info.hotkey_problems.includes(w));
      } else {
        updateSaveBar(t('Saved'));
      }
      if (move) await afterMove(await D.database.move(move));
      else render();
    } catch (e) {
      // What was typed is still there to be put right.
      if (move && saved.viewer.database_path === draft.viewer.database_path) {
        draft.viewer.database_path = move.path;
        render();
      }
      updateSaveBar(e instanceof Error ? e.message : t(String(e)), 'error');
    }
  }

  async function init() {
    saved = await invoke('get_settings');
    draft = clone(saved);
    info = await invoke('app_info');
    D.applyAppearance(saved);
    languages = await D.i18n.languages();
    await D.setLanguage(saved.language);
    // Another language, chosen here or changed from outside: the list of pages and the page again.
    D.i18n.onChange(() => { renderNav(); render(); updateSaveBar(); });
    renderNav();
    await render();
    updateSaveBar();
    document.getElementById('save').addEventListener('click', save);
    document.getElementById('revert').addEventListener('click', () => {
      draft = clone(saved);
      D.applyAppearance(saved);
      render();
      updateSaveBar();
    });
    confirmClick(document.getElementById('defaults'), async () => {
      try {
        const res = await invoke('reset_settings');
        saved = res.settings;
        draft = clone(saved);
        D.applyAppearance(saved);
        await D.setLanguage(saved.language);
        render();
        updateSaveBar(t('Defaults restored'));
      } catch (e) {
        updateSaveBar(t(String(e)), 'error');
      }
    });
    document.addEventListener('keydown', (e) => {
      const zoomStep = info.zoom_supported ? D.zoomKey(e) : 0;
      if (zoomStep) {
        e.preventDefault();
        setZoom(D.nextZoom(saved.ui_zoom, zoomStep));
      } else if ((D.isMac ? e.metaKey : e.ctrlKey) && e.key.toLowerCase() === 's') {
        e.preventDefault();
        if (isDirty()) save();
      }
    });
    listen('database-changed', async () => {
      info = await invoke('app_info');
      render();
    });
    // A hotkey that another program had can be had now, say.
    listen('hotkeys-changed', (e) => {
      info.hotkey_problems = e.payload || [];
      if (aboutHotkeys && !info.hotkey_problems.length) updateSaveBar();
      if (current === 'about') render();
    });
    listen('settings-changed', async (e) => {
      // Changed from the quick-paste window: adopt it unless we have local edits.
      if (!isDirty()) {
        saved = e.payload;
        draft = clone(saved);
      } else {
        adoptAppliedSettings(e.payload);
      }
      await D.setLanguage(saved.language);
      render();
      updateSaveBar();
    });
  }

  init().catch((e) => {
    pageEl.textContent = t('Could not load the options: {error}', { error: e });
  });
})();
