// How the quick-paste window looks and behaves as a window (Ditto: CWndEx, CDittoWindow, CTheme,
// CModernScrollBar and the options that go with them): transparency, the side of its caption,
// rolling it up, theme files, the font, the scroll bar, the numbers of the first ten, the colours
// beside clips, and what is left of a search or a group when it opens again.
//
// What there is to choose is the `window` field of the settings (ditto-core's window_look.rs). What
// the system has to do for it, app/src/window_look.rs does. Where the settings have no such field,
// as on the website, nothing here changes anything. popup.js calls in here.
'use strict';

(function () {
  const D = window.Ditto;
  const { invoke, listen, el, t } = D;
  const { mark } = D.i18n;
  const root = document.documentElement;
  const $ = (id) => document.getElementById(id);

  /** What popup.js hands over: its state, S, and what it can do. */
  let W = null;
  const options = () => (W && W.S.settings && W.S.settings.window) || null;

  /** Put an attribute on the page for the style sheet, or take it away. */
  function tag(name, value) {
    if (value === null || value === undefined || value === false) root.removeAttribute(`data-${name}`);
    else root.setAttribute(`data-${name}`, value === true ? '' : String(value));
  }

  /** Change some of these options. */
  const change = (patch) => !!options() && W.saveSettings({ window: { ...options(), ...patch } });

  // ---- transparency -------------------------------------------------------------------------

  const PERCENTAGES = [5, 10, 15, 20, 25, 30, 35, 40];

  /** CQPasteWnd::SetTransparency. "None" does not forget how much it was. */
  const setTransparency = (percent) => change(percent > 0 ? { transparency: true, transparency_percent: percent } : { transparency: false });
  const moreTransparency = (by) => !!options() && setTransparency(Math.max(0, Math.min(100, options().transparency_percent + by)));
  const toggleTransparency = () => !!options() && change({ transparency: !options().transparency });

  // ---- menus --------------------------------------------------------------------------------

  const CAPTIONS = [['top', mark('Top')], ['right', mark('Right')], ['bottom', mark('Bottom')], ['left', mark('Left')]];

  /** "Transparency", in Quick Options. */
  function transparencyMenu(keys) {
    if (!options()) return [];
    const { transparency, transparency_percent: now } = options();
    return [{
      label: t('Transparency'),
      submenu: () => [
        { label: t('None'), shortcut: keys('transparency_none'), checked: !transparency, action: () => setTransparency(0) },
        ...PERCENTAGES.map((percent) => ({ label: `${percent} %`, shortcut: keys(`transparency_${percent}`), checked: transparency && now === percent, action: () => setTransparency(percent) })),
        '-',
        { label: t('Increase'), shortcut: keys('transparency_increase'), action: () => moreTransparency(5) },
        { label: t('Decrease'), shortcut: keys('transparency_decrease'), action: () => moreTransparency(-5) },
        { label: t('Toggle Enabled'), shortcut: keys('transparency_toggle'), action: toggleTransparency },
      ],
    }];
  }

  /** "View Caption Bar On", in Quick Options. */
  function captionMenu() {
    if (!options()) return [];
    return [{ label: t('View Caption Bar On'), submenu: () => CAPTIONS.map(([side, label]) => ({ label: t(label), checked: options().caption === side, action: () => change({ caption: side }) })) }];
  }

  /** What comes after "Keep Window Open" in Quick Options. */
  function windowMenu() {
    if (!options()) return [];
    return [
      { label: t('Auto Roll-up'), checked: options().auto_roll_up, action: () => change({ auto_roll_up: !options().auto_roll_up }) },
      { label: t('Select Font'), action: fontDialog },
      '-',
    ];
  }

  /** Where the window opens. "At Caret" is a choice of its own, whatever else was chosen before. */
  const position = (settings) => (settings.window && settings.window.at_caret ? 'at_caret' : settings.popup_position);
  const withPosition = (settings, value) => (value === 'at_caret'
    ? { window: { ...settings.window, at_caret: true } }
    : { popup_position: value, ...(settings.window ? { window: { ...settings.window, at_caret: false } } : {}) });
  const positions = (settings) => (settings.window ? [['at_caret', t('At Caret')]] : []);

  /** "Show In Taskbar". */
  const toggleTaskbar = () => !!options() && change({ show_in_taskbar: !options().show_in_taskbar });

  /** Where the list of groups opens when it is called up with a key. */
  function groupMenuPlace() {
    if (!options() || options().caption === 'top') return [8, 34];
    const r = $('group-button').getBoundingClientRect();
    return [r.left, r.bottom + 2];
  }

  // ---- display font -------------------------------------------------------------------------

  let installed = null;
  /** The fonts there are. They are asked for once. */
  function fonts() {
    if (!installed) installed = Promise.resolve(invoke('system_fonts')).then((list) => list || [], () => []);
    return installed;
  }

  /** A list of the fonts with the one that is in use chosen, whether it is there or not. */
  function fontList(family) {
    const list = el('select');
    list.append(new Option(t('Default Font'), ''));
    if (family) list.append(new Option(family, family));
    list.value = family;
    fonts().then((names) => list.append(...names.filter((name) => name !== family).map((name) => new Option(name, name))));
    return list;
  }

  /** "Select Font" (Ditto: CFontDialog). */
  function fontDialog() {
    const { font_family: family, font_bold: bold, font_italic: italic } = options();
    const body = el('div', 'font-dialog');
    const field = (label, control) => {
      const row = el('label', 'field');
      row.append(el('span', null, label), control);
      return row;
    };
    const box = (label, checked) => {
      const row = el('label', 'check');
      const input = el('input');
      input.type = 'checkbox';
      input.checked = checked;
      row.append(input, label);
      body.append(row);
      return input;
    };
    const list = fontList(family);
    const size = el('input');
    size.type = 'number';
    size.min = '9';
    size.max = '24';
    size.value = String(W.S.settings.font_size);
    body.append(field(t('Font'), list), field(t('Font size'), size));
    const [boldBox, italicBox] = [box(t('Bold'), bold), box(t('Italic'), italic)];
    const { close } = W.openDialog({
      title: t('Select Font'),
      body,
      initialFocus: list,
      buttons: [
        { label: t('Cancel'), action: () => close() },
        {
          label: t('OK'),
          primary: true,
          action: async () => {
            const height = Math.round(Number(size.value));
            await W.saveSettings({
              font_size: Number.isFinite(height) && height > 0 ? Math.max(9, Math.min(24, height)) : W.S.settings.font_size,
              window: { ...options(), font_family: list.value, font_bold: boldBox.checked, font_italic: italicBox.checked },
            });
            close();
          },
        },
      ],
    });
  }

  // ---- themes -------------------------------------------------------------------------------

  /** The theme that the page has on, the name of the one that the settings have and the number of the last one asked for. */
  let worn = null;
  let chosen = '';
  let asked = 0;

  /** Read a theme from its file and put it on (Ditto: CTheme::Load). */
  async function wear(name) {
    const mine = ++asked;
    let theme = null;
    if (name) {
      try {
        theme = await invoke('window_theme', { name });
      } catch (e) {
        /* as it looks without one */
      }
    }
    if (mine === asked) dress(theme);
  }

  function dress(theme) {
    const before = worn;
    worn = theme;
    if (!theme && !before) return;
    tag('file-theme', !!theme);
    if (theme) {
      for (const [name, value] of Object.entries(theme)) {
        if (typeof value !== 'string') continue;
        root.style.setProperty(`--ft-${name.replace(/_/g, '-')}`, value);
        // The buttons of Ditto's caption are pictures. Here they are drawn so that they can be seen.
        if (name.startsWith('caption_right')) root.style.setProperty(`--ft-${name.replace(/_/g, '-')}-ink`, inkOn(value));
      }
      root.style.setProperty('--caption', `${theme.caption_size}px`);
      root.style.setProperty('--ft-caption-font', `${theme.caption_font_size}px`);
    } else {
      root.style.removeProperty('--caption');
    }
    D.applyAppearance(W.S.settings);
    lightOrDark();
    header();
  }

  /** A grey that can be seen on a colour ("#rrggbb"). */
  function inkOn(colour) {
    const [r, g, b] = [1, 3, 5].map((at) => parseInt(colour.slice(at, at + 2), 16));
    return 0.299 * r + 0.587 * g + 0.114 * b > 140 ? '#454545' : '#dedede';
  }

  /** What the theme does not say the colour of is as light or dark as the theme. */
  function lightOrDark() {
    if (worn) root.dataset.theme = worn.dark ? 'dark' : 'light';
  }

  // ---- the caption ----------------------------------------------------------------------------

  let rolled = false;
  let rollButton = null;

  const rollsUp = (look) => look.auto_roll_up || look.caption_double_click === 'roll_up';

  function rollIcon() {
    const holder = document.createElement('span');
    holder.innerHTML = '<svg class="icon" viewBox="0 0 24 24" aria-hidden="true"><path d="m6 9 6 6 6-6"/></svg>';
    return holder.firstChild;
  }

  /** The caption says something else: popup.js has written it anew. */
  function header() {
    const look = options();
    if (!look) return;
    tag('top-most', !!W.S.settings.keep_open_on_blur);
    tag('not-connected', !!W.S.capturePaused);
    if (!rollButton) return;
    rollButton.hidden = !rolled && !rollsUp(look);
    rollButton.title = t('Rolls-up Window');
    rollButton.setAttribute('aria-pressed', rolled ? 'true' : 'false');
    // What there is room for in the colour of the buttons.
    root.style.setProperty('--ft-buttons', `${rollButton.hidden ? 68 : 100}px`);
  }

  /** Roll the window up, or open it again, or (null) the other of the two. */
  const roll = (up, leave = false) => invoke('roll_window', { up, leave });

  function setRolled(up) {
    if (rolled === up) return;
    rolled = up;
    tag('rolled', up);
    header();
    placeBar();
    if (!up) W.unrolled();
  }

  /** A double click on the caption (Ditto: CQPasteWnd::OnNcLButtonDblClk). */
  function captionClicked() {
    const does = options().caption_double_click;
    if (does === 'roll_up') roll(null);
    else if (does === 'description') W.togglePreview();
    else W.toggleKeepOpen();
  }

  /** Without this a double click there makes the window as large as the screen. */
  function watchCaption() {
    const onCaption = (e) => !!options() && e.button === 0 && e.detail === 2 && !!e.target && typeof e.target.getAttribute === 'function' && e.target.getAttribute('data-tauri-drag-region') !== null;
    window.addEventListener('mousedown', (e) => {
      if (!onCaption(e)) return;
      e.preventDefault();
      e.stopPropagation();
      captionClicked();
    }, true);
    window.addEventListener('mouseup', (e) => { if (onCaption(e)) e.stopPropagation(); }, true);
  }

  /** Esc, with nothing else to close. One that is kept open is rolled up first. Whether it was. */
  function escape() {
    if (!options() || !W.S.settings.keep_open_on_blur || rolled) return false;
    roll(true, true);
    return true;
  }

  // ---- rows -----------------------------------------------------------------------------------

  /** The number beside one of the first ten, "" if it has none (Ditto: CQListCtrl::GetFirstTenNum). */
  function numberOf(index, start) {
    const number = (index + start) % 10;
    return number >= 0 ? String(number) : '';
  }

  /** A row of the list, with what these options add to it. */
  function row(node, clip, index) {
    const look = options();
    if (!look) return node;
    if (index < 10 && W.S.settings.show_quick_paste_numbers && look.first_ten_start !== 1) {
      const number = node.querySelector('.num');
      if (number) number.textContent = numberOf(index, look.first_ten_start);
    }
    if (look.draw_swatches && D.swatches && clip.kind !== 'image') {
      const colour = D.swatches.of(clip.group ? clip.group.name : clip.description);
      const body = colour && node.querySelector('.body');
      if (body) {
        const words = body.querySelector('.text');
        // Beside its colour the text is shown without what is around it.
        if (words && !words.childElementCount) words.textContent = colour.text;
        node.insertBefore(D.swatches.box(colour), body);
      }
    }
    return node;
  }

  // ---- the scroll bar -----------------------------------------------------------------------

  const HIDE_AFTER = 800;
  const NATIVE_HIDE_AFTER = 1000;
  /** How near the edge the mouse has to be: as wide as a scroll bar, and a little. */
  const NEAR = 23;
  const MIN_THUMB = 30;
  let bar = null;
  let thumb = null;
  let barTimer = null;
  let nativeTimer = null;
  let drag = null;

  const overlaid = () => !!options() && options().modern_scroll_bar && !options().always_show_scroll_bar;
  const nativeOnDemand = () => !!options() && !options().modern_scroll_bar && !options().always_show_scroll_bar;

  /** Where the bar over the list is, and what of the list its thumb stands for (CModernScrollBar::GetThumbRect). */
  function placeBar() {
    if (!bar) return;
    const list = $('list');
    const { scrollHeight, clientHeight, scrollTop } = list;
    bar.hidden = rolled || !overlaid() || scrollHeight <= clientHeight;
    if (bar.hidden) return;
    const box = list.getBoundingClientRect();
    const size = Math.min(clientHeight, Math.max(MIN_THUMB, Math.floor((clientHeight / scrollHeight) * clientHeight)));
    const top = Math.floor((scrollTop / (scrollHeight - clientHeight)) * (clientHeight - size));
    bar.style.top = `${box.top}px`;
    bar.style.height = `${clientHeight}px`;
    // On the side that the list's own would be on.
    const rtl = root.getAttribute('dir') === 'rtl';
    bar.style.left = rtl ? `${box.left}px` : 'auto';
    bar.style.right = rtl ? 'auto' : `${window.innerWidth - box.right}px`;
    thumb.style.height = `${size}px`;
    thumb.style.transform = `translateY(${Math.max(0, top)}px)`;
  }

  function showBar() {
    if (!overlaid()) return;
    placeBar();
    bar.classList.add('on');
    clearTimeout(barTimer);
    barTimer = setTimeout(() => { if (!drag && !bar.matches(':hover')) bar.classList.remove('on'); }, HIDE_AFTER);
  }

  function makeBar() {
    bar = el('div', 'overlay-bar');
    thumb = el('div', 'overlay-thumb');
    bar.setAttribute('aria-hidden', 'true');
    bar.append(thumb);
    $('app').append(bar);
    const list = $('list');
    // The keyboard stays with the search box.
    bar.addEventListener('mousedown', (e) => {
      e.preventDefault();
      if (e.button !== 0) return;
      const at = thumb.getBoundingClientRect();
      if (e.clientY >= at.top && e.clientY < at.bottom) {
        drag = { from: e.clientY, top: list.scrollTop };
        bar.classList.add('dragged');
      } else {
        list.scrollTop += (e.clientY < at.top ? -1 : 1) * list.clientHeight;
      }
    });
    window.addEventListener('mousemove', (e) => {
      if (!drag) return;
      const room = list.clientHeight - thumb.offsetHeight;
      if (room > 0) list.scrollTop = drag.top + ((e.clientY - drag.from) / room) * (list.scrollHeight - list.clientHeight);
    });
    window.addEventListener('mouseup', () => {
      if (!drag) return;
      drag = null;
      bar.classList.remove('dragged');
      showBar();
    });
    bar.addEventListener('mouseleave', showBar);
    list.addEventListener('scroll', showBar);
    window.addEventListener('resize', placeBar);
  }

  /** Whether the mouse is where the list's scroll bar is, or would be. */
  function nearBar(e) {
    const box = $('list').getBoundingClientRect();
    if (e.clientY < box.top || e.clientY >= box.bottom) return false;
    return root.getAttribute('dir') === 'rtl' ? e.clientX < box.left + NEAR : e.clientX >= box.right - NEAR;
  }

  function watchMouse() {
    const list = $('list');
    const wanted = (on) => { if (list.classList.contains('bar-wanted') !== on) list.classList.toggle('bar-wanted', on); };
    document.addEventListener('mousemove', (e) => {
      if (overlaid()) {
        if (nearBar(e)) showBar();
      } else if (nativeOnDemand()) {
        clearTimeout(nativeTimer);
        wanted(nearBar(e));
      }
    });
    root.addEventListener('mouseleave', () => {
      if (nativeOnDemand()) nativeTimer = setTimeout(() => wanted(false), NATIVE_HIDE_AFTER);
    });
  }

  // ---- a search and a group from one time to the next -------------------------------------------

  /** The group that the window was in before it was opened to the one of a program. */
  let before = null;
  /** What was being searched for when something was copied: it is not shown again. */
  let copiedDuring = null;
  /** When a clip was pasted out of a search that is to stay as it is. */
  let pastedAt = 0;

  const sameScope = (a, b) => a.kind === b.kind && a.id === b.id;
  const exists = (scope) => scope.kind !== 'group' || W.S.groups.some((group) => group.id === scope.id);
  // As a database compares without regard to case: only A to Z.
  const fold = (name) => name.replace(/[A-Z]/g, (letter) => letter.toLowerCase());

  /** The group that is named like a program, if there is one (Ditto: OpenToGroupByActiveExe). */
  function groupOf(program) {
    const named = W.S.groups.filter((group) => fold(group.name) === fold(program));
    return named.sort((a, b) => a.id - b.id)[0] || null;
  }

  /** The group that the window opens in. Ditto sees to most of it when the window is hidden (CQPasteWnd::HideQPasteWindow). */
  function scopeAtOpening({ by_hotkey, target_app }) {
    const look = options();
    let scope = W.S.scope;
    if (scope.kind === 'group' && look.revert_to_top_group) scope = { kind: 'main' };
    else if (before) scope = exists(before) ? before : { kind: 'main' };
    before = null;
    const group = look.open_to_active_group && by_hotkey && target_app ? groupOf(target_app) : null;
    if (group && !sameScope(scope, { kind: 'group', id: group.id })) {
      before = scope;
      scope = { kind: 'group', id: group.id };
    }
    return scope;
  }

  /** Somebody goes into a group himself, or out of it: it is not left for another when the window closes. */
  function entering(scope) {
    if (!sameScope(scope, W.S.scope)) before = null;
  }

  /**
   * The window has been opened. Whether the search of the last time is still there, with the list
   * just as it was ("Maintain search view").
   */
  function opened(payload) {
    if (!options()) return false;
    // Its file may have been changed. One that the options showed is not shown any more.
    chosen = options().theme;
    if (chosen || worn) wear(chosen);
    const scope = scopeAtOpening(payload);
    const same = sameScope(scope, W.S.scope);
    W.S.scope = scope;
    const { query, items } = W.S;
    const kept = !!options().maintain_search_view && same && query !== '' && items.length > 0 && copiedDuring !== query;
    copiedDuring = null;
    pastedAt = 0;
    return kept;
  }

  /** The window is brought to the front and could be seen before: everything in it stays as it is. */
  const again = (payload) => !!options() && !!payload.again;

  /** A clip is about to be pasted. */
  function pasting() {
    pastedAt = options() && options().maintain_search_view && W.S.query !== '' ? Date.now() : 0;
  }

  /** The history has changed. Whether the list stays as it is (Ditto: CQPasteWnd::OnReloadClipInUI). */
  function keepsList() {
    const stays = pastedAt > 0 && Date.now() - pastedAt < 2000;
    pastedAt = 0;
    return stays;
  }

  // ---- the settings -----------------------------------------------------------------------------

  /** Show what the settings say. */
  function apply(settings) {
    const look = settings.window;
    if (!look) return;
    tag('caption', look.caption === 'top' ? null : look.caption);
    const font = look.font_family || look.font_bold || look.font_italic;
    tag('clip-font', !!font);
    if (font) {
      root.style.setProperty('--clip-font', look.font_family ? `"${look.font_family.replace(/["\\]/g, '\\$&')}", var(--font)` : 'var(--font)');
      root.style.setProperty('--clip-font-weight', look.font_bold ? 'bold' : 'normal');
      root.style.setProperty('--clip-font-style', look.font_italic ? 'italic' : 'normal');
    }
    tag('first-ten', look.first_ten_font_size !== 11);
    root.style.setProperty('--first-ten-size', `${look.first_ten_font_size}px`);
    const modern = look.always_show_scroll_bar ? null : 'overlay';
    tag('scroll-bar', look.modern_scroll_bar ? modern : look.always_show_scroll_bar ? 'native' : 'native-auto');
    if (overlaid() && !bar) makeBar();
    placeBar();
    lightOrDark();
    header();
    if (look.theme !== chosen) {
      chosen = look.theme;
      wear(chosen);
    }
  }

  /** popup.js has its settings. `api` is what it lets be done with it. */
  function start(api) {
    W = api;
    if (!options()) return;
    rollButton = el('button', 'icon-button');
    rollButton.id = 'roll-button';
    rollButton.append(rollIcon());
    rollButton.addEventListener('click', () => roll(null));
    document.querySelector('.titlebar').insertBefore(rollButton, $('pin-button'));
    watchCaption();
    watchMouse();
    const focus = () => tag('no-focus', !document.hasFocus());
    window.addEventListener('blur', () => tag('no-focus', true));
    window.addEventListener('focus', () => tag('no-focus', false));
    focus();
    listen('window-rolled', (e) => setRolled(!!e.payload));
    listen('popup-target', (e) => {
      W.S.targetApp = e.payload || null;
      W.updateHeader();
    });
    listen('theme-preview', (e) => wear(e.payload || ''));
    listen('clip-captured', () => { copiedDuring = W.S.query; });
    apply(W.S.settings);
  }

  D.windowLook = {
    start, apply, header, row, opened, again, entering, escape, pasting, keepsList,
    /** The group that the window goes back to when it is opened next, if it was opened to the one of a program. */
    returnsTo: () => before,
    setTransparency, moreTransparency, toggleTransparency, toggleTaskbar,
    transparencyMenu, captionMenu, windowMenu, position, withPosition, positions, groupMenuPlace,
  };
})();
