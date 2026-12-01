// "Delete Clip Data" (Ditto: CDeleteClipData): every format of every clip in one list, the largest
// first, which can be searched, sorted, looked at, saved and deleted from. The history's part is
// done by the app (clip_data.rs).
'use strict';

(function () {
  const D = window.Ditto;
  const { invoke, listen, isMac, el, toast, t, formatBytes, formatDate } = D;
  const { mark } = D.i18n;

  // ---- the list, as far as it is no page ------------------------------------------------------

  // The columns of Ditto's list, with what they are sorted by.
  const COLUMNS = [
    { id: 'id', name: mark('ID'), of: (item) => item.id },
    { id: 'title', name: mark('Title'), of: (item) => item.title },
    { id: 'quick', name: mark('Quick Paste Text'), of: (item) => item.quick },
    { id: 'created', name: mark('Created'), of: (item) => item.created },
    { id: 'used', name: mark('Last Used'), of: (item) => item.used },
    { id: 'format', name: mark('Format'), of: (item) => item.format },
    { id: 'size', name: mark('Data Size'), of: (item) => item.size },
  ];

  /** What `clip_data_items` answers, as one object for each item. */
  function unpack({ clips, formats, items }) {
    return items.map(([clip, format, size]) => {
      const [id, title, quick, created, used] = clips[clip];
      return { id, title, quick: quick || '', created, used, format: formats[format], size };
    });
  }

  /** Times are compared by the second, as they are typed. */
  const seconds = (ms) => Math.floor(ms / 1000);
  const within = (ms, range) => seconds(ms) >= seconds(range.from) && seconds(ms) <= seconds(range.to);

  /**
   * Whether an item is listed (Ditto: MatchesFilter). What is not searched for is null. A clip
   * without a title is never left out for its title, as in Ditto.
   */
  function matches(item, { title = null, format = null, created = null, used = null }) {
    if (title && item.title && !item.title.toLowerCase().includes(title.toLowerCase())) return false;
    if (created && !within(item.created, created)) return false;
    if (used && !within(item.used, used)) return false;
    return !format || item.format === format;
  }

  /** The items in the order of a column. Those that are the same in it stay as they were. */
  function sorted(items, column, descending) {
    const { of } = COLUMNS.find((c) => c.id === column);
    const compare = (a, b) => (of(a) < of(b) ? -1 : of(a) > of(b) ? 1 : 0);
    return [...items].sort(descending ? (a, b) => compare(b, a) : compare);
  }

  /** A moment as an input of the type datetime-local writes it. */
  function forInput(ms) {
    const d = new Date(ms);
    const two = (n) => String(n).padStart(2, '0');
    return `${String(d.getFullYear()).padStart(4, '0')}-${two(d.getMonth() + 1)}-${two(d.getDate())}T${two(d.getHours())}:${two(d.getMinutes())}:${two(d.getSeconds())}`;
  }

  /** The moment such an input says, or null. Where it is a plain text field, a space will do, and the day alone. */
  function fromInput(text) {
    const found = /^(\d{4})-(\d\d)-(\d\d)(?:[T ](\d\d):(\d\d)(?::(\d\d))?(?:\.\d+)?)?$/.exec(String(text).trim());
    if (!found) return null;
    const [year, month, day, hour = 0, minute = 0, second = 0] = found.slice(1).map((n) => (n === undefined ? undefined : Number(n)));
    const date = new Date(year, month - 1, day, hour, minute, second);
    // The 31st of February is no day, and neither is the 0th of January.
    return date.getMonth() === month - 1 && date.getDate() === day && date.getMinutes() === minute ? date.getTime() : null;
  }

  /** The items in the steps they are deleted in: from the last row to the first, as Ditto does. */
  function steps(rows, size) {
    const out = [];
    const backwards = [...rows].reverse();
    for (let i = 0; i < backwards.length; i += size) out.push(backwards.slice(i, i + size));
    return out;
  }

  /** Which rows are drawn of a list that is scrolled to `top`: from, and up to but without. */
  function drawnRows(top, height, rowHeight, count) {
    const from = Math.max(0, Math.floor(top / rowHeight) - 8);
    return [Math.min(from, count), Math.min(count, Math.ceil((top + height) / rowHeight) + 8)];
  }

  /** The formats that can be saved as a file (Ditto: SaveClipDataItemToFile). */
  const SAVED = ['png', 'text', 'rtf'];

  D.clipData = { COLUMNS, unpack, matches, sorted, forInput, fromInput, steps, drawnRows, SAVED };

  // ---- the window -----------------------------------------------------------------------------

  const $ = (id) => document.getElementById(id);
  if (!$('clip-data')) return;

  /** How many items are deleted at once. Between two steps it can be stopped. */
  const STEP = 100;
  const itemsEl = $('items');
  const rowsEl = $('rows');

  const S = {
    /** Everything, in the order of the column that was sorted by last. */
    all: [],
    /** What is listed of it. */
    rows: [],
    selected: new Set(),
    caret: -1,
    anchor: -1,
    // Ditto turns the direction round with every click, whichever column it is on.
    descending: true,
    column: '',
    loading: true,
    deleting: false,
    stop: false,
    rowHeight: 24,
    drawn: '',
    shown: 0,
  };

  const primaryMod = (e) => (isMac ? e.metaKey : e.ctrlKey);
  const asking = () => !$('layer').hidden;
  const selectedRows = () => S.rows.filter((item) => S.selected.has(item));
  /** Ditto's "first selected item". */
  const firstSelected = () => S.rows.findIndex((item) => S.selected.has(item));

  async function call(command, args) {
    try {
      return await invoke(command, args);
    } catch (e) {
      toast(String(e), 'error');
      throw e;
    }
  }

  // ---- drawing ----------------------------------------------------------------------------------

  function drawHead() {
    $('head').replaceChildren(...COLUMNS.map((column) => {
      const button = el('button');
      button.append(el('span', null, t(column.name)));
      button.setAttribute('role', 'columnheader');
      button.tabIndex = -1;
      if (S.column === column.id) {
        // The direction has been turned round since.
        button.append(' ', el('span', 'arrow', S.descending ? '▲' : '▼'));
        button.setAttribute('aria-sort', S.descending ? 'ascending' : 'descending');
      }
      button.addEventListener('click', () => sortBy(column.id));
      return button;
    }));
  }

  function rowOf(item, index) {
    const row = el('div', 'row');
    row.id = `row-${index}`;
    row.dataset.index = String(index);
    row.setAttribute('role', 'row');
    row.setAttribute('aria-rowindex', String(index + 1));
    row.style.top = `${index * S.rowHeight}px`;
    const cells = [String(item.id), item.title.split('\n').join(' ').trim() || t('(blank)'), item.quick, formatDate(item.created), formatDate(item.used), item.format, formatBytes(item.size)];
    cells.forEach((text, i) => {
      const cell = el('span', i === 0 || i === 6 ? 'num' : null, text);
      cell.setAttribute('role', 'gridcell');
      row.append(cell);
    });
    if (item.title) row.title = item.title.length > 300 ? `${item.title.slice(0, 300)}…` : item.title;
    return row;
  }

  /** The rows that are in view. `again` draws them also if they are the same as before. */
  function drawRows(again = false) {
    const [from, to] = drawnRows(itemsEl.scrollTop, itemsEl.clientHeight || 400, S.rowHeight, S.rows.length);
    if (again || S.drawn !== `${from}-${to}`) {
      S.drawn = `${from}-${to}`;
      rowsEl.style.height = `${S.rows.length * S.rowHeight}px`;
      rowsEl.replaceChildren(...S.rows.slice(from, to).map((item, i) => rowOf(item, from + i)));
    }
    for (const row of rowsEl.children) {
      const index = Number(row.dataset.index);
      const selected = S.selected.has(S.rows[index]);
      row.classList.toggle('selected', selected);
      row.classList.toggle('caret', index === S.caret);
      row.setAttribute('aria-selected', selected ? 'true' : 'false');
    }
    itemsEl.setAttribute('aria-rowcount', String(S.rows.length));
    if (S.caret >= from && S.caret < to) itemsEl.setAttribute('aria-activedescendant', `row-${S.caret}`);
    else itemsEl.removeAttribute('aria-activedescendant');
  }

  function drawFigures() {
    const rows = selectedRows();
    $('selected-size').textContent = formatBytes(rows.reduce((sum, item) => sum + item.size, 0));
    $('selected-count').textContent = D.i18n.number(rows.length);
    $('delete').disabled = !rows.length;
  }

  function draw() {
    drawHead();
    drawRows(true);
    drawFigures();
    $('message').textContent = S.loading ? t('Loading…') : S.rows.length ? '' : t('There is no clip data to list');
  }

  const drawDatabaseSize = (bytes) => { $('database-size').textContent = formatBytes(bytes); };

  // ---- selecting ----------------------------------------------------------------------------------

  function scrollTo(index) {
    const head = $('head').offsetHeight || 0;
    const top = index * S.rowHeight;
    const room = (itemsEl.clientHeight || 400) - head;
    if (top < itemsEl.scrollTop) itemsEl.scrollTop = top;
    else if (top + S.rowHeight > itemsEl.scrollTop + room) itemsEl.scrollTop = top + S.rowHeight - room;
  }

  /** Select a row, or with Shift those up to it, with Ctrl or ⌘ it as well. */
  function select(to, { extend = false, toggle = false, keep = false } = {}) {
    if (!S.rows.length) return;
    const index = Math.max(0, Math.min(S.rows.length - 1, to));
    const item = S.rows[index];
    if (extend) {
      if (S.anchor < 0) S.anchor = Math.max(S.caret, 0);
      const [a, b] = [Math.min(S.anchor, index), Math.max(S.anchor, index)];
      S.selected = new Set(S.rows.slice(a, b + 1));
    } else if (toggle) {
      if (!S.selected.delete(item)) S.selected.add(item);
      S.anchor = index;
    } else if (!keep) {
      S.selected = new Set([item]);
      S.anchor = index;
    }
    S.caret = index;
    scrollTo(index);
    drawRows();
    drawFigures();
    // What is shown in full follows.
    if (!$('description').hidden && S.selected.has(item)) showDescription(index);
  }

  function selectAll() {
    S.selected = new Set(S.rows);
    drawRows();
    drawFigures();
  }

  // ---- searching and sorting --------------------------------------------------------------------------

  /** A range of time out of two inputs, or null where nothing is to be searched for. */
  function range(id) {
    if (!$(`by-${id}`).checked) return null;
    const [from, to] = ['from', 'to'].map((end) => {
      const input = $(`${id}-${end}`);
      const ms = fromInput(input.value);
      input.classList.toggle('invalid', ms === null);
      return ms;
    });
    // What cannot be read leaves that end open.
    return { from: from === null ? -8.64e15 : from, to: to === null ? 8.64e15 : to };
  }

  /** List what is searched for (Ditto: FilterItems). What stays in the list stays selected. */
  function filter() {
    hideDescription();
    const wanted = {
      title: $('by-title').checked ? $('title').value : null,
      format: $('by-format').checked ? $('format').value : null,
      created: range('created'),
      used: range('used'),
    };
    const caret = S.rows[S.caret];
    S.rows = S.all.filter((item) => matches(item, wanted));
    const listed = new Set(S.rows);
    S.selected = new Set([...S.selected].filter((item) => listed.has(item)));
    S.caret = S.rows.indexOf(caret);
    S.anchor = S.caret;
    draw();
  }

  function sortBy(column) {
    if (S.deleting) return;
    S.all = sorted(S.all, column, S.descending);
    const listed = new Set(S.rows);
    const caret = S.rows[S.caret];
    S.rows = S.all.filter((item) => listed.has(item));
    S.caret = S.rows.indexOf(caret);
    S.anchor = S.caret;
    S.column = column;
    S.descending = !S.descending;
    draw();
  }

  /** The formats there are, the one that was chosen still chosen. */
  function fillFormats() {
    const chosen = $('format').value;
    const formats = [...new Set(S.all.map((item) => item.format))].sort((a, b) => a.localeCompare(b));
    $('format').replaceChildren(...formats.map((name) => new Option(name, name)));
    if (formats.includes(chosen)) $('format').value = chosen;
  }

  async function load() {
    try {
      const found = await call('clip_data_items');
      S.all = unpack(found);
      S.rows = S.all;
      // Which history that is: in another one the same numbers are other clips.
      S.database = found.database;
      drawDatabaseSize(found.db_bytes);
      fillFormats();
    } catch (e) {
      /* it has been said */
    }
    S.loading = false;
    draw();
  }

  // ---- questions ------------------------------------------------------------------------------------------

  /** Show a box over the window. `buttons` are { label, primary, danger, action }; Esc presses the one that is not primary. */
  function box(title, content, buttons) {
    const node = el('div', 'box');
    node.setAttribute('role', 'alertdialog');
    node.setAttribute('aria-modal', 'true');
    node.setAttribute('aria-label', title || content[0].textContent);
    if (title) node.append(el('h2', null, title));
    node.append(...content);
    const actions = el('div', 'actions');
    const made = buttons.map((b) => {
      const button = el('button', `btn${b.primary ? ' primary' : ''}${b.danger ? ' danger' : ''}`, b.label);
      button.addEventListener('click', () => b.action());
      actions.append(button);
      return button;
    });
    node.append(actions);
    const away = buttons.find((b) => !b.primary);
    node.addEventListener('keydown', (e) => {
      if (e.key === 'Escape' && away) {
        e.preventDefault();
        away.action();
      }
      e.stopPropagation();
    });
    $('layer').replaceChildren(node);
    $('layer').hidden = false;
    (made[buttons.findIndex((b) => b.primary)] || made[0]).focus();
  }

  function closeBox() {
    $('layer').hidden = true;
    $('layer').replaceChildren();
    itemsEl.focus();
  }

  /** Ask, with OK and Cancel as Ditto does. */
  function ask(message, { danger = false } = {}) {
    return new Promise((answer) => {
      const done = (yes) => { closeBox(); answer(yes); };
      box('', [el('p', null, message)], [
        { label: t('Cancel'), action: () => done(false) },
        { label: t('OK'), primary: true, danger, action: () => done(true) },
      ]);
    });
  }

  // ---- deleting -------------------------------------------------------------------------------------------

  /** Delete what is selected (Ditto: ApplyDelete). It can be stopped: what is gone by then is gone. */
  async function remove() {
    const rows = selectedRows();
    if (!rows.length || S.deleting) return;
    const first = firstSelected();
    const { database } = S;
    if (!(await ask(t('Delete selected items? This cannot be undone!'), { danger: true }))) return;
    S.deleting = true;
    S.stop = false;
    hideDescription();
    itemsEl.classList.add('off');
    const bar = el('progress');
    bar.max = rows.length;
    bar.value = 0;
    const words = el('p', null, t('Deleting selected items'));
    words.setAttribute('role', 'status');
    box(t('Deleting clip items'), [words, bar], [{ label: t('Cancel'), action: () => { S.stop = true; } }]);
    const gone = new Set();
    try {
      for (const step of steps(rows, STEP)) {
        if (S.stop) break;
        const [, bytes] = await invoke('clip_data_delete', { items: step.map((item) => [item.id, item.format]), database });
        for (const item of step) gone.add(item);
        bar.value = gone.size;
        drawDatabaseSize(bytes);
      }
    } catch (e) {
      toast(String(e), 'error');
    }
    S.deleting = false;
    itemsEl.classList.remove('off');
    S.all = S.all.filter((item) => !gone.has(item));
    S.selected = new Set();
    fillFormats();
    filter();
    closeBox();
    // The row that is now where the first one was, as in Ditto.
    select(first);
  }

  async function compact() {
    if (S.deleting || !(await ask(t('Warning this can take quite a long time and require up to double the hard drive space as your current database size, Continue?')))) return;
    $('compact').disabled = true;
    try {
      drawDatabaseSize(await call('clip_data_compact'));
    } catch (e) {
      /* it has been said */
    }
    $('compact').disabled = false;
  }

  /** "Close", and while something is being deleted, the end of that (Ditto: OnBnClickedClose). */
  function close() {
    if (S.deleting) S.stop = true;
    else invoke('clip_data_close').catch(() => {});
  }

  // ---- one item ---------------------------------------------------------------------------------------------

  /** Ditto's line about a clip: when it was added and what is special about it. */
  function aboutClip(summary) {
    const parts = [`${t('Added')}: ${formatDate(summary.created_at)}`, `${t('Last used')}: ${formatDate(summary.last_used_at)}`];
    if (summary.never_auto_delete) parts.push(t('Never auto delete'));
    if (summary.quick_paste_text) parts.push(`${t('Quick paste text')}: ${summary.quick_paste_text}`);
    if (summary.hotkey) parts.push(`${t('Hot key')}: ${D.prettyAccelerator(summary.hotkey)}`);
    if (summary.sticky) parts.push(t('Sticky'));
    return parts.join(' | ');
  }

  async function showDescription(index = firstSelected()) {
    const item = S.rows[index];
    if (!item) return;
    S.shown += 1;
    const asked = S.shown;
    let found;
    try {
      found = await call('clip_data_item', { id: item.id, format: item.format });
    } catch (e) {
      return;
    }
    if (asked !== S.shown) return; // another row by now
    if (!found) {
      toast(t('This clip data is no longer in the history.'), 'error');
      return;
    }
    $('description-about').textContent = aboutClip(found.summary);
    const body = $('description-body');
    if (found.image) {
      const image = el('img');
      image.src = found.image;
      image.alt = found.summary.description;
      body.replaceChildren(image);
    } else if (found.html) {
      const frame = el('iframe');
      frame.setAttribute('sandbox', '');
      // Turned round in the dark theme, as in viewer.js.
      const { theme } = document.documentElement.dataset;
      const dark = theme === 'dark' || (theme === 'system' && !!window.matchMedia && window.matchMedia('(prefers-color-scheme: dark)').matches);
      const pictures = dark ? 'html{background:#e0e1e6}img,video,picture{filter:invert(1) hue-rotate(180deg)}picture img{filter:none}' : '';
      frame.srcdoc = `<!doctype html><meta charset="utf-8"><style>body{font-family:system-ui,sans-serif;font-size:13px;margin:10px;color:#111}img{max-width:100%}${pictures}</style>${found.html}`;
      body.replaceChildren(frame);
    } else {
      body.replaceChildren(el('pre', null, found.text + (found.text_truncated ? '\n…' : '')));
    }
    body.scrollTop = 0;
    $('description').hidden = false;
  }

  function hideDescription() {
    S.shown += 1;
    if ($('description').hidden) return;
    const inside = $('description').contains(document.activeElement);
    $('description').hidden = true;
    $('description-body').replaceChildren();
    if (inside) itemsEl.focus();
  }

  /** The next or the last item in full (Ditto: N and P). */
  function step(by) {
    const index = firstSelected();
    if (index < 0 || index + by < 0 || index + by >= S.rows.length) return;
    const open = !$('description').hidden;
    select(index + by);
    if (!open) showDescription(index + by);
  }

  async function save() {
    const item = S.rows[firstSelected()];
    if (!item || !SAVED.includes(item.format)) return;
    const path = await call('clip_data_save', { id: item.id, format: item.format }).catch(() => null);
    if (path) toast(t('Saved to {path}', { path }));
  }

  function properties() {
    const item = S.rows[firstSelected()];
    if (item) call('clip_data_properties', { id: item.id }).catch(() => {});
  }

  // The menu of the list is one of the system's, as in the quick-paste window.
  let shownMenu = null;
  async function openMenu(x, y) {
    const item = S.rows[firstSelected()];
    const { Menu } = window.__TAURI__.menu;
    const { LogicalPosition } = window.__TAURI__.dpi;
    const escaped = (text) => text.replace(/&/g, '&&');
    try {
      const menu = await Menu.new({
        items: [
          { text: escaped(t('View Full Description')), accelerator: 'F3', enabled: !!item, action: () => showDescription() },
          { text: escaped(t('Save To File…')), enabled: !!item && SAVED.includes(item.format), action: () => save() },
          { text: escaped(t('Properties…')), accelerator: 'Alt+Enter', enabled: !!item, action: () => properties() },
        ],
      });
      if (shownMenu) shownMenu.close().catch(() => {});
      shownMenu = menu;
      const zoom = S.zoom || 1;
      await menu.popup(new LogicalPosition(x * zoom, y * zoom));
    } catch (e) {
      toast(t("Couldn't open the menu: {error}", { error: e }), 'error');
    }
  }

  // ---- keys and the mouse --------------------------------------------------------------------------------------

  /** The keys of the list. Whether it was one of them. */
  function listKey(e) {
    const mod = primaryMod(e);
    const page = Math.max(1, Math.floor((itemsEl.clientHeight || 400) / S.rowHeight) - 2);
    const move = { ArrowDown: S.caret + 1, ArrowUp: S.caret - 1, PageDown: S.caret + page, PageUp: S.caret - page, Home: 0, End: S.rows.length - 1 }[e.key];
    if (move !== undefined) {
      select(move, { extend: e.shiftKey, keep: mod && !e.shiftKey });
      return true;
    }
    if (e.key === 'Delete' || (isMac && mod && e.key === 'Backspace')) remove();
    else if (e.key === ' ' && S.caret >= 0) select(S.caret, { toggle: mod, extend: e.shiftKey });
    else if (mod && e.key.toLowerCase() === 'a') selectAll();
    else if (e.key.toLowerCase() === 'n' && !mod && !e.altKey) step(1);
    else if (e.key.toLowerCase() === 'p' && !mod && !e.altKey) step(-1);
    else return false;
    return true;
  }

  function onKeyDown(e) {
    const zoom = S.canZoom ? D.zoomKey(e) : 0;
    if (zoom) {
      e.preventDefault();
      invoke('set_ui_zoom', { percent: D.nextZoom(S.percent || 100, zoom) }).catch(() => {});
      return;
    }
    if (asking()) return;
    let done = true;
    // Enter searches wherever the keyboard is, and with Alt it shows the clip's properties.
    if (e.key === 'Enter' && e.altKey) properties();
    else if (e.key === 'Enter') filter();
    // Esc only ever closes the description.
    else if (e.key === 'Escape') hideDescription();
    else if (e.key === 'F3') showDescription();
    else if (document.activeElement === itemsEl) done = listKey(e);
    else done = false;
    if (done) e.preventDefault();
  }

  const rowIndexOf = (e) => {
    const row = e.target.closest('.row');
    return row ? Number(row.dataset.index) : -1;
  };

  /** A search that can be turned on and off: while it is off its fields are, too. */
  function bindFilter(id, ...fields) {
    $(`by-${id}`).addEventListener('change', () => {
      for (const field of fields) $(field).disabled = !$(`by-${id}`).checked;
      if ($(`by-${id}`).checked) $(fields[0]).focus();
    });
  }

  function bindEvents() {
    document.addEventListener('keydown', onKeyDown);
    bindFilter('title', 'title');
    bindFilter('format', 'format');
    bindFilter('created', 'created-from', 'created-to');
    bindFilter('used', 'used-from', 'used-to');
    $('search').addEventListener('click', filter);
    $('delete').addEventListener('click', remove);
    $('close').addEventListener('click', close);
    $('compact').addEventListener('click', compact);
    $('description-close').addEventListener('click', hideDescription);
    itemsEl.addEventListener('scroll', () => drawRows());
    window.addEventListener('resize', () => drawRows());
    itemsEl.addEventListener('mousedown', (e) => {
      const index = rowIndexOf(e);
      if (index < 0) return;
      // With the right button the selection stays, if it was pressed on it.
      if (e.button === 0) select(index, { extend: e.shiftKey, toggle: primaryMod(e) && !e.shiftKey });
      else if (e.button === 2 && !S.selected.has(S.rows[index])) select(index);
    });
    itemsEl.addEventListener('contextmenu', (e) => {
      e.preventDefault();
      openMenu(e.clientX, e.clientY);
    });
    document.addEventListener('contextmenu', (e) => {
      if (!e.target.closest('input, .description-body')) e.preventDefault();
    });
    listen('database-changed', async () => {
      S.stop = true;
      hideDescription();
      [S.all, S.rows, S.selected] = [[], [], new Set()];
      await load();
    });
    listen('settings-changed', async (e) => {
      if (!e.payload) return;
      applySettings(e.payload);
      await D.setLanguage(e.payload.language);
    });
  }

  function applySettings(settings) {
    D.applyAppearance(settings);
    S.percent = settings.ui_zoom;
    S.zoom = S.canZoom ? (settings.ui_zoom || 100) / 100 : 1;
  }

  async function init() {
    const now = forInput(Date.now());
    for (const id of ['created-from', 'created-to', 'used-from', 'used-to']) $(id).value = now;
    $('description-close').textContent = '✕';
    $('description-close').setAttribute('aria-label', t('Close'));
    bindEvents();
    draw();
    D.i18n.onChange(() => {
      $('description-close').setAttribute('aria-label', t('Close'));
      draw();
    });
    try {
      S.canZoom = (await invoke('app_info')).zoom_supported;
      const settings = await invoke('get_settings');
      applySettings(settings);
      await D.setLanguage(settings.language);
    } catch (e) {
      /* the look and the language are extras */
    }
    itemsEl.focus();
    await load();
  }

  init().catch(() => {});
})();
