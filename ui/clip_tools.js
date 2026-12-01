// Clips and groups in the quick-paste window, besides what popup.js does with them: the filter on
// the selected clip, the starred clips, the way back out of a group and into it again, the past
// searches, the contents of copied files, the clips that are not used and dragging clips out of the
// window (Ditto: CQPasteWnd and CSymbolEdit). popup.js only calls in here, and works without it.
'use strict';

(function () {
  const D = window.Ditto;
  const { invoke, listen, isMac, el, toast, t } = D;

  /** The format of files that are kept in the history, and what such a clip is called (ditto-core's clip_tools/file_contents.rs). */
  const FILE_CONTENTS = 'Ditto File Data';
  const FILE_CONTENTS_PREFIX = 'File Contents - ';
  /** How far the pointer moves with the button down before it is a drag. */
  const DRAG_FROM = 5;

  const CHEVRON_DOWN = '<path d="m6 9 6 6 6-6"/>';
  const ARROW_BACK = '<path d="M19 12H5"/><path d="m11 6-6 6 6 6"/>';

  function icon(paths) {
    const holder = document.createElement('span');
    holder.innerHTML = `<svg class="icon" viewBox="0 0 24 24" aria-hidden="true">${paths}</svg>`;
    return holder.firstChild;
  }

  /**
   * The lines of a clip whose files are kept in the history, for the list: the paths and what they
   * are. Null for any other clip, and for one that was given a title of its own.
   */
  function fileContents(clip) {
    if (!clip || !Array.isArray(clip.formats) || !clip.formats.includes(FILE_CONTENTS)) return null;
    const text = String(clip.description || '');
    if (!text.startsWith(FILE_CONTENTS_PREFIX)) return null;
    return { files: text.slice(FILE_CONTENTS_PREFIX.length).split('\n').filter(Boolean), from: t('File Contents') };
  }

  /** The first line of a text, as far as it fits into a menu. */
  const menuText = (text) => (text.length > 60 ? `${text.slice(0, 59)}…` : text);

  /**
   * What the window is given. `ctx` is what is used of popup.js: its state `S` and
   *   searchEl, listEl                    the search box and the list
   *   selectedIds, inGroup, rowIndexOf    what is selected, shown and under the pointer
   *   applySearch, search, setScope       fill the list again
   *   updateHeader, select, goToRow       draw the header, select rows
   *   openDialog, field, confirmDialog, openMenu, menuKeys, primaryMod
   */
  function attach(ctx) {
    const { S, searchEl, listEl } = ctx;
    const call = (command, args) => invoke(command, args).catch((e) => { toast(String(e), 'error'); throw e; });

    // ---- searching ------------------------------------------------------------------------

    /** What the search box shows of a text: it has one line. */
    const oneLine = (text) => String(text).replace(/[\r\n]/g, '');

    /** Put a text into the search box, with the caret at its end. */
    function type(text) {
      searchEl.value = text;
      searchEl.focus();
      searchEl.setSelectionRange(searchEl.value.length, searchEl.value.length);
    }

    /** The clips that are called like the selected one (Ditto: DoFilterOnSelectedClip). Searched for at once, whatever the options say. */
    function filterOnSelected() {
      const clip = S.items.find((c) => !c.group && S.selected.has(c.id));
      if (!clip) return false;
      type(clip.description);
      // The description can have several lines, which the box does not show.
      ctx.search(clip.description);
      return true;
    }

    /** From what was searched for to where the clip is among the others (Ditto: OnMenuGoToEntry). */
    async function goToEntry() {
      const clip = S.items.find((c) => !c.group && S.selected.has(c.id));
      if (!clip || !searchEl.value) return;
      // A group that is open stays so for a clip that is in it.
      const scope = ctx.inGroup() && !S.starred && clip.group_id === S.scope.id ? S.scope : { kind: 'main' };
      await open(scope);
      const at = await call('clip_position', { id: clip.id, scope });
      if (at != null) await ctx.goToRow(at);
    }

    /** Ditto's starred clips: those that are never auto deleted, whichever group they are in. */
    function toggleStarred() {
      S.starred = !S.starred;
      ctx.updateHeader();
      // What has been typed is searched for among them.
      ctx.search(searchEl.value === oneLine(S.query) ? S.query : searchEl.value);
    }

    let searches = [];
    const known = (list) => { if (Array.isArray(list)) searches = list; };
    invoke('past_searches').then(known).catch(() => {});

    /** Keep what is in the search box (Ditto: CSymbolEdit::AddToSearchHistory). */
    function remember() {
      const text = searchEl.value;
      // Nothing is told twice: the box is left many times with the same text in it.
      if (text && text.slice(0, 50) !== searches[searches.length - 1]) invoke('remember_search', { text }).then(known).catch(() => {});
    }

    /** Put a past search into the box. It is searched for as if it had been typed. */
    function repeat(text) {
      type(text);
      if (S.settings.find_as_you_type) ctx.applySearch();
    }

    function applyLastSearch() {
      if (!searches.length) return false;
      repeat(searches[searches.length - 1]);
      return true;
    }

    /** Ditto's menu of the past searches: the last one first, with the shortcut that fetches it. */
    function pastSearchItems() {
      const items = [...searches].reverse().map((text, i) => ({
        label: menuText(text),
        shortcut: i === 0 ? ctx.menuKeys('apply_last_search') : '',
        action: () => {
          repeat(text);
          call('remember_search', { text }).then(known).catch(() => {});
        },
      }));
      return [...items, '-', { label: t('Clear List'), action: () => call('forget_searches').then(() => { searches = []; }).catch(() => {}) }];
    }

    function showPastSearches() {
      if (!searches.length) return false;
      const r = searchEl.getBoundingClientRect();
      ctx.openMenu(pastSearchItems(), r.left, r.bottom);
      return true;
    }

    searchEl.addEventListener('blur', remember);

    // ---- groups ---------------------------------------------------------------------------

    /** Open a list. What was searched for in the last one is not looked for in it. */
    function open(scope) {
      searchEl.value = '';
      S.query = '';
      return ctx.setScope(scope);
    }

    /** To the group around the one that is open, or to all clips (Ditto: DoActionBackGroup, OnBackButton). */
    function backGroup() {
      if (!ctx.inGroup() || S.starred) return false;
      const group = S.groups.find((g) => g.id === S.scope.id);
      const parent = group && S.groups.find((g) => g.id === group.parent_id);
      open(parent ? { kind: 'group', id: parent.id } : { kind: 'main' });
      return true;
    }

    /** Out of a group and into it again. */
    async function toggleLastGroup() {
      const scope = await call('toggle_last_group', { scope: S.scope });
      if (scope) await open(scope);
    }

    // ---- clips ------------------------------------------------------------------------------

    /** Ditto asks whatever the options say, and so does this. */
    function deleteNonUsed() {
      ctx.confirmDialog({
        title: t('Delete All Non Used Clips'),
        message: t('Delete all clips that are not groups, in groups, marked as never auto delete, has a shortcut key or marked as sticky.\n\nThis cannot be undone.'),
        confirm: t('OK'),
        danger: true,
        onConfirm: () => call('clear_history'),
      });
    }

    const deleteClipData = () => call('clip_data_open');

    /** The files of the selected clips are read into the history. What could not be is said. */
    async function importContents() {
      const ids = ctx.selectedIds();
      if (!ids.length) return;
      const problems = await call('import_file_contents', { ids });
      if (problems && problems.length) toast(problems.join('\n'), 'error');
    }

    /** What the files of the next drags are called, for two minutes. */
    function setDragFileName() {
      const name = el('input');
      name.type = 'text';
      let dialog;
      const ok = () => {
        dialog.close();
        call('set_drag_file_name', { name: name.value }).catch(() => {});
      };
      dialog = ctx.openDialog({
        title: t('Set Drag File Name'),
        body: ctx.field(t('Name'), name),
        buttons: [{ label: t('Cancel'), action: () => dialog.close() }, { label: t('OK'), primary: true, action: ok }],
        initialFocus: name,
      });
    }

    // ---- dragging -----------------------------------------------------------------------------

    // Where the button went down, until it is up again or a drag has begun.
    let pressed = null;
    let dragging = false;
    // The click that ends a drag which the system has not taken over is none.
    let noClick = false;

    /** Drag what is selected, or first select what is under the pointer (Ditto: OnBegindrag). */
    function drag({ index, extend, add }) {
      const clip = S.items[index];
      if (!clip || clip.group) return;
      if (!S.selected.has(clip.id)) ctx.select(index, { extend, toggle: add });
      const ids = ctx.selectedIds();
      if (!ids.length) return;
      dragging = true;
      noClick = true;
      invoke('drag_clips', { ids, files_only: add, from_group: ctx.inGroup() }).catch((e) => {
        dragging = false;
        toast(String(e), 'error');
      });
    }

    listEl.addEventListener('mousedown', (e) => {
      noClick = false;
      // With Ctrl a click on a Mac is for the menu.
      const index = e.button === 0 && !(isMac && e.ctrlKey) ? ctx.rowIndexOf(e) : -1;
      pressed = index >= 0 ? { index, x: e.clientX, y: e.clientY, extend: !!e.shiftKey, add: !!ctx.primaryMod(e) } : null;
    });
    document.addEventListener('mousemove', (e) => {
      if (!pressed) return;
      if (!(e.buttons & 1)) {
        pressed = null;
        return;
      }
      if (Math.max(Math.abs(e.clientX - pressed.x), Math.abs(e.clientY - pressed.y)) < DRAG_FROM) return;
      const from = pressed;
      pressed = null;
      drag(from);
    });
    document.addEventListener('mouseup', () => { pressed = null; });
    listEl.addEventListener('click', (e) => {
      if (!noClick) return;
      noClick = false;
      e.stopPropagation();
    }, true);
    // What is dragged out of the window is not dropped in it.
    for (const type of ['dragenter', 'dragover', 'drop']) {
      document.addEventListener(type, (e) => {
        if (!dragging) return;
        e.preventDefault();
        if (e.dataTransfer) e.dataTransfer.dropEffect = 'none';
      });
    }
    const over = () => { dragging = false; pressed = null; };
    listen('clips-drag-ended', over);
    listen('popup-shown', over);

    // ---- what is drawn --------------------------------------------------------------------------

    const back = el('button', 'icon-button back-button');
    back.id = 'back-button';
    back.append(icon(ARROW_BACK));
    back.addEventListener('click', () => { backGroup(); searchEl.focus(); });
    const titlebar = document.querySelector('.titlebar');
    if (titlebar) titlebar.insertBefore(back, document.getElementById('group-button'));

    const past = el('button', 'icon-button past-searches');
    past.id = 'past-searches';
    past.setAttribute('aria-haspopup', 'menu');
    // With the keyboard it is Ctrl+Down. The Tab key goes where it always went.
    past.tabIndex = -1;
    past.append(icon(CHEVRON_DOWN));
    // The box keeps the keyboard, so that what is in it is not taken for a search that is over.
    past.addEventListener('mousedown', (e) => e.preventDefault());
    past.addEventListener('click', () => showPastSearches());
    const searchbar = document.querySelector('.searchbar');
    if (searchbar) searchbar.insertBefore(past, document.getElementById('mode-button'));

    /** The header, where a group can be left. */
    function update() {
      back.hidden = !ctx.inGroup() || S.starred;
      const words = ctx.titleWithKeys('back_group', t('Back Group'), [isMac ? '⌫' : 'Backspace']);
      back.title = words;
      back.setAttribute('aria-label', t('Back Group'));
      past.title = `${t('Past searches')} (${isMac ? '⌘' : 'Ctrl+'}↓)`;
      past.setAttribute('aria-label', t('Past searches'));
    }

    const item = (label, id, action, more = {}) => ({ label, shortcut: ctx.menuKeys(id), action, ...more });

    // At the end of "Import/Export".
    if (D.importExport) {
      D.importExport.more = () => [
        item(t('Import File Contents From CF_HDROP'), 'import_file_contents', () => importContents().catch(() => {})),
        '-',
        item(t('Set Drag File Name'), 'set_drag_file_name', setDragFileName),
      ];
    }

    return {
      update, remember,
      /** Another history is open. */
      forget() { searches = []; invoke('past_searches').then(known).catch(() => {}); },
      filterOnSelected, toggleStarred, applyLastSearch, showPastSearches,
      backGroup, toggleLastGroup, deleteNonUsed, deleteClipData, importContents, setDragFileName,
      /** After "Compare" in the clip menu. */
      clipItems: () => [
        item(t('Filter On Selected Clip'), 'filter_on_selected_clip', filterOnSelected),
        item(t('Show Starred Clips'), 'show_starred_clips', toggleStarred, { checked: !!S.starred }),
        // Without a command for a shortcut, as in Ditto.
        { label: t('Go to Entry'), disabled: !searchEl.value, action: () => goToEntry().catch(() => {}) },
      ],
      /** At the end of "Groups". */
      groupItems: () => [item(t('Toggle Last Group Toggle'), 'toggle_last_group', () => toggleLastGroup().catch(() => {}))],
      /** In "Search Options", after "Search Quick Paste". */
      searchItems: () => [item(t('Show Starred Clips'), 'show_starred_clips', toggleStarred, { checked: !!S.starred })],
      /** After "Quick Options" in the menu of the window. */
      systemItems: () => [
        item(t('Delete Clip Data'), 'delete_clip_data', () => deleteClipData().catch(() => {})),
        '-',
        item(t('Delete All Non Used Clips'), 'delete_all_non_used_clips', deleteNonUsed),
      ],
    };
  }

  D.clipTools = { attach, fileContents };
})();
