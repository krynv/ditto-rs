// Quick-paste window: list, search, keyboard, menus and dialogs (Ditto's CQPasteWnd).
'use strict';

(function () {
  const D = window.Ditto;
  const { invoke, listen, isMac, el, toast, t, tn } = D;
  const { mark } = D.i18n;
  const K = D.shortcuts;
  const PAGE = 100;

  const ICONS = {
    search: '<circle cx="11" cy="11" r="6.5"/><path d="m20 20-4.2-4.2"/>',
    dots: '<circle cx="5" cy="12" r="1.2" fill="currentColor"/><circle cx="12" cy="12" r="1.2" fill="currentColor"/><circle cx="19" cy="12" r="1.2" fill="currentColor"/>',
    pin: '<path d="M9 4h6l-1 6 3 3v1H7v-1l3-3z"/><path d="M12 14v6"/>',
    keyboard: '<rect x="3" y="6" width="18" height="12" rx="2"/><path d="M7 10h.01M11 10h.01M15 10h.01M7 14h10"/>',
    lock: '<rect x="5" y="11" width="14" height="9" rx="2"/><path d="M8 11V8a4 4 0 0 1 8 0v3"/>',
    folder: '<path d="M3 7a2 2 0 0 1 2-2h4l2 2h8a2 2 0 0 1 2 2v8a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2z"/>',
    file: '<path d="M14 3H7a2 2 0 0 0-2 2v14a2 2 0 0 0 2 2h10a2 2 0 0 0 2-2V8z"/><path d="M14 3v5h5"/>',
    chevron: '<path d="m6 9 6 6 6-6"/>',
    check: '<path d="m5 12 5 5 9-10"/>',
    close: '<path d="M6 6l12 12M18 6 6 18"/>',
    clips: '<rect x="6" y="4" width="12" height="16" rx="2"/><path d="M9 4h6v3H9z"/>',
  };

  function icon(name) {
    const holder = document.createElement('span');
    holder.innerHTML = `<svg class="icon" viewBox="0 0 24 24" aria-hidden="true">${ICONS[name]}</svg>`;
    return holder.firstChild;
  }

  const $ = (id) => document.getElementById(id);
  const listEl = $('list');
  const searchEl = $('search');
  const dialogLayer = $('dialog-layer');
  const previewEl = $('preview');

  const S = {
    settings: null,
    info: null,
    items: [],
    hasMore: false,
    loading: false,
    cursor: -1,
    anchor: -1,
    selected: new Set(),
    scope: { kind: 'main' },
    groups: [],
    query: '',
    transforms: [],
    capturePaused: false,
    targetApp: null,
    reloadSeq: 0,
    preview: { open: false, tab: null, details: null, drawn: null },
    // Text was copied out of the preview: { until, id }. `id` is the clip it became, once the
    // history has it. See followCopy.
    follow: null,
    // What is being edited (editor.js), while its dialog is open.
    editor: null,
    thumbs: new Map(),
    // What the rows of clips with RTF show: id -> HTML, '' for nothing.
    formatted: new Map(),
    // The commands that keys can be assigned to: id -> command (shortcuts.js).
    commands: new Map(),
  };

  // Translated where they are shown: t(MODE_LABELS[mode]).
  const MODE_LABELS = { wildcard: mark('Wildcard'), contains: mark('Contains'), regex: mark('Regex') };

  // ---- helpers ------------------------------------------------------------------------

  const primaryMod = (e) => (isMac ? e.metaKey : e.ctrlKey);
  // A search lists the groups it finds after the clips. They are rows like these, but no clips.
  const groupRows = (response) => (response.groups || []).map((g) => ({ id: -g.id, group: g, kind: 'group', description: g.name, formats: [] }));
  const currentClip = () => (S.cursor >= 0 && S.items[S.cursor] && !S.items[S.cursor].group ? S.items[S.cursor] : null);
  /** The group whose row is the current one, while no clip is selected. */
  const currentGroup = () => ((S.items[S.cursor] && !selectedIds().length && S.items[S.cursor].group) || null);
  const openGroup = (group) => {
    searchEl.value = '';
    S.query = '';
    return setScope({ kind: 'group', id: group.id });
  };
  const inGroup = () => S.scope.kind === 'group';
  const groupName = (id) => (S.groups.find((g) => g.id === id) || {}).name;

  function selectedIds() {
    // In list order, so multi-paste follows Ditto's order rules.
    return selectedClips().map((c) => c.id);
  }

  function selectedClips() {
    return S.items.filter((c) => !c.group && S.selected.has(c.id));
  }

  async function call(cmd, args, okMessage) {
    try {
      const result = await invoke(cmd, args);
      if (okMessage) toast(okMessage);
      return result;
    } catch (e) {
      toast(String(e), 'error');
      throw e;
    }
  }

  async function saveSettings(patch) {
    const next = { ...S.settings, ...patch };
    const res = await call('save_settings', { settings: next });
    S.settings = res.settings;
    res.warnings.forEach((w) => toast(w, 'error'));
    return res.settings;
  }

  // ---- list rendering -------------------------------------------------------------------

  function displayText(desc) {
    let text = desc.replace(/\r\n?/g, '\n');
    if (!S.settings.show_leading_whitespace) text = text.replace(/^\s+/, '');
    return text;
  }

  // Rows with formatted text (Ditto's DrawRtfText). The text is got when its row comes into sight.
  const formattedObserver = new IntersectionObserver((entries) => {
    for (const { target, isIntersecting } of entries) {
      if (!isIntersecting) continue;
      formattedObserver.unobserve(target);
      const id = Number(target.dataset.formatted);
      Promise.resolve(invoke('clip_row', { id })).then((html) => {
        S.formatted.set(id, html || '');
        if (target.isConnected) showFormatted(target, html);
      }, () => {});
    }
  });

  function showFormatted(node, html) {
    if (!html) return;
    // The app makes this out of the clip (ditto-core's rich.rs), with no markup but the kinds it knows.
    node.innerHTML = html;
    node.classList.add('formatted');
  }

  function drawFormatted(node, id) {
    if (S.formatted.has(id)) {
      showFormatted(node, S.formatted.get(id));
      return;
    }
    node.dataset.formatted = String(id);
    formattedObserver.observe(node);
  }

  function renderRow(clip, index) {
    const row = el('div', 'clip');
    row.dataset.index = String(index);
    row.setAttribute('role', 'option');
    if (clip.group) {
      row.classList.add('group-row');
      const text = el('div', 'text', clip.group.name);
      const body = el('div', 'body');
      body.append(text);
      const badges = el('div', 'badges');
      badges.append(el('span', 'count', String(clip.group.clip_count)), icon('folder'));
      row.append(el('span', 'num', S.settings.show_quick_paste_numbers && index < 10 ? String((index + 1) % 10) : ''), body, badges);
      row.setAttribute('aria-label', `${t('Group')}: ${clip.group.name}`);
      return row;
    }

    const num = el('span', 'num', S.settings.show_quick_paste_numbers && index < 10 ? String((index + 1) % 10) : '');
    row.append(num);
    // It has been used since it was copied.
    const pasted = clip.last_used_at !== clip.created_at;
    row.classList.toggle('pasted', pasted && S.settings.show_pasted_indicator);

    const body = el('div', 'body');
    if (clip.kind === 'image' && clip.has_thumbnail && S.settings.show_thumbnails) {
      const img = el('img', 'thumb');
      img.alt = clip.description;
      img.dataset.thumb = String(clip.id);
      img.draggable = false;
      const cached = S.thumbs.get(clip.id);
      if (cached) img.src = cached;
      else thumbObserver.observe(img);
      body.append(img);
    } else if (clip.kind === 'files') {
      const { files, from } = D.remoteFiles ? D.remoteFiles.lines(clip) : { files: clip.description.split('\n').filter(Boolean), from: '' };
      const box = el('div', 'files');
      const shown = Math.max(1, S.settings.lines_per_clip);
      files.slice(0, shown).forEach((path) => {
        const line = el('div', 'file');
        const cut = Math.max(path.lastIndexOf('/'), path.lastIndexOf('\\'));
        line.append(icon('file'), el('span', 'name', cut >= 0 ? path.slice(cut + 1) || path : path));
        // The folder is truncated from the left (direction: rtl); left-to-right marks keep
        // the slashes where they belong.
        const lrm = String.fromCharCode(0x200e);
        if (cut > 0) line.append(el('span', 'dir', lrm + path.slice(0, cut) + lrm));
        box.append(line);
      });
      if (files.length > shown) box.append(el('span', 'more', t('+{count} more', { count: files.length - shown })));
      // The files are on another computer.
      if (from) box.append(el('span', 'more', from));
      body.append(box);
    } else {
      const text = displayText(clip.description);
      const node = el('div', 'text', text || t('(blank)'));
      if (!text.trim()) node.classList.add('blank');
      if (S.settings.draw_rtf && clip.formats.includes('rtf')) drawFormatted(node, clip.id);
      body.append(node);
      if (clip.kind === 'image') body.append(el('div', 'image-label', t('Image')));
    }
    row.append(body);

    const badges = el('span', 'badges');
    const sticky = inGroup() ? clip.group_sticky : clip.sticky;
    if (sticky) {
      const pin = icon('pin');
      pin.classList.add('sticky');
      badges.append(pin);
    }
    if (clip.hotkey) badges.append(icon('keyboard'));
    if (clip.never_auto_delete) badges.append(icon('lock'));
    if (!inGroup() && clip.group_id != null) badges.append(icon('folder'));
    if (badges.childNodes.length) row.append(badges);

    const parts = [];
    if (clip.source_app) parts.push(t('Copied in {app}', { app: clip.source_app }));
    parts.push(D.timeAgo(clip.created_at));
    if (pasted) parts.push(`${t('Last used')}: ${D.timeAgo(clip.last_used_at)}`);
    parts.push(D.formatBytes(clip.size_bytes));
    if (clip.group_id != null && groupName(clip.group_id)) parts.push(`${t('Group')}: ${groupName(clip.group_id)}`);
    if (clip.hotkey) parts.push(`${t('Hotkey')}: ${D.prettyAccelerator(clip.hotkey)}`);
    if (clip.quick_paste_text) parts.push(`${t('Quick Paste Text')}: ${clip.quick_paste_text}`);
    row.title = parts.join(' - ');
    return row;
  }

  function renderList() {
    listEl.textContent = '';
    const frag = document.createDocumentFragment();
    S.items.forEach((clip, i) => frag.append(renderRow(clip, i)));
    listEl.append(frag);
    updateLoadMore();
    updateSelection();
    updateEmpty();
  }

  function appendRows(start) {
    const frag = document.createDocumentFragment();
    for (let i = start; i < S.items.length; i++) frag.append(renderRow(S.items[i], i));
    const marker = listEl.querySelector('.load-more');
    listEl.insertBefore(frag, marker);
    updateLoadMore();
    updateSelection();
  }

  function updateLoadMore() {
    let marker = listEl.querySelector('.load-more');
    if (S.hasMore) {
      if (!marker) {
        marker = el('div', 'load-more', t('Loading more…'));
        listEl.append(marker);
      }
    } else if (marker) {
      marker.remove();
    }
  }

  function rowAt(index) {
    return listEl.children[index] && listEl.children[index].classList.contains('clip') ? listEl.children[index] : null;
  }

  function updateSelection() {
    for (const row of listEl.querySelectorAll('.clip')) {
      const i = Number(row.dataset.index);
      const clip = S.items[i];
      const selected = !!clip && S.selected.has(clip.id);
      row.classList.toggle('selected', selected);
      row.classList.toggle('cursor', i === S.cursor);
      row.setAttribute('aria-selected', selected ? 'true' : 'false');
    }
  }

  function updateEmpty() {
    const empty = $('empty');
    if (S.items.length) {
      empty.hidden = true;
      return;
    }
    empty.textContent = '';
    if (S.query) {
      empty.append(el('strong', null, t('No clips match “{query}”', { query: S.query })));
      empty.append(el('span', null, t('{mode} search - Esc clears it', { mode: t(MODE_LABELS[S.settings.search_mode]) })));
    } else if (inGroup()) {
      empty.append(el('strong', null, t('This group is empty')));
      empty.append(el('span', null, t('Right-click a clip and choose Groups ▸ Move to Group to add it here.')));
    } else {
      empty.append(el('strong', null, t('Nothing copied yet')));
      const hint = el('span');
      const hotkey = D.prettyAccelerator(S.settings.hotkey_activate);
      hint.append(t('Copy some text or an image and it shows up here.'));
      // Without a hot key there is no key to name.
      if (hotkey) {
        // One sentence with the key in it: the translation says where the key goes.
        const [before, after] = t('Press {key} anywhere to open this window.').split('{key}');
        hint.append(' ', before, el('kbd', null, hotkey), after || '');
      }
      empty.append(hint);
    }
    empty.hidden = false;
  }

  const thumbObserver = new IntersectionObserver((entries) => {
    for (const entry of entries) {
      if (!entry.isIntersecting) continue;
      const img = entry.target;
      thumbObserver.unobserve(img);
      const id = Number(img.dataset.thumb);
      invoke('clip_thumbnail', { id }).then((url) => {
        if (!url) return;
        S.thumbs.set(id, url);
        img.src = url;
      }).catch(() => {});
    }
  }, { root: listEl, rootMargin: '200px' });

  // ---- data -----------------------------------------------------------------------------

  async function reload({ resetCursor = false } = {}) {
    const seq = ++S.reloadSeq;
    const keepId = resetCursor ? null : (currentClip() || {}).id;
    const keepSelected = resetCursor ? new Set() : new Set(S.selected);
    const limit = resetCursor ? PAGE : Math.max(PAGE, S.items.length);
    let res;
    try {
      res = await invoke('list_clips', { request: { scope: S.scope, query: S.query, offset: 0, limit } });
    } catch (e) {
      toast(String(e), 'error');
      return;
    }
    if (seq !== S.reloadSeq) return;
    S.items = [...res.items, ...groupRows(res)];
    S.hasMore = res.has_more;
    searchEl.classList.toggle('invalid', !!res.search_error);
    searchEl.title = res.search_error ? t('Invalid pattern: {error}', { error: res.search_error }) : '';
    let cursor = keepId != null ? S.items.findIndex((c) => c.id === keepId) : -1;
    if (cursor < 0) cursor = S.items.length ? Math.min(Math.max(S.cursor, 0), S.items.length - 1) : -1;
    if (resetCursor) cursor = S.items.length ? 0 : -1;
    S.selected = new Set(S.items.filter((c) => keepSelected.has(c.id)).map((c) => c.id));
    if (cursor >= 0 && !S.selected.has(S.items[cursor].id)) {
      if (!S.selected.size) S.selected.add(S.items[cursor].id);
    }
    S.cursor = cursor;
    S.anchor = cursor;
    renderList();
    if (resetCursor) listEl.scrollTop = 0;
    scrollToCursor();
    if (S.preview.open) refreshPreview();
    else followCopy(true);
  }

  let reloadTimer = null;
  function scheduleReload() {
    clearTimeout(reloadTimer);
    reloadTimer = setTimeout(() => reload(), 40);
  }

  async function loadMore() {
    if (S.loading || !S.hasMore) return;
    S.loading = true;
    const seq = S.reloadSeq;
    try {
      const res = await invoke('list_clips', { request: { scope: S.scope, query: S.query, offset: S.items.length, limit: PAGE } });
      if (seq !== S.reloadSeq) return;
      const start = S.items.length;
      S.items.push(...res.items, ...groupRows(res));
      S.hasMore = res.has_more;
      appendRows(start);
    } catch (e) {
      toast(String(e), 'error');
    } finally {
      S.loading = false;
    }
  }

  async function loadGroups() {
    try {
      S.groups = await invoke('list_groups');
    } catch (e) {
      S.groups = [];
    }
    if (inGroup() && !S.groups.some((g) => g.id === S.scope.id)) S.scope = { kind: 'main' };
  }

  // ---- selection ------------------------------------------------------------------------

  function scrollToCursor() {
    const row = rowAt(S.cursor);
    if (row) row.scrollIntoView({ block: 'nearest' });
  }

  function moveCursor(to, { extend = false, toggle = false } = {}) {
    S.follow = null;
    if (!S.items.length) return;
    const index = Math.max(0, Math.min(S.items.length - 1, to));
    const id = S.items[index].id;
    if (extend) {
      if (S.anchor < 0) S.anchor = S.cursor >= 0 ? S.cursor : index;
      const [a, b] = [Math.min(S.anchor, index), Math.max(S.anchor, index)];
      S.selected = new Set(S.items.slice(a, b + 1).map((c) => c.id));
    } else if (toggle) {
      if (S.selected.has(id) && S.selected.size > 1) S.selected.delete(id);
      else S.selected.add(id);
      S.anchor = index;
    } else {
      S.selected = new Set([id]);
      S.anchor = index;
    }
    S.cursor = index;
    updateSelection();
    scrollToCursor();
    if (index >= S.items.length - 5) loadMore();
    if (S.preview.open) refreshPreview();
  }

  function selectAll() {
    S.selected = new Set(S.items.map((c) => c.id));
    updateSelection();
  }

  function pageSize() {
    const row = listEl.querySelector('.clip');
    const h = row ? row.offsetHeight : 40;
    return Math.max(1, Math.floor(listEl.clientHeight / h) - 1);
  }

  // ---- actions --------------------------------------------------------------------------

  async function paste(opts = {}) {
    const group = opts.ids ? null : currentGroup();
    if (group) {
      await openGroup(group);
      return;
    }
    const ids = opts.ids || selectedIds();
    if (!ids.length) return;
    try {
      await invoke('paste_clips', {
        request: {
          ids,
          plain_text: !!opts.plain,
          transform: opts.transform || null,
          combine_images: opts.combine || null,
          keep_order: !!opts.keepOrder,
          from_popup: true,
          from_group: inGroup(),
          script: opts.script || null,
        },
      });
    } catch (e) {
      toast(String(e), 'error');
    }
  }

  function pastePosition(position, plain) {
    if (position >= S.items.length) return;
    moveCursor(position);
    if (S.items[position].group) openGroup(S.items[position].group);
    else paste({ ids: [S.items[position].id], plain });
  }

  async function copySelection(plain) {
    const ids = selectedIds();
    if (!ids.length) return;
    const said = tn('Copied to the clipboard', 'Copied {count} clips', ids.length);
    await call('copy_clips', { ids, plain_text: !!plain }, D.remoteFiles && !plain ? D.remoteFiles.copied(selectedClips(), said) : said);
  }

  async function deleteSelection() {
    const group = currentGroup();
    if (group) {
      deleteGroupDialog(group.id);
      return;
    }
    const ids = selectedIds();
    if (!ids.length) return;
    const doDelete = async () => {
      // Keep the cursor near where it was.
      S.selected = new Set();
      await call('delete_clips', { ids });
    };
    if (!S.settings.prompt_on_delete) return doDelete();
    confirmDialog({
      title: t('Delete selected clips?'),
      message: tn('1 clip. This cannot be undone.', '{count} clips. This cannot be undone.', ids.length),
      confirm: t('Delete'),
      danger: true,
      onConfirm: doDelete,
    });
  }

  function hide() {
    invoke('hide_popup');
  }

  function clearSearch() {
    searchEl.value = '';
    applySearch();
  }

  let searchTimer = null;
  function applySearch() {
    clearTimeout(searchTimer);
    if (searchEl.value === S.query) return;
    S.query = searchEl.value;
    reload({ resetCursor: true });
  }

  async function cycleMode() {
    const order = ['wildcard', 'contains', 'regex'];
    const next = order[(order.indexOf(S.settings.search_mode) + 1) % order.length];
    await saveSettings({ search_mode: next });
    updateModeButton();
    reload({ resetCursor: true });
  }

  async function toggleKeepOpen() {
    const keep = await call('toggle_keep_open');
    S.settings.keep_open_on_blur = keep;
    updateHeader();
    toast(keep ? t('The window stays open when it loses focus') : t('The window closes when it loses focus'));
  }

  async function setScope(scope) {
    S.scope = scope;
    updateHeader();
    await reload({ resetCursor: true });
  }

  // ---- header / footer --------------------------------------------------------------------

  function updateHeader() {
    $('group-name').textContent = inGroup() ? groupName(S.scope.id) || t('Group') : t('All clips');
    const groupIcon = $('group-icon');
    groupIcon.textContent = '';
    groupIcon.append(icon(inGroup() ? 'folder' : 'clips'));
    const status = $('status');
    status.textContent = '';
    if (S.capturePaused) {
      status.append(el('span', 'paused', t('● Not saving copies')));
      status.title = t('Copies are not being saved. Turn "Connect To Clipboard" back on in the menu.');
    } else if (S.targetApp) {
      status.append(el('span', null, `→ ${S.targetApp}`));
      status.title = t('Pastes into {app}', { app: S.targetApp });
    } else {
      status.title = '';
    }
    $('pin-button').setAttribute('aria-pressed', S.settings.keep_open_on_blur ? 'true' : 'false');
  }

  function updateModeButton() {
    $('mode-button').textContent = t(MODE_LABELS[S.settings.search_mode] || MODE_LABELS.wildcard);
  }

  function updateBanner() {
    const banner = $('banner');
    banner.textContent = '';
    banner.hidden = true;
    if (S.info && !S.info.can_paste) {
      banner.append(el('span', null, t('Allow Accessibility access so Ditto-RS can paste for you. Until then, clips are copied and you paste with {shortcut}.', { shortcut: isMac ? '⌘V' : 'Ctrl+V' })));
      const btn = el('button', 'btn', t('Allow…'));
      btn.addEventListener('click', async () => {
        await invoke('request_paste_permission');
        S.info = await invoke('app_info');
        updateBanner();
      });
      banner.append(btn);
      banner.hidden = false;
    } else if (S.info && S.info.hotkey_problems.length) {
      banner.append(el('span', null, t('Hotkey problem: {problem}', { problem: D.prettyProblem(S.info.hotkey_problems[0]) })));
      const btn = el('button', 'btn', t('Options…'));
      btn.addEventListener('click', () => invoke('open_settings'));
      banner.append(btn);
      banner.hidden = false;
    }
  }

  // ---- preview (F3) -----------------------------------------------------------------------

  async function refreshPreview() {
    const clip = currentClip();
    if (!clip) {
      closePreview();
      return;
    }
    let details;
    try {
      details = await invoke('clip_details', { id: clip.id });
    } catch (e) {
      toast(String(e), 'error');
      return;
    }
    if ((currentClip() || {}).id !== clip.id) return;
    S.preview.details = details;
    const tabs = [];
    if (details.image) tabs.push(['image', t('Image')]);
    if (details.image_text) tabs.push(['image-text', t('Text in Image')]);
    if (details.files.length) tabs.push(['files', t('Files')]);
    if (details.text != null) tabs.push(['text', t('Text')]);
    if (details.html) tabs.push(['html', 'HTML']);
    if (details.rtf_text != null) tabs.push(['rtf', 'RTF']);
    tabs.push(['info', t('Info')]);
    if (!tabs.some(([id]) => id === S.preview.tab)) S.preview.tab = tabs[0][0];
    // The list reloads when anything is copied, but this clip may be just as it was. Then the
    // preview is left alone, so that text selected in it stays selected.
    const drawn = JSON.stringify([S.preview.tab, details]);
    if (!previewEl.hidden && drawn === S.preview.drawn) return;
    S.preview.drawn = drawn;
    const tabBox = $('preview-tabs');
    tabBox.textContent = '';
    for (const [id, label] of tabs) {
      const b = el('button', 'tab', label);
      b.setAttribute('role', 'tab');
      b.setAttribute('aria-selected', id === S.preview.tab ? 'true' : 'false');
      b.addEventListener('click', () => {
        S.preview.tab = id;
        refreshPreview();
      });
      tabBox.append(b);
    }
    const total = details.formats.reduce((n, f) => n + f.size, 0);
    $('preview-meta').textContent = `${D.formatBytes(total)} - ${D.timeAgo(details.summary.created_at)}`;
    renderPreviewBody(details);
    previewEl.hidden = false;
  }

  function renderPreviewBody(d) {
    const body = $('preview-body');
    body.textContent = '';
    body.classList.remove('html-mode');
    switch (S.preview.tab) {
      case 'image': {
        const img = el('img');
        img.src = d.image;
        img.alt = d.summary.description;
        body.append(img);
        if (d.image_size) body.append(el('p', 'muted', `${d.image_size[0]} × ${d.image_size[1]} px`));
        break;
      }
      case 'image-text':
        // What search matches for this image (recognised on this computer).
        body.append(el('pre', null, d.image_text));
        break;
      case 'files':
        d.files.forEach((f) => body.append(el('div', 'file-line', f)));
        if (D.remoteFiles && d.remote_files) body.append(D.remoteFiles.origin(d));
        break;
      case 'text':
        body.append(el('pre', null, d.text + (d.text_truncated ? '\n…' : '')));
        break;
      case 'rtf':
        body.append(el('pre', null, d.rtf_text));
        break;
      case 'html': {
        body.classList.add('html-mode');
        const frame = el('iframe');
        frame.setAttribute('sandbox', '');
        frame.srcdoc = `<!doctype html><meta charset="utf-8"><style>body{font-family:system-ui,sans-serif;font-size:13px;margin:10px;color:#111}img{max-width:100%}</style>${d.html}`;
        body.append(frame);
        break;
      }
      default: {
        const s = d.summary;
        const table = el('table', 'info');
        const rows = [
          [t('Title'), s.description.split('\n')[0]],
          [t('Created'), D.formatDate(s.created_at)],
          [t('Last used'), D.formatDate(s.last_used_at)],
          [t('Copied in'), s.source_app || '-'],
          [t('Group'), s.group_id != null ? groupName(s.group_id) || s.group_id : '-'],
          [t('Hot key'), s.hotkey ? D.prettyAccelerator(s.hotkey) : '-'],
          [t('Quick paste text'), s.quick_paste_text || '-'],
          [t('Sticky'), s.sticky || s.group_sticky ? t('Yes') : t('No')],
          [t('Never auto delete'), s.never_auto_delete ? t('Yes') : t('No')],
          [t('Formats'), d.formats.map((f) => `${f.name} (${D.formatBytes(f.size)})`).join(', ')],
        ];
        if (s.kind === 'image') {
          const found = d.image_text == null ? t('Not read yet') : d.image_text ? t('{count} characters, searchable', { count: D.i18n.number(d.image_text.length) }) : t('None found');
          rows.push([t('Text in image'), found]);
        }
        for (const [k, v] of rows) {
          const tr = el('tr');
          tr.append(el('td', null, k), el('td', null, String(v)));
          table.append(tr);
        }
        body.append(table);
      }
    }
  }

  function togglePreview() {
    if (S.preview.open) closePreview();
    else {
      S.preview.open = true;
      refreshPreview();
    }
  }

  function closePreview() {
    S.preview.open = false;
    S.preview.drawn = null;
    previewEl.hidden = true;
    searchEl.focus();
    followCopy(false);
  }

  // Text in the preview can be selected and copied, with the keyboard or the right-click
  // menu. That is a copy like any other: it goes to the clipboard and the history picks it up
  // from there. Once the preview is closed the new clip is the selected one, so that Enter
  // pastes what was just copied.

  /** The text selected in the preview, or '' when none is. */
  function pickedText() {
    const selection = window.getSelection();
    if (!S.preview.open || !selection || selection.isCollapsed) return '';
    if (!$('preview-body').contains(selection.anchorNode)) return '';
    const text = String(selection);
    return text.trim() ? text : '';
  }

  /** Select the clip that was copied out of the preview, once the list is showing again. */
  function followCopy(reloaded) {
    const follow = S.follow;
    if (!follow || S.preview.open) return;
    if (follow.id == null) {
      // The copy has not reached the history yet. It is not waited for for long.
      if (Date.now() > follow.until) S.follow = null;
      return;
    }
    const index = S.items.findIndex((c) => c.id === follow.id);
    if (index < 0 && !reloaded) return; // the list has not caught up yet
    S.follow = null;
    if (index >= 0) moveCursor(index);
  }

  // ---- menus ------------------------------------------------------------------------------
  // The right-click, group and toolbar menus are native OS menus, as in Ditto: they can extend
  // past the small quick-paste window, and the OS handles submenus, hover and the keyboard.
  // Items are { label, shortcut?, checked?, disabled?, action? | submenu? } or '-' (separator).
  // `submenu` is an array or a function returning one; it is only built for enabled items.
  // `shortcut` is written as shortcuts.js writes it ("Mod+E").

  const nativeMenu = window.__TAURI__.menu;
  const { LogicalPosition } = window.__TAURI__.dpi;
  // The last menu shown. On Linux popup() returns while the menu is still open, so a menu is
  // freed when the next one opens instead of straight after popup().
  let shownMenu = null;

  /** Our menu items → Tauri menu item options, so one IPC call builds the whole tree. */
  function nativeItems(items, withShortcuts) {
    const out = [];
    const isSeparator = (option) => option.item === 'Separator';
    for (const item of items) {
      if (item === '-') {
        if (out.length && !isSeparator(out[out.length - 1])) out.push({ item: 'Separator' });
        continue;
      }
      // A single & marks a mnemonic on every platform; && shows a literal &.
      const base = { text: item.label.replace(/&/g, '&&'), enabled: !item.disabled };
      if (item.submenu) {
        const children = item.disabled ? [] : typeof item.submenu === 'function' ? item.submenu() : item.submenu;
        out.push({ ...base, items: nativeItems(children, withShortcuts) });
        continue;
      }
      const option = { ...base, action: () => runMenuItem(item) };
      if (withShortcuts) Object.assign(option, K.menuEntry(base.text, item.shortcut, S.info && S.info.os));
      if (item.checked !== undefined) option.checked = Boolean(item.checked);
      out.push(option);
    }
    if (out.length && isSeparator(out[out.length - 1])) out.pop();
    return out;
  }

  function runMenuItem(item) {
    searchEl.focus();
    if (item.action) item.action();
  }

  // ---- interface size --------------------------------------------------------------------

  /** How much the page is zoomed (1 = 100 %). */
  function pageZoom() {
    return S.info && S.info.zoom_supported ? (S.settings.ui_zoom || 100) / 100 : 1;
  }

  /** Change the interface size of both windows. Applies and is saved at once. */
  async function setZoom(percent) {
    if (percent === (S.settings.ui_zoom || 100)) return;
    S.settings = await call('set_ui_zoom', { percent });
    toast(t('Interface size: {percent}%', { percent: S.settings.ui_zoom }));
  }

  function zoomMenuItems() {
    const current = S.settings.ui_zoom || 100;
    return [
      { label: t('Larger'), shortcut: 'Mod+=', disabled: D.nextZoom(current, 1) === current, action: () => setZoom(D.nextZoom(current, 1)) },
      { label: t('Smaller'), shortcut: 'Mod+-', disabled: D.nextZoom(current, -1) === current, action: () => setZoom(D.nextZoom(current, -1)) },
      '-',
      ...D.ZOOM_STEPS.map((z) => ({ label: `${z}%`, checked: z === current, action: () => setZoom(z) })),
    ];
  }

  /** Show a menu with its top-left corner at (x, y) in page coordinates. */
  async function openMenu(items, x, y, title) {
    const list = title ? [{ label: title, disabled: true }, '-', ...items] : items;
    try {
      let menu;
      try {
        menu = await nativeMenu.Menu.new({ items: nativeItems(list, true) });
      } catch (err) {
        // A shortcut this platform can't display shouldn't cost the whole menu.
        console.warn('menu shortcuts dropped:', err);
        menu = await nativeMenu.Menu.new({ items: nativeItems(list, false) });
      }
      if (shownMenu) shownMenu.close().catch(() => {});
      shownMenu = menu;
      await invoke('context_menu_opening');
      // The page is zoomed by the interface size; the window's own coordinates are not.
      const zoom = pageZoom();
      await menu.popup(new LogicalPosition(x * zoom, y * zoom));
    } catch (err) {
      toast(t("Couldn't open the menu: {error}", { error: err }), 'error');
    }
  }

  function groupTree() {
    const byParent = new Map();
    for (const g of S.groups) {
      const key = g.parent_id == null ? 'root' : g.parent_id;
      if (!byParent.has(key)) byParent.set(key, []);
      byParent.get(key).push(g);
    }
    const out = [];
    const visit = (key, depth) => (byParent.get(key) || []).forEach((g) => {
      out.push({ group: g, depth });
      visit(g.id, depth + 1);
    });
    visit('root', 0);
    return out;
  }

  function moveToGroupItems() {
    const ids = selectedIds();
    const items = groupTree().map(({ group, depth }) => ({
      label: `${'    '.repeat(depth)}${group.name}`,
      action: () => call('move_to_group', { ids, group_id: group.id }, t('Moved to {group}', { group: group.name })),
    }));
    if (items.length) items.push('-');
    items.push({ label: t('Remove from group'), shortcut: menuKeys('remove_from_group'), disabled: !selectedClips().some((c) => c.group_id != null), action: () => call('move_to_group', { ids, group_id: null }) });
    items.push({ label: t('New Group…'), action: () => newGroupDialog(ids) });
    return items;
  }

  function clipMenuItems() {
    const clips = selectedClips();
    const clip = currentClip();
    const one = clips.length === 1;
    const images = clips.filter((c) => c.kind === 'image').length;
    const scope = S.scope;
    const sticky = clip && (inGroup() ? clip.group_sticky : clip.sticky);
    const keys = menuKeys;
    const ofTransform = (id) => ([...S.commands.values()].find((c) => c.transform === id) || {}).id;
    const transforms = S.transforms.map((transform) => ({ label: t(transform.label), shortcut: keys(ofTransform(transform.id)), action: () => paste({ transform: transform.id }) }));
    return [
      { label: tn('Paste', 'Paste {count} Clips', clips.length), shortcut: keys('paste_selected'), action: () => paste() },
      { label: t('Paste Plain Text Only'), shortcut: keys('paste_selected_plain_text'), action: () => paste({ plain: true }) },
      {
        label: t('Special Paste'),
        submenu: () => [
          ...transforms.slice(0, 8),
          '-',
          ...transforms.slice(8),
          '-',
          { label: t('Multiple Images Horizontally'), shortcut: keys('paste_multi_image_horizontal'), disabled: images < 1, action: () => paste({ combine: 'horizontal' }) },
          { label: t('Multiple Images Vertically'), shortcut: keys('paste_multi_image_vertical'), disabled: images < 1, action: () => paste({ combine: 'vertical' }) },
          '-',
          { label: t("Paste, Don't Change Clip Order"), shortcut: keys('paste_dont_move_clip'), action: () => paste({ keepOrder: true }) },
          // Ditto lists its paste scripts here, after a separator (scripts.js).
          ...(D.scripts ? D.scripts.pasteItems(S.settings, (guid) => paste({ script: guid }), keys) : []),
        ],
      },
      ...(D.compare ? [D.compare.menu(clips, keys)] : []),
      { label: t('Copy to Clipboard'), shortcut: keys('copy_selection'), action: () => copySelection(false) },
      '-',
      { label: t('View Full Description'), shortcut: keys('view_full_description'), disabled: !clip, action: togglePreview },
      { label: t('Edit Clip'), shortcut: keys('edit_clip'), disabled: !one || clip.kind !== 'text', action: editClipDialog },
      { label: t('New Clip'), shortcut: keys('new_clip'), action: () => editorDialog(null) },
      ...(D.qr ? [D.qr.menuItem(clips[0] || clip, openDialog, keys('export_to_qr_code'))] : []),
      { label: t('Save To File…'), shortcut: keys('save_to_file'), disabled: !one, action: () => saveToFile(clip) },
      '-',
      {
        label: t('Clip Order'),
        disabled: !one,
        submenu: () => [
          { label: t('Move To Top'), shortcut: keys('move_clip_top'), action: () => call('move_clip', { id: clip.id, op: 'top', scope }) },
          { label: t('Move Up'), shortcut: keys('move_clip_up'), action: () => call('move_clip', { id: clip.id, op: 'up', scope }) },
          { label: t('Move Down'), shortcut: keys('move_clip_down'), action: () => call('move_clip', { id: clip.id, op: 'down', scope }) },
          { label: t('Move To Last'), shortcut: keys('move_clip_last'), action: () => call('move_clip', { id: clip.id, op: 'last', scope }) },
          '-',
          { label: t('Make Top Sticky Clip'), shortcut: keys('make_top_sticky'), action: () => call('set_sticky', { id: clip.id, op: 'top', scope }) },
          { label: t('Make Last Sticky Clip'), shortcut: keys('make_last_sticky'), action: () => call('set_sticky', { id: clip.id, op: 'last', scope }) },
          { label: t('Replace Top Sticky Clip'), shortcut: keys('replace_top_sticky_clip'), action: () => call('set_sticky', { id: clip.id, op: 'replace_top', scope }) },
          { label: t('Remove Sticky Setting'), shortcut: keys('remove_sticky'), disabled: !sticky, action: () => call('set_sticky', { id: clip.id, op: 'remove', scope }) },
        ],
      },
      {
        label: t('Groups'),
        submenu: () => [
          { label: t('Move to Group'), submenu: moveToGroupItems },
          { label: t('New Group…'), shortcut: keys('new_group'), action: () => newGroupDialog([]) },
          { label: t('New Group Selection…'), shortcut: keys('new_group_selection'), action: () => newGroupDialog(selectedIds()) },
        ],
      },
      ...(D.friends ? [D.friends.sendToMenu({ ...friendsContext(), keys })] : []),
      {
        label: t('Quick Properties'),
        disabled: !one,
        submenu: () => [
          { label: t('Never Auto Delete'), shortcut: keys('never_auto_delete'), checked: clip.never_auto_delete, action: () => quickProperty(clip, { never_auto_delete: true }) },
          { label: t('Auto Delete'), shortcut: keys('auto_delete'), checked: !clip.never_auto_delete, action: () => quickProperty(clip, { never_auto_delete: false }) },
          { label: t('Remove Hot Key'), shortcut: keys('remove_hot_key'), disabled: !clip.hotkey, action: () => quickProperty(clip, { hotkey: null }) },
          { label: t('Remove Quick Paste'), shortcut: keys('remove_quick_paste'), disabled: !clip.quick_paste_text, action: () => quickProperty(clip, { quick_paste_text: null }) },
        ],
      },
      { label: t('Properties…'), shortcut: keys('clip_properties'), disabled: !one, action: propertiesDialog },
      ...(D.importExport ? ['-', D.importExport.menu(selectedIds(), keys)] : []),
      '-',
      { label: tn('Delete', 'Delete {count} Clips', clips.length), shortcut: keys('delete_selected'), action: deleteSelection },
    ];
  }

  /** What friends.js asks of this window. */
  const friendsContext = () => ({ settings: S.settings, ids: selectedIds(), openDialog, field });

  async function saveToFile(clip) {
    const path = await call('save_clip_to_file', { id: clip.id });
    if (path) toast(t('Saved to {path}', { path }));
  }

  async function quickProperty(clip, patch) {
    const props = {
      description: clip.description,
      quick_paste_text: clip.quick_paste_text,
      never_auto_delete: clip.never_auto_delete,
      hotkey: clip.hotkey,
      ...patch,
    };
    const problems = await call('update_clip_properties', { id: clip.id, properties: props });
    problems.forEach((p) => toast(p, 'error'));
  }

  function systemMenuItems() {
    const st = S.settings;
    const scopes = st.search_scopes;
    const keys = menuKeys;
    return [
      { label: t('Options…'), shortcut: keys('options'), action: () => invoke('open_settings') },
      '-',
      {
        label: t('Search Options'),
        submenu: () => [
          { label: t('Search Description'), shortcut: keys('search_description'), checked: scopes.description, action: () => toggleScope('description') },
          { label: t('Search Full Text'), shortcut: keys('search_full_text'), checked: scopes.full_text, action: () => toggleScope('full_text') },
          { label: t('Search Quick Paste'), shortcut: keys('search_quick_paste'), checked: scopes.quick_paste, action: () => toggleScope('quick_paste') },
          '-',
          { label: t('Contains Text Search'), shortcut: keys('contains_text_search'), checked: st.search_mode === 'contains', action: () => setMode('contains') },
          { label: t('Regular Expression Search'), shortcut: keys('regular_expression_search'), checked: st.search_mode === 'regex', action: () => setMode('regex') },
          { label: t('Wildcard Search'), shortcut: keys('wildcard_search'), checked: st.search_mode === 'wildcard', action: () => setMode('wildcard') },
        ],
      },
      {
        label: t('Quick Options'),
        submenu: () => [
          ...(S.info && S.info.zoom_supported ? [{ label: t('Interface Size'), submenu: zoomMenuItems }] : []),
          { label: t('Lines Per Clip'), submenu: () => [1, 2, 3, 4, 5].map((n) => ({ label: String(n), checked: st.lines_per_clip === n, action: () => saveSettings({ lines_per_clip: n }) })) },
          {
            label: t('Positioning'),
            submenu: () => [
              ['at_cursor', t('At Cursor')],
              ['at_previous_position', t('At Previous Position')],
              ['center_of_screen', t('Centre of Screen')],
            ].map(([v, label]) => ({ label, checked: st.popup_position === v, action: () => saveSettings({ popup_position: v }) })),
          },
          '-',
          { label: t('Keep Window Open'), shortcut: keys('toggle_show_persistent'), checked: st.keep_open_on_blur, action: toggleKeepOpen },
          { label: t('Show Thumbnails'), shortcut: keys('show_thumbnails'), checked: st.show_thumbnails, action: toggleThumbnails },
          { label: t('Draw RTF Text'), checked: !!st.draw_rtf, action: () => saveSettings({ draw_rtf: !S.settings.draw_rtf }) },
          { label: t('Show Quick Paste Numbers'), shortcut: keys('show_first_ten_text'), checked: st.show_quick_paste_numbers, action: toggleNumbers },
          { label: t('Show indicator a clip has been pasted'), shortcut: keys('show_clip_was_pasted'), checked: st.show_pasted_indicator, action: togglePasted },
        ],
      },
      '-',
      {
        label: t('Connect To Clipboard'),
        shortcut: keys('toggle_clipboard_connection'),
        checked: !S.capturePaused,
        action: toggleCapture,
      },
      { label: t('Save Current Clipboard'), shortcut: keys('save_current_clipboard'), action: saveCurrentClipboard },
      ...(D.importExport ? [D.importExport.importItem(keys)] : []),
      { label: t('New Clip'), shortcut: keys('new_clip'), action: () => editorDialog(null) },
      { label: t('Import Ditto Database…'), shortcut: keys('import_ditto_database'), action: importDitto },
      '-',
      { label: t('Exit'), shortcut: keys('exit'), action: () => invoke('quit') },
    ];
  }

  const setMode = (mode) => saveSettings({ search_mode: mode }).then(() => { updateModeButton(); reload({ resetCursor: true }); });
  const toggleScope = (name) => saveSettings({ search_scopes: { ...S.settings.search_scopes, [name]: !S.settings.search_scopes[name] } }).then(() => reload({ resetCursor: true }));
  const toggleNumbers = () => saveSettings({ show_quick_paste_numbers: !S.settings.show_quick_paste_numbers });
  const togglePasted = () => saveSettings({ show_pasted_indicator: !S.settings.show_pasted_indicator });
  const toggleThumbnails = () => saveSettings({ show_thumbnails: !S.settings.show_thumbnails });
  const saveCurrentClipboard = () => call('save_current_clipboard', {}, t('Saved the current clipboard'));

  async function toggleCapture() {
    S.capturePaused = await call('set_capture_paused', { paused: !S.capturePaused });
    updateHeader();
  }

  function groupMenuItems() {
    const items = [{ label: t('All clips'), shortcut: menuKeys('all_clips'), checked: !inGroup(), action: () => setScope({ kind: 'main' }) }];
    const tree = groupTree();
    if (tree.length) items.push('-');
    for (const { group, depth } of tree) {
      items.push({
        label: `${'    '.repeat(depth)}${group.name}  (${group.clip_count})`,
        checked: inGroup() && S.scope.id === group.id,
        action: () => setScope({ kind: 'group', id: group.id }),
      });
    }
    items.push('-');
    items.push({ label: t('New Group…'), shortcut: menuKeys('new_group'), action: () => newGroupDialog([]) });
    items.push({ label: t('Rename Group…'), shortcut: menuKeys('rename_group'), disabled: !inGroup(), action: () => renameGroupDialog() });
    items.push({ label: t('Delete Group…'), shortcut: menuKeys('delete_group'), disabled: !inGroup(), action: () => deleteGroupDialog() });
    return items;
  }

  function openContextMenu(x, y) {
    if (!S.items.length) {
      openMenu([...(D.importExport ? [D.importExport.importItem(menuKeys)] : []), { label: t('New Clip'), shortcut: menuKeys('new_clip'), action: () => editorDialog(null) }], x, y);
      return;
    }
    const group = currentGroup();
    if (group) {
      openMenu([
        { label: group.name, action: () => openGroup(group) },
        '-',
        { label: t('Rename Group…'), action: () => renameGroupDialog(group.id) },
        { label: t('Delete Group…'), action: () => deleteGroupDialog(group.id) },
      ], x, y);
      return;
    }
    openMenu(clipMenuItems(), x, y);
  }

  async function importDitto() {
    const report = await call('import_ditto_database');
    if (report) {
      toast(t('Imported {clips} clip(s) and {groups} group(s); skipped {duplicates} duplicate(s)', { clips: report.clips_imported, groups: report.groups_imported, duplicates: report.duplicates_skipped }));
      await loadGroups();
    }
  }

  // ---- dialogs ----------------------------------------------------------------------------

  let dialogClose = null;

  /**
   * `keys` is asked about a key first and returns whether it took it, `mayClose` is asked before
   * Esc closes the dialog, and `onClose` is told when it is gone.
   */
  function openDialog({ title, body, buttons, full = false, initialFocus, keys = () => false, mayClose = () => true, onClose = () => {} }) {
    dialogLayer.textContent = '';
    const box = el('div', `dialog${full ? ' full' : ''}`);
    box.setAttribute('role', 'dialog');
    box.setAttribute('aria-modal', 'true');
    if (title) box.append(el('h2', null, title));
    const content = el('div', 'content');
    content.append(body);
    box.append(content);
    const actions = el('div', 'actions');
    const hint = el('span', 'hint', '');
    actions.append(hint);
    let primary = null;
    for (const b of buttons) {
      const btn = el('button', `btn${b.primary ? ' primary' : ''}${b.danger ? ' danger' : ''}`, b.label);
      btn.addEventListener('click', () => b.action());
      actions.append(btn);
      if (b.primary) primary = b;
    }
    const question = el('div', 'actions');
    question.hidden = true;
    box.append(actions, question);
    dialogLayer.append(box);
    dialogLayer.hidden = false;
    const close = () => {
      dialogLayer.hidden = true;
      dialogLayer.textContent = '';
      dialogClose = null;
      onClose();
      searchEl.focus();
    };
    dialogClose = close;
    /** Ask something where the buttons are, which come back once it is answered. */
    const ask = (message, choices) => {
      const answered = (action) => {
        question.hidden = true;
        actions.hidden = false;
        (initialFocus || box).focus();
        action();
      };
      const words = el('span', 'question', message);
      words.setAttribute('role', 'alert');
      question.replaceChildren(words, ...choices.map((c) => {
        const btn = el('button', `btn${c.primary ? ' primary' : ''}`, c.label);
        btn.addEventListener('click', () => answered(c.action));
        return btn;
      }));
      question.back = () => answered(() => {});
      question.hidden = false;
      actions.hidden = true;
      question.querySelector('.btn').focus();
    };
    box.addEventListener('keydown', (e) => {
      if (!question.hidden) {
        // Enter presses the button that has the keyboard.
        if (e.key === 'Escape') {
          e.preventDefault();
          question.back();
        }
        e.stopPropagation();
        return;
      }
      if (keys(e)) {
        e.stopPropagation();
        return;
      }
      if (e.key === 'Escape') {
        e.preventDefault();
        e.stopPropagation();
        if (mayClose()) close();
      } else if (e.key === 'Enter' && primary && ((e.target.tagName !== 'TEXTAREA' && !e.target.isContentEditable) || primaryMod(e))) {
        e.preventDefault();
        e.stopPropagation();
        primary.action();
      } else if (primaryMod(e) && e.key.toLowerCase() === 's' && primary) {
        e.preventDefault();
        primary.action();
      }
      e.stopPropagation();
    });
    const focusTarget = initialFocus || box.querySelector('input, textarea, select, .btn.primary');
    if (focusTarget) setTimeout(() => focusTarget.focus(), 0);
    return { close, hint, ask };
  }

  function confirmDialog({ title, message, confirm, danger, onConfirm }) {
    let dlg;
    dlg = openDialog({
      title,
      body: el('p', 'muted', message),
      buttons: [
        { label: t('Cancel'), action: () => dlg.close() },
        { label: confirm, primary: true, danger, action: async () => { dlg.close(); await onConfirm(); } },
      ],
    });
  }

  async function editClipDialog() {
    const clip = currentClip();
    if (!clip) return;
    if (clip.kind !== 'text') {
      toast(t('Only text clips can be edited'), 'error');
      return;
    }
    const { text, html } = await call('clip_to_edit', { id: clip.id });
    editorDialog(clip, text, html);
  }

  function editorDialog(clip, text = '', html = null) {
    const title = clip ? t('Edit Clip') : t('New Clip');
    let dlg;
    let saving = false;
    const save = async (toClipboard = false) => {
      if (saving) return;
      saving = true;
      const { text: plain, html: formatted } = editor.value();
      try {
        let id = clip && clip.id;
        // Saving what has not been changed could only lose something.
        if (!clip) id = await invoke('new_clip', { text: plain, html: formatted, group_id: inGroup() ? S.scope.id : null });
        else if (editor.changed() && formatted != null) await invoke('update_clip_rich', { id, html: formatted });
        else if (editor.changed()) await invoke('update_clip_text', { id, text: plain });
        if (toClipboard) await invoke('copy_clips', { ids: [id], plain_text: false });
        dlg.close();
      } catch (e) {
        toast(String(e), 'error');
      }
      saving = false;
    };
    const editor = D.editor({
      text,
      html,
      label: title,
      wrap: S.settings.edit_word_wrap !== false,
      onWrap: (on) => saveSettings({ edit_word_wrap: on }),
      onClipboard: () => save(true),
    });
    // Ditto asks too, before it throws away what was written.
    const mayClose = () => {
      if (!editor.changed()) return true;
      const name = (clip ? clip.description : editor.value().text).trim().split('\n')[0].slice(0, 15);
      dlg.ask(`${t('Do you want to save changes to')} '${name}'`, [
        { label: t('Yes'), primary: true, action: () => save() },
        { label: t('No'), action: () => dlg.close() },
        { label: t('Cancel'), action: () => {} },
      ]);
      return false;
    };
    // The window stays while there is something in the editor, and comes back with it.
    const editing = (on) => {
      S.editor = on ? editor : null;
      Promise.resolve(invoke('set_editing', { on })).catch(() => {});
    };
    dlg = openDialog({
      title,
      body: editor.node,
      full: true,
      buttons: [
        { label: t('Cancel'), action: () => { if (mayClose()) dlg.close(); } },
        { label: t('Save'), primary: true, action: () => save() },
      ],
      initialFocus: editor,
      keys: editor.keydown,
      mayClose,
      onClose: () => editing(false),
    });
    editing(true);
    dlg.hint.textContent = t('{key} saves - Esc cancels', { key: `${isMac ? '⌘' : 'Ctrl+'}Enter` });
  }

  function field(label, input) {
    const wrap = el('label', 'field');
    wrap.append(label, input);
    return wrap;
  }

  async function propertiesDialog() {
    const clip = currentClip();
    if (!clip) return;
    const d = await call('clip_details', { id: clip.id });
    const s = d.summary;
    const body = el('div');
    body.style.display = 'flex';
    body.style.flexDirection = 'column';
    body.style.gap = '8px';

    const title = el('input');
    title.type = 'text';
    title.value = s.description;
    const quick = el('input');
    quick.type = 'text';
    quick.value = s.quick_paste_text || '';
    quick.placeholder = t('Search with /q <text> to find this clip');
    let hotkey = s.hotkey || '';
    const hotkeyBox = D.hotkeyInput(hotkey, (v) => { hotkey = v; }, { label: t('Global hot key (pastes this clip from any app)') });
    const never = el('input');
    never.type = 'checkbox';
    never.checked = s.never_auto_delete;
    const neverLabel = el('label', 'check');
    neverLabel.append(never, t('Never auto delete'));
    const group = el('select');
    group.append(new Option(t('(none)'), ''));
    for (const { group: g, depth } of groupTree()) group.append(new Option(`${'  '.repeat(depth)}${g.name}`, String(g.id)));
    group.value = s.group_id != null ? String(s.group_id) : '';

    const meta = el('div', 'meta');
    const metaRows = [
      [t('Added'), D.formatDate(s.created_at)],
      [t('Last used'), D.formatDate(s.last_used_at)],
      [t('Copied in'), s.source_app || '-'],
      [t('Formats'), d.formats.map((f) => `${f.name} (${D.formatBytes(f.size)})`).join(', ')],
    ];
    for (const [k, v] of metaRows) meta.append(el('span', null, k), el('span', null, v));

    const hotkeyWrap = el('label', 'field');
    hotkeyWrap.append(t('Global hot key (pastes this clip from any app)'), hotkeyBox);
    body.append(field(t('Item title'), title), field(t('Quick paste text'), quick), hotkeyWrap, neverLabel, field(t('Group'), group), meta);

    let dlg;
    const save = async () => {
      try {
        const problems = await invoke('update_clip_properties', {
          id: clip.id,
          properties: { description: title.value, quick_paste_text: quick.value || null, never_auto_delete: never.checked, hotkey: hotkey || null },
        });
        const newGroup = group.value === '' ? null : Number(group.value);
        if (newGroup !== (s.group_id == null ? null : s.group_id)) {
          await invoke('move_to_group', { ids: [clip.id], group_id: newGroup });
        }
        dlg.close();
        problems.forEach((p) => toast(p, 'error'));
      } catch (e) {
        toast(String(e), 'error');
      }
    };
    dlg = openDialog({
      title: t('Clip Properties'),
      body,
      buttons: [
        { label: t('Cancel'), action: () => dlg.close() },
        { label: t('Save'), primary: true, action: save },
      ],
      initialFocus: title,
    });
  }

  function newGroupDialog(clipIds) {
    const name = el('input');
    name.type = 'text';
    name.placeholder = t('Group name');
    const parent = el('select');
    parent.append(new Option(t('(top level)'), ''));
    for (const { group: g, depth } of groupTree()) parent.append(new Option(`${'  '.repeat(depth)}${g.name}`, String(g.id)));
    if (inGroup()) parent.value = String(S.scope.id);
    const body = el('div');
    body.style.display = 'flex';
    body.style.flexDirection = 'column';
    body.style.gap = '8px';
    body.append(field(t('Name'), name), field(t('Inside'), parent));
    if (clipIds.length) body.append(el('p', 'muted', t('{count} selected clip(s) will be moved into the new group.', { count: clipIds.length })));
    let dlg;
    dlg = openDialog({
      title: clipIds.length ? t('New Group Selection') : t('New Group'),
      body,
      buttons: [
        { label: t('Cancel'), action: () => dlg.close() },
        {
          label: t('Create'),
          primary: true,
          action: async () => {
            if (!name.value.trim()) {
              name.focus();
              return;
            }
            try {
              const id = await invoke('create_group', { name: name.value, parent_id: parent.value ? Number(parent.value) : null, clip_ids: clipIds });
              dlg.close();
              toast(t('Created group {name}', { name: name.value.trim() }));
              // Ditto opens the group that a selection has been put into.
              if (clipIds.length) await setScope({ kind: 'group', id });
            } catch (e) {
              toast(String(e), 'error');
            }
          },
        },
      ],
      initialFocus: name,
    });
  }

  function renameGroupDialog(id = inGroup() ? S.scope.id : null) {
    if (id == null) return;
    const name = el('input');
    name.type = 'text';
    name.value = groupName(id) || '';
    let dlg;
    dlg = openDialog({
      title: t('Rename Group'),
      body: field(t('Name'), name),
      buttons: [
        { label: t('Cancel'), action: () => dlg.close() },
        { label: t('Rename'), primary: true, action: async () => { await call('rename_group', { id, name: name.value }); dlg.close(); } },
      ],
      initialFocus: name,
    });
  }

  function deleteGroupDialog(id = inGroup() ? S.scope.id : null) {
    if (id == null) return;
    const keep = el('input');
    keep.type = 'radio';
    keep.name = 'del';
    keep.checked = true;
    const drop = el('input');
    drop.type = 'radio';
    drop.name = 'del';
    const a = el('label', 'check');
    a.append(keep, t('Keep its clips (they go back to All clips)'));
    const b = el('label', 'check');
    b.append(drop, t('Delete its clips too'));
    const body = el('div');
    body.append(el('p', 'muted', t('Its sub-groups go to the top level.')), a, b);
    let dlg;
    dlg = openDialog({
      title: t('Delete group “{name}”?', { name: groupName(id) }),
      body,
      buttons: [
        { label: t('Cancel'), action: () => dlg.close() },
        {
          label: t('Delete Group'),
          primary: true,
          danger: true,
          action: async () => {
            await call('delete_group', { id, delete_clips: drop.checked });
            dlg.close();
            if (inGroup() && S.scope.id === id) await setScope({ kind: 'main' });
          },
        },
      ],
    });
  }

  // ---- commands -----------------------------------------------------------------------------

  /** Where each of these clips goes, one after the other (Ditto goes through the selected ones too). */
  async function eachClip(ids, cmd, op, scope = S.scope) {
    for (const [i, id] of ids.entries()) await call(cmd, { id, op: typeof op === 'function' ? op(i) : op, scope });
  }

  /** The same property of every selected clip that does not have it yet. */
  async function eachProperty(name, value) {
    for (const clip of selectedClips().filter((c) => c[name] !== value)) await quickProperty(clip, { [name]: value });
  }

  /** Whether there is text in the search box that has not been searched for (without "Find as you type"). */
  const unsearched = () => !S.settings.find_as_you_type && searchEl.value !== S.query;

  // What the commands of shortcuts.js do (Ditto: CQPasteWnd::DoAction), by their id. One that
  // answers false could not be carried out: the key then is what it would be without it.
  const COMMANDS = {
    options: () => invoke('open_settings'),
    go_to_search: () => { searchEl.focus(); searchEl.select(); },
    select_all: selectAll,
    copy_selection: () => copyPicked() || copySelection(false),
    copy_selection_plain_text: () => copyPicked() || copySelection(true),
    save_to_file: () => currentClip() && saveToFile(currentClip()),
    export_clips: () => D.importExport && selectedIds().length > 0 && D.importExport.exportClips(selectedIds()),
    import_clips: () => D.importExport && D.importExport.importClips(),
    all_clips: () => setScope({ kind: 'main' }),
    remove_from_group: () => selectedClips().some((c) => c.group_id != null) && call('move_to_group', { ids: selectedIds(), group_id: null }),
    rename_group: () => renameGroupDialog(),
    delete_group: () => deleteGroupDialog(),
    never_auto_delete: () => eachProperty('never_auto_delete', true),
    auto_delete: () => eachProperty('never_auto_delete', false),
    remove_hot_key: () => eachProperty('hotkey', null),
    remove_quick_paste: () => eachProperty('quick_paste_text', null),
    search_description: () => toggleScope('description'),
    search_full_text: () => toggleScope('full_text'),
    search_quick_paste: () => toggleScope('quick_paste'),
    contains_text_search: () => setMode('contains'),
    regular_expression_search: () => setMode('regex'),
    wildcard_search: () => setMode('wildcard'),
    show_thumbnails: toggleThumbnails,
    import_ditto_database: () => importDitto(),
    exit: () => invoke('quit'),
    view_full_description: togglePreview,
    next_full_description: () => stepPreview(1),
    previous_full_description: () => stepPreview(-1),
    show_context_menu: () => openContextMenuAtCursor(),
    show_system_context_menu: () => openMenuBelow('menu-button', systemMenuItems()),
    new_group: () => newGroupDialog([]),
    new_group_selection: () => newGroupDialog(selectedIds()),
    close_window: closeSomething,
    force_close_window: hide,
    view_groups: () => openMenu(groupMenuItems(), 8, 34),
    new_clip: () => editorDialog(null),
    edit_clip: () => editClipDialog(),
    cancel_filter: clearSearch,
    toggle_show_persistent: () => toggleKeepOpen(),
    paste_selected: () => paste(),
    // As with Enter alone, a search that has not been carried out yet goes first.
    paste_selected_plain_text: (e) => (e && e.key === 'Enter' && unsearched() ? applySearch() : paste({ plain: true })),
    delete_selected: () => deleteSelection(),
    clip_properties: () => propertiesDialog(),
    move_clip_to_group: () => S.items.length > 0 && openMenuAtCursor(moveToGroupItems()),
    compare_selected_clips: () => D.compare && D.compare.selected(selectedClips()),
    select_left_side_compare: () => D.compare && D.compare.selectLeft(selectedClips()),
    select_right_side_and_compare: () => D.compare && D.compare.selectRight(selectedClips()),
    export_to_qr_code: () => D.qr && currentClip() && D.qr.view(selectedClips()[0] || currentClip(), openDialog),
    save_current_clipboard: saveCurrentClipboard,
    move_clip_up: () => eachClip(selectedIds(), 'move_clip', 'up'),
    move_clip_down: () => eachClip(selectedIds().reverse(), 'move_clip', 'down'),
    move_clip_top: () => eachClip(selectedIds(), 'move_clip', 'top'),
    move_clip_last: () => eachClip(selectedIds(), 'move_clip', 'last'),
    make_top_sticky: () => eachClip(selectedIds().reverse(), 'set_sticky', 'top'),
    make_last_sticky: () => eachClip(selectedIds().reverse(), 'set_sticky', 'last'),
    replace_top_sticky_clip: () => eachClip(selectedIds().reverse(), 'set_sticky', (i) => (i ? 'top' : 'replace_top')),
    remove_sticky: () => eachClip(selectedIds().reverse(), 'set_sticky', 'remove'),
    show_first_ten_text: toggleNumbers,
    show_clip_was_pasted: togglePasted,
    prompt_send_to_friend: () => D.friends && D.friends.promptToSend(friendsContext()),
    toggle_clipboard_connection: toggleCapture,
    move_selection_up: () => moveCursor(S.cursor - 1),
    move_selection_down: () => moveCursor(S.cursor + 1),
    toggle_search_method: () => cycleMode(),
    paste_dont_move_clip: () => paste({ keepOrder: true }),
    refresh_list: () => reload(),
    paste_multi_image_horizontal: () => pasteImages('horizontal'),
    paste_multi_image_vertical: () => pasteImages('vertical'),
  };

  function pasteImages(combine) {
    if (selectedClips().some((c) => c.kind === 'image')) paste({ combine });
  }

  /** Text selected in the preview is copied as it is. Whether there was any. */
  const copyPicked = () => !!pickedText() && document.execCommand('copy');

  /** The description of the next clip (Ditto: of the next selected one, if several are). Only while one is shown. */
  function stepPreview(by) {
    if (!S.preview.open) return false;
    const chosen = S.items.map((c, i) => (S.selected.has(c.id) ? i : -1)).filter((i) => i >= 0);
    if (chosen.length < 2) {
      moveCursor(S.cursor + by);
      return true;
    }
    const at = chosen.indexOf(S.cursor);
    S.cursor = chosen[(Math.max(at, 0) + by + chosen.length) % chosen.length];
    updateSelection();
    scrollToCursor();
    refreshPreview();
    return true;
  }

  /** Esc: the preview is closed, or the search cleared, or the window hidden. */
  function closeSomething() {
    if (S.preview.open) closePreview();
    else if (searchEl.value) clearSearch();
    else hide();
  }

  /** Carry a command out. Whether there was anything to do. `e` is the key that was pressed, if one was. */
  function carryOut(id, e) {
    const command = S.commands.get(id);
    if (!command) return false;
    let done;
    if (command.transform) done = paste({ transform: command.transform });
    else if (command.script) done = paste({ script: command.script });
    else if (command.position !== undefined) done = pastePosition(command.position, !!command.plain);
    else if (command.friend !== undefined) done = D.friends && D.friends.sendToFriend(command.friend, friendsContext());
    else if (COMMANDS[id]) done = COMMANDS[id](e);
    // What went wrong has been said already (call).
    if (done && typeof done.catch === 'function') done.catch(() => {});
    return done !== false;
  }

  /** The shortcut a menu shows beside a command. */
  const menuKeys = (id) => (S.commands.has(id) ? K.menuKeys(S.settings, S.commands.get(id)) : '');

  // ---- keyboard -----------------------------------------------------------------------------

  const matcher = K.createMatcher();
  let secondKeyTimer = null;

  /** The commands and their keys, as the settings have them. */
  function loadShortcuts() {
    noSecondKey();
    S.commands = new Map(K.commands(S.settings).map((command) => [command.id, command]));
    matcher.load(S.settings);
    applyTitles();
  }

  /** The wait for the second key of a shortcut is over. */
  function noSecondKey() {
    clearTimeout(secondKeyTimer);
    matcher.cancel();
  }

  /** A key that can be assigned (Ditto: CAccels::OnMsg). Whether it was one and did something. */
  function shortcutKey(e) {
    const press = K.pressOf(e);
    if (!press) return false;
    if (!matcher.waiting) {
      // In the search box some shortcuts are for the text in it.
      const editing = K.editing(press);
      const inSearch = document.activeElement === searchEl;
      if (editing === 'copy' && pickedText()) return document.execCommand('copy');
      if (editing === 'erase' && searchEl.value) return false;
      if (editing === 'select' && inSearch && searchEl.value) return false;
      if (editing === 'copy' && inSearch && searchEl.selectionStart !== searchEl.selectionEnd) return false;
    }
    const found = matcher.press(press, e.repeat);
    if (!found) return false;
    if (found.wait) {
      clearTimeout(secondKeyTimer);
      secondKeyTimer = setTimeout(() => {
        const id = matcher.expire();
        if (id && dialogLayer.hidden) carryOut(id);
      }, found.wait);
      // Somebody who has given himself time sees what is waited for.
      if (found.wait >= 1000) toast(`${K.display(press)} - …`);
      return true;
    }
    if (!found.run) return true;
    if (!found.late) return carryOut(found.run, e);
    carryOut(found.run);
    return true;
  }

  /** The keys that always do the same (shortcuts.js lists them, FIXED). Whether it was one of them. */
  function fixedKey(e) {
    const mod = primaryMod(e);
    const extend = e.shiftKey;
    switch (e.key) {
      case 'ArrowDown': moveCursor(S.cursor + 1, { extend }); return true;
      case 'ArrowUp': moveCursor(S.cursor - 1, { extend }); return true;
      case 'PageDown': moveCursor(S.cursor + pageSize(), { extend }); return true;
      case 'PageUp': moveCursor(S.cursor - pageSize(), { extend }); return true;
      case 'Home':
      case 'End':
        // In a text these two are for the caret.
        if (!mod && searchEl.value) return false;
        moveCursor(e.key === 'Home' ? 0 : S.items.length - 1, { extend });
        return true;
      case 'Enter':
        // With Shift or Alt it belongs to other commands.
        if (e.shiftKey || e.altKey) return false;
        if (unsearched()) applySearch();
        else paste();
        return true;
      case 'Escape': closeSomething(); return true;
      case 'Delete':
        // At the end of the text there is nothing to delete in it.
        if (e.shiftKey || searchEl.selectionStart !== searchEl.value.length) return false;
        deleteSelection();
        return true;
      case 'ContextMenu': openContextMenuAtCursor(); return true;
      default: return false;
    }
  }

  function onKeyDown(e) {
    // ⌘+ / ⌘− change the interface size anywhere, also while a dialog is open.
    const zoomStep = S.info && S.info.zoom_supported ? D.zoomKey(e) : 0;
    if (zoomStep) {
      e.preventDefault();
      setZoom(D.nextZoom(S.settings.ui_zoom || 100, zoomStep)).catch(() => {});
      return;
    }
    if (!dialogLayer.hidden) return;
    if (shortcutKey(e) || fixedKey(e) || K.BROWSER_KEYS.has(K.pressOf(e))) {
      e.preventDefault();
      return;
    }
    // Typing anywhere goes to the search box (find as you type).
    if (e.key && e.key.length === 1 && !primaryMod(e) && !e.altKey && document.activeElement !== searchEl) searchEl.focus();
  }

  /** Where a menu about the selected clip opens: just below it. */
  function placeAtCursor() {
    const row = rowAt(S.cursor);
    if (!row) return [30, 60];
    const r = row.getBoundingClientRect();
    return [r.left + 30, Math.min(r.bottom, window.innerHeight - 40)];
  }

  function openContextMenuAtCursor() {
    openContextMenu(...placeAtCursor());
  }

  function openMenuAtCursor(items) {
    openMenu(items, ...placeAtCursor());
  }

  function openMenuBelow(id, items) {
    const r = $(id).getBoundingClientRect();
    openMenu(items, r.left, r.bottom + 2);
  }

  // ---- events -------------------------------------------------------------------------------

  function rowIndexFromEvent(e) {
    const row = e.target.closest('.clip');
    return row ? Number(row.dataset.index) : -1;
  }

  function bindEvents() {
    document.addEventListener('keydown', onKeyDown);
    window.addEventListener('blur', noSecondKey);

    searchEl.addEventListener('input', () => {
      if (!S.settings.find_as_you_type) return;
      clearTimeout(searchTimer);
      searchTimer = setTimeout(applySearch, 70);
    });

    listEl.addEventListener('mousedown', (e) => {
      // Keep keyboard focus in the search box.
      if (e.button === 0 || e.button === 2) e.preventDefault();
    });
    listEl.addEventListener('click', (e) => {
      const i = rowIndexFromEvent(e);
      if (i < 0) return;
      if (e.shiftKey) moveCursor(i, { extend: true });
      else if (primaryMod(e)) moveCursor(i, { toggle: true });
      else moveCursor(i);
      searchEl.focus();
    });
    listEl.addEventListener('dblclick', (e) => {
      const i = rowIndexFromEvent(e);
      if (i < 0) return;
      moveCursor(i);
      paste({ plain: e.shiftKey });
    });
    listEl.addEventListener('contextmenu', (e) => {
      e.preventDefault();
      const i = rowIndexFromEvent(e);
      if (i >= 0 && !S.selected.has(S.items[i].id)) moveCursor(i);
      openContextMenu(e.clientX, e.clientY);
    });
    listEl.addEventListener('scroll', () => {
      if (listEl.scrollTop + listEl.clientHeight > listEl.scrollHeight - 300) loadMore();
    });
    document.addEventListener('contextmenu', (e) => {
      if (!e.target.closest('input, textarea, .rich-edit, .preview-body')) e.preventDefault();
    });
    // Text copied out of the preview: say so, and follow it into the history.
    document.addEventListener('copy', () => {
      if (!pickedText()) return;
      toast(t('Copied to the clipboard'));
      S.follow = { until: Date.now() + 3000, id: null };
    });

    $('group-button').addEventListener('click', () => openMenuBelow('group-button', groupMenuItems()));
    $('menu-button').addEventListener('click', () => openMenuBelow('menu-button', systemMenuItems()));
    $('pin-button').addEventListener('click', toggleKeepOpen);
    $('mode-button').addEventListener('click', cycleMode);
    $('preview-close').addEventListener('click', closePreview);

    listen('popup-shown', (e) => onShown(e.payload || {}));
    listen('popup-hotkey-again', () => moveCursor(S.cursor + 1));
    // The hotkey's modifiers, held since it opened the window, were let go of: what it moved to is pasted.
    listen('popup-keys-released', () => { if (dialogLayer.hidden) paste(); });
    // A copy buffer's Copy hot key, pressed in this window: the selected clip goes into that buffer.
    listen('copy-buffer-put', (e) => { if (dialogLayer.hidden && D.copyBuffers) D.copyBuffers.putSelected(e.payload, selectedIds()); });
    listen('clips-changed', () => {
      S.formatted.clear();
      scheduleReload();
    });
    listen('clip-captured', (e) => {
      if (S.follow && S.follow.id == null && Date.now() <= S.follow.until && typeof e.payload === 'number') S.follow.id = e.payload;
    });
    listen('groups-changed', async () => {
      await loadGroups();
      updateHeader();
    });
    listen('settings-changed', async (e) => {
      S.settings = e.payload;
      D.applyAppearance(S.settings);
      loadShortcuts();
      // Another language: the listener below draws everything again.
      await D.setLanguage(S.settings.language);
      updateHeader();
      updateModeButton();
      renderList();
    });
    listen('hotkeys-changed', (e) => {
      if (!S.info) return;
      S.info.hotkey_problems = e.payload || [];
      updateBanner();
    });
    listen('capture-changed', (e) => {
      S.capturePaused = !!e.payload;
      updateHeader();
    });
  }

  async function onShown(payload) {
    S.targetApp = payload.target_app || null;
    S.follow = null;
    noSecondKey();
    if (dialogClose && !S.editor) dialogClose();
    if (S.preview.open) closePreview();
    searchEl.value = '';
    S.query = '';
    try {
      S.info = await invoke('app_info');
      S.capturePaused = S.info.capture_paused;
    } catch (e) {
      /* keep the previous info */
    }
    updateHeader();
    updateBanner();
    await reload({ resetCursor: true });
    (S.editor || searchEl).focus();
  }

  /** What the buttons say under the mouse: the words, and the keys that do the same. */
  function applyTitles() {
    const title = (button, id, text, options) => { $(button).title = K.titleWithKeys(S.settings, S.commands.get(id), text, options); };
    title('group-button', 'view_groups', t('Groups'));
    title('pin-button', 'toggle_show_persistent', t('Keep this window open (Ctrl+Space)'), { named: true });
    title('menu-button', 'show_system_context_menu', t('Menu'));
    title('mode-button', 'toggle_search_method', t('Search mode (click to change)'));
    title('preview-close', 'view_full_description', t('Close (F3 or Esc)'), { named: true, more: ['Esc'] });
  }

  /** Everything that is on screen, drawn again in the language just chosen. */
  function retranslate() {
    if (!S.info) return; // still starting: init draws everything
    applyTitles();
    updateHeader();
    updateModeButton();
    updateBanner();
    renderList();
    if (S.preview.open) {
      S.preview.drawn = null;
      refreshPreview();
    }
  }

  async function init() {
    $('group-button').querySelector('.chevron').append(icon('chevron'));
    $('pin-button').append(icon('pin'));
    $('menu-button').append(icon('dots'));
    document.querySelector('.search-icon').append(icon('search'));
    $('preview-close').append(icon('close'));

    S.settings = await invoke('get_settings');
    D.applyAppearance(S.settings);
    await D.setLanguage(S.settings.language);
    loadShortcuts();
    D.i18n.onChange(retranslate);
    [S.transforms, S.info] = await Promise.all([invoke('text_transforms'), invoke('app_info')]);
    S.capturePaused = S.info.capture_paused;
    await loadGroups();
    updateHeader();
    updateModeButton();
    updateBanner();
    bindEvents();
    await reload({ resetCursor: true });
    searchEl.focus();
  }

  init().catch((e) => {
    document.body.textContent = t('Ditto-RS could not start its window: {error}', { error: e });
  });
})();
