// The description window (Ditto: CToolTipEx; app/src/viewer.rs opens it). It shows the clip that it
// is told, follows the list, and hands every key that means something there to the quick-paste window.
'use strict';

(function () {
  const D = window.Ditto;
  const { invoke, listen, isMac, el, toast, t } = D;
  const V = D.viewer;
  const K = D.shortcuts;
  const $ = (id) => document.getElementById(id);
  const body = $('viewer-body');

  const ICONS = {
    close: '<path d="M6 6l12 12M18 6 6 18"/>',
    options: '<circle cx="12" cy="12" r="3"/><path d="M12 3.500v3M12 17.500v3M3.500 12h3M17.500 12h3M6 6l2.100 2.100M15.900 15.900 18 18M18 6l-2.100 2.100M8.100 15.900 6 18"/>',
  };

  const S = { settings: null, info: null, groups: [], hotkeys: [], shown: null, details: null, tab: null, drawn: null, zoom: null, menu: null };
  const ask = (what) => invoke('viewer_ask', { what });
  const groupName = (id) => (S.groups.find((g) => g.id === id) || {}).name;
  /** A clip's hot key, with whether it works everywhere. */
  const hotkey = (s) => D.hotkeyExtras.shownKey(s.hotkey, S.hotkeys.some((h) => h.of === 'clip' && h.id === s.id && h.global));

  function icon(name) {
    const holder = document.createElement('span');
    holder.innerHTML = `<svg class="icon" viewBox="0 0 24 24" aria-hidden="true">${ICONS[name]}</svg>`;
    return holder.firstChild;
  }

  // ---- what it shows ----------------------------------------------------------------------------

  /** The groups a clip is in, from the outermost on (Ditto: FolderPath). */
  function folderOf(id) {
    const names = [];
    for (let at = S.groups.find((g) => g.id === id); at && names.length < 50; at = S.groups.find((g) => g.id === at.parent_id)) names.unshift(at.name);
    return names.join(' \\ ');
  }

  function showFooter() {
    const s = S.details.summary;
    $('viewer-data').textContent = V.footer(S.details, { inGroup: s.group_id != null, zoom: S.tab === 'image' ? S.zoom : null, hotkey });
    $('viewer-data').title = $('viewer-data').textContent;
    const folder = s.group_id == null ? '' : folderOf(s.group_id);
    $('viewer-folder').textContent = folder;
    $('viewer-folder').hidden = !folder;
    $('viewer-title').textContent = S.shown.on_top ? t('[Always on top]') : '';
  }

  function drawTabs() {
    $('viewer-tabs').replaceChildren(...V.tabs(S.details).map(([id, label]) => {
      const b = el('button', 'tab', label);
      b.setAttribute('role', 'tab');
      b.setAttribute('aria-selected', id === S.tab ? 'true' : 'false');
      b.addEventListener('click', () => view(id));
      return b;
    }));
  }

  async function drawBody() {
    const { details, tab } = S;
    // RTF is drawn as it looks, if the app can make something of it.
    if (tab === 'rtf' && details.rtf_html === undefined) details.rtf_html = (await invoke('viewer_rtf', { id: details.summary.id }).catch(() => null)) || null;
    if (S.details !== details || S.tab !== tab) return;
    S.zoom = null;
    V.draw(body, details, tab, {
      settings: S.settings,
      groupName,
      hotkey,
      search: S.shown.search,
      footer: true,
      scaled: () => change({ scale_images: !V.options(S.settings).scale_images }),
      zoomed: (zoom) => { S.zoom = zoom; showFooter(); },
    });
    body.scrollTop = 0;
    body.scrollLeft = 0;
    showFooter();
  }

  function view(tab) {
    S.tab = tab;
    drawTabs();
    drawBody();
  }

  /** Show what the app says is to be shown. A clip that is as it was is left alone, so that text selected in it stays selected. */
  async function show(shown) {
    const other = !S.shown || S.shown.id !== shown.id;
    S.shown = shown;
    let details;
    try {
      const [found, groups, hotkeys] = await Promise.all([invoke('clip_details', { id: shown.id }), invoke('list_groups'), invoke('window_hotkeys').catch(() => null)]);
      [details, S.groups, S.hotkeys] = [found, groups, hotkeys || []];
    } catch (e) {
      invoke('viewer_hide');
      return;
    }
    if (S.shown !== shown) return;
    const drawn = JSON.stringify([details, shown.search, S.hotkeys]);
    if (drawn === S.drawn) {
      showFooter();
      return;
    }
    S.drawn = drawn;
    S.details = details;
    if (other || !V.tabs(details).some(([id]) => id === S.tab)) S.tab = V.firstTab(details);
    drawTabs();
    await drawBody();
  }

  // ---- its options --------------------------------------------------------------------------------

  async function change(patch) {
    try {
      S.settings = await V.change(S.settings, patch);
      if ('size_to_content' in patch) await invoke('viewer_fit', { at: { left: 0, bottom: 0, ...V.size(S.details) } });
      if ('scale_images' in patch || 'wrap_text' in patch) await drawBody();
    } catch (e) {
      toast(String(e), 'error');
    }
  }

  const toggleOnTop = () => invoke('viewer_toggle_on_top').catch((e) => toast(String(e), 'error'));
  const keysOf = (id) => { const command = K.commands(S.settings).find((c) => c.id === id); return command ? K.menuKeys(S.settings, command) : ''; };

  async function openMenu(x, y) {
    const items = V.menu({ settings: S.settings, details: S.details, tab: S.tab, own: true, onTop: S.shown.on_top, change, view, toggleOnTop, keys: keysOf });
    const zoom = S.info && S.info.zoom_supported ? (S.settings.ui_zoom || 100) / 100 : 1;
    try {
      const { Menu } = window.__TAURI__.menu;
      const { LogicalPosition } = window.__TAURI__.dpi;
      const menu = await Menu.new({
        items: items.map((item) => (item === '-' ? { item: 'Separator' } : {
          ...K.menuEntry(item.label.replace(/&/g, '&&'), item.shortcut, S.info && S.info.os),
          enabled: !item.disabled,
          checked: !!item.checked,
          action: () => item.action(),
        })),
      });
      // On Linux popup() returns while the menu is still open: it is freed when the next one opens.
      if (S.menu) S.menu.close().catch(() => {});
      S.menu = menu;
      await invoke('context_menu_opening');
      await menu.popup(new LogicalPosition(x * zoom, y * zoom));
    } catch (e) {
      toast(t("Couldn't open the menu: {error}", { error: e }), 'error');
    }
  }

  // ---- keys -----------------------------------------------------------------------------------------

  const plain = (e) => !e.ctrlKey && !e.altKey && !e.metaKey && !e.shiftKey;
  const MODIFIERS = new Set(['Shift', 'Control', 'Alt', 'Meta', 'CapsLock', 'Fn', 'AltGraph', 'Dead', 'Process']);
  /** Keys that scroll, or move from one thing to the next. */
  const OWN = new Set(['ArrowUp', 'ArrowDown', 'ArrowLeft', 'ArrowRight', 'PageUp', 'PageDown', 'Home', 'End', ' ', 'Tab']);

  function onKeyDown(e) {
    const main = isMac ? e.metaKey : e.ctrlKey;
    const key = e.key.toLowerCase();
    if (MODIFIERS.has(e.key) || (OWN.has(e.key) && !e.altKey && !e.metaKey && (!e.ctrlKey || e.key !== ' '))) return;
    // What is selected here is copied from here.
    if (main && !e.altKey && (key === 'c' || key === 'a') && !(isMac && e.ctrlKey)) {
      if (key === 'a') {
        e.preventDefault();
        window.getSelection().selectAllChildren(body);
        return;
      }
      if (String(window.getSelection())) return;
    }
    // Enter and the space bar press a button that has the keyboard.
    if (e.key === 'Enter' && e.target.tagName === 'BUTTON') return;
    e.preventDefault();
    // Ditto's keys for the next clip, the one before and Wrap Text. In the list a letter is typed into the search.
    if (plain(e) && (key === 'n' || key === 'p')) ask({ step: key === 'n' ? 1 : -1 });
    else if (plain(e) && key === 'w') change({ wrap_text: !V.options(S.settings).wrap_text });
    else if (plain(e) && e.key === 'Escape' && !(S.shown && S.shown.on_top)) invoke('viewer_hide');
    else if ([...e.key].length > 1 || e.ctrlKey || e.altKey || e.metaKey) ask({ key: { key: e.key, code: e.code, ctrlKey: e.ctrlKey, altKey: e.altKey, shiftKey: e.shiftKey, metaKey: e.metaKey, repeat: e.repeat, keyCode: e.keyCode } });
  }

  // ---- the window -----------------------------------------------------------------------------------

  function bindEvents() {
    document.addEventListener('keydown', onKeyDown);
    $('viewer-close').addEventListener('click', () => invoke('viewer_hide'));
    $('viewer-options').addEventListener('click', () => {
      const r = $('viewer-options').getBoundingClientRect();
      openMenu(r.left, r.top);
    });
    // The window is moved by its upper edge, and a double click there keeps it on top, as in Ditto.
    $('viewer-head').addEventListener('mousedown', (e) => {
      if (e.button !== 0 || e.target.closest('button')) return;
      e.preventDefault();
      if (e.detail === 2) toggleOnTop();
      else if (window.__TAURI__.window) window.__TAURI__.window.getCurrentWindow().startDragging();
    });
    // Ditto's menu, anywhere but on text that is selected, which has its own.
    document.addEventListener('contextmenu', (e) => {
      if (body.contains(e.target) && String(window.getSelection())) return;
      e.preventDefault();
      openMenu(e.clientX, e.clientY);
    });
    document.addEventListener('copy', () => {
      if (!String(window.getSelection()).trim()) return;
      toast(t('Copied to the clipboard'));
      ask({ copied: true });
    });
    window.addEventListener('resize', () => {
      const img = body.querySelector('img');
      if (S.tab !== 'image' || !img || !S.details.image_size) return;
      S.zoom = img.clientWidth / S.details.image_size[0];
      showFooter();
    });

    listen('viewer-show', (e) => show(e.payload));
    // What was asked for in the list: the next place that is searched for.
    listen('viewer-find', (e) => V.find(body, !!(e.payload && e.payload.back)));
    listen('clips-changed', () => S.shown && show({ ...S.shown }));
    listen('groups-changed', () => S.shown && show({ ...S.shown }));
    listen('settings-changed', async (e) => {
      const before = V.options(S.settings);
      const wasDark = V.isDark();
      S.settings = e.payload;
      D.applyAppearance(S.settings);
      await D.setLanguage(S.settings.language);
      const now = V.options(S.settings);
      if (S.details && (before.wrap_text !== now.wrap_text || before.scale_images !== now.scale_images || wasDark !== V.isDark())) drawBody();
    });
  }

  function retranslate() {
    if (!S.details) return;
    drawTabs();
    drawBody();
  }

  async function init() {
    $('viewer-close').append(icon('close'));
    $('viewer-options').append(icon('options'));
    S.settings = await invoke('get_settings');
    D.applyAppearance(S.settings);
    await D.setLanguage(S.settings.language);
    D.i18n.onChange(retranslate);
    S.info = await invoke('app_info');
    bindEvents();
    const shown = await invoke('viewer_shown');
    if (shown) await show(shown);
  }

  init().catch((e) => {
    document.body.textContent = t('Ditto-RS could not start its window: {error}', { error: e });
  });
})();
