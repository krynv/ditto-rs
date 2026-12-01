// The options of how the quick-paste window looks and where it opens (Ditto: its General, Quick
// Paste and Advanced pages). They are on the Quick Paste page of the options, and settings.js asks
// for them. What they do is in window_look.js and app/src/window_look.rs.
'use strict';

(function () {
  const D = window.Ditto;
  const { invoke, el, t, toast } = D;
  const { mark } = D.i18n;

  /** The theme that Ditto has without a file (theme_file.rs knows it by this name). */
  const DITTO = '(Ditto)';
  /** How a theme of a file is told from "light" and "dark" in the list. */
  const FILE = 'file:';
  const DEFAULT_FONT_SIZE = 13;

  const CAPTIONS = [['top', mark('Top')], ['right', mark('Right')], ['bottom', mark('Bottom')], ['left', mark('Left')]];
  const DOUBLE_CLICKS = [['always_on_top', mark('Toggles Always on Top')], ['roll_up', mark('Rolls-up Window')], ['description', mark('Toggles Always Show Description')]];

  /** A row with a list in it: [value, text] each, `choose` is told what is chosen. */
  function listRow({ nameAfter }, label, choices, value, choose) {
    const row = el('div', 'row');
    const name = el('span', 'label', label);
    const list = nameAfter(el('select'), name);
    for (const [v, text] of choices) list.append(new Option(text, v));
    list.value = value;
    list.addEventListener('change', () => choose(list.value));
    row.append(name, list);
    return { row, list };
  }

  function button(label, press) {
    const node = el('button', 'btn', label);
    node.addEventListener('click', press);
    return node;
  }

  /** "Theme": light and dark, and Ditto's theme files. */
  function theme(page) {
    const { draft, changed } = page;
    const look = draft.window;
    let files = [];
    let folder = '';
    const choices = [['system', t('Same as the system')], ['light', t('Light')], ['dark', t('Dark')], [FILE + DITTO, DITTO]];
    if (look.theme && look.theme !== DITTO) choices.push([FILE + look.theme, look.theme]);
    const { row, list } = listRow(page, t('Theme'), choices, look.theme ? FILE + look.theme : draft.theme, (value) => {
      const name = value.startsWith(FILE) ? value.slice(FILE.length) : '';
      changed('window.theme', name);
      if (!name) changed('theme', value);
      about.hidden = true;
      showButtons();
      // A window that can be seen shows it at once.
      Promise.resolve(invoke('preview_theme', { name, show: false })).catch(() => {});
    });
    const about = el('p', 'hint', '');
    about.setAttribute('role', 'status');
    about.hidden = true;
    const preview = button(t('Preview'), () => { Promise.resolve(invoke('preview_theme', { name: look.theme, show: true })).catch((e) => toast(String(e), 'error')); });
    const tell = button(t('About Theme'), () => {
      const file = files.find((one) => one.name === look.theme);
      about.textContent = [
        `${t('Theme')} - ${look.theme}`,
        ...(file ? [`${t('Version')} - ${file.version}`, `${t('Author')} - ${file.author}`, `${t('Notes')} - ${file.notes}`] : []),
        t('Your own theme files go in {folder}', { folder }),
      ].join('\n');
      about.hidden = !about.hidden;
    });
    const showButtons = () => { preview.hidden = tell.hidden = !look.theme; };
    about.style.whiteSpace = 'pre-line';
    row.append(preview, tell, about);
    showButtons();
    Promise.resolve(invoke('window_themes')).then((found) => {
      if (!found) return;
      files = found.themes;
      folder = found.folder;
      const known = new Set(choices.map(([value]) => value));
      for (const { name } of files) if (!known.has(FILE + name)) list.append(new Option(name, FILE + name));
    }, () => {});
    return row;
  }

  /** "Open the window": at the caret, or where else it can. */
  function position(page) {
    const { draft, changed } = page;
    const look = draft.window;
    return listRow(
      page,
      t('Open the window'),
      [['at_caret', t('At Caret')], ['at_cursor', t('At the mouse cursor')], ['at_previous_position', t('Where it was last')], ['center_of_screen', t('In the middle of the screen')]],
      look.at_caret ? 'at_caret' : draft.popup_position,
      (value) => {
        changed('window.at_caret', value === 'at_caret');
        if (value !== 'at_caret') changed('popup_position', value);
      },
    ).row;
  }

  /** "Display Font". Its size is the size of the clips' text. */
  function font(page) {
    const { draft, changed, render } = page;
    const family = draft.window.font_family;
    const { row, list } = listRow(page, t('Display Font'), [['', t('Default Font')], ...(family ? [[family, family]] : [])], family, (value) => changed('window.font_family', value));
    row.append(button(t('Default Font'), () => {
      changed('window.font_family', '');
      changed('window.font_bold', false);
      changed('window.font_italic', false);
      changed('font_size', DEFAULT_FONT_SIZE);
      render();
    }));
    Promise.resolve(invoke('system_fonts')).then((names) => list.append(...(names || []).filter((name) => name !== family).map((name) => new Option(name, name))), () => {});
    return row;
  }

  /** The sections that come after "Behaviour". */
  function sections(page) {
    const { draft, info, section, check, number, checkNumber, select } = page;
    if (!draft.window) return [];
    const labelled = (choices) => choices.map(([value, label]) => [value, t(label)]);
    const taskbar = info && info.os !== 'macos';
    return [
      section(
        t('Window'),
        checkNumber('window.transparency', t('Enable Quick Paste Transparency'), 'window.transparency_percent', { min: 0, max: 100, suffix: '%' }),
        select('window.caption', t('View Caption Bar On'), labelled(CAPTIONS)),
        select('window.caption_double_click', t('Double Clicking on Caption'), labelled(DOUBLE_CLICKS)),
        check('window.auto_roll_up', t('Auto Roll-up')),
        check('window.stay_on_deactivate', t('Do not hide the window on deactivate')),
        check('window.ensure_visible', t('Ensure Entire Window Is Visible')),
        check('window.centre_below', t('Centre window below cursor or caret')),
        ...(taskbar ? [check('window.show_in_taskbar', t('Show In Taskbar')), check('window.hide_taskbar_icon_on_close', t('Hide taskbar icon when the window closes'))] : []),
      ),
      section(
        t('List of clips'),
        font(page),
        check('window.font_bold', t('Bold')),
        check('window.font_italic', t('Italic')),
        check('window.draw_swatches', t('Draw swatch for hex, RGB and HSL colours')),
        check('window.always_show_scroll_bar', t('Always Show Scroll Bar')),
        check('window.modern_scroll_bar', t('Use modern scroll bar')),
        number('window.first_ten_start', t('First ten hot keys start index'), { min: -1000, max: 1000 }),
        number('window.first_ten_font_size', t('First ten hot keys font size'), { min: 4, max: 40, suffix: 'px' }),
      ),
      section(
        t('Groups'),
        check('window.revert_to_top_group', t('Revert to top level group on close')),
        check('window.open_to_active_group', t('Open to group same as active exe')),
        check('window.maintain_search_view', t('Maintain search view')),
      ),
    ];
  }

  D.windowOptions = { theme, position, sections };
})();
