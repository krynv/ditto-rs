// The tooltip of a clip in the list (Ditto: CQPasteWnd::OnGetToolTipText puts its text together, and
// CQListCtrl turns the list's tooltip on and says how long it stays). It is an element of this page,
// not a title: a title cannot be told how long to stay. Screen readers have the same facts as each
// row's description. popup.js only calls in here and works without it.
'use strict';

(function () {
  const D = window.Ditto;
  const { invoke, listen, el, t } = D;

  // Ditto's (Options.cpp): ToolTipTimeout, MaxToolTipLines, MaxToolTipCharacters.
  const DEFAULTS = { tooltip_timeout_ms: -1, tooltip_lines: 30, tooltip_chars: 1000 };
  // A tooltip of Windows that is not told otherwise waits for as long as a double click may take
  // (500 ms) with the pointer still on a row, a fifth of that from one row to the next while one is
  // shown. With -1 Ditto gives it no display time of its own (QListCtrl::OnToolTipText sets one only
  // above 0), and then it stays until the pointer or a key sends it away: on Windows it was still
  // there after a minute, whatever the "5 seconds" of Ditto's label say.
  const INITIAL_MS = 500;
  const RESHOW_MS = 100;
  // Windows shows it below the pointer, by about the pointer's height.
  const BELOW = 20;
  // What it keeps from the edges of the window.
  const EDGE = 2;
  // So many dates are kept before they are all forgotten.
  const MOST_DATES = 10000;

  /** The options of it in the settings, with Ditto's defaults for those an older program does not have. */
  const optionsOf = (settings) => ({ ...DEFAULTS, ...((settings && settings.advanced) || {}) });

  /**
   * The lines of a clip's text that its tooltip shows. Ditto leaves the empty ones out. It counts
   * from 0 and stops after the line that went past the option: two more lines than it says.
   */
  function linesOf(text, most) {
    const lines = String(text || '').split(/[\r\n]+/).filter((line) => line !== '');
    return lines.slice(0, Math.max(1, most + 2));
  }

  /** The first `count` characters of a text, without half of a character at the end. */
  function cut(text, count) {
    if (count <= 0) return '';
    const kept = text.slice(0, count);
    const last = kept.charCodeAt(kept.length - 1);
    return last >= 0xd800 && last <= 0xdbff ? kept.slice(0, -1) : kept;
  }

  /** As it is drawn: Windows draws a tab as two spaces and breaks a line at \r\n, \r and \n. */
  const drawn = (text) => text.replace(/\r\n|\r/g, '\n').replace(/\t/g, '  ');

  /**
   * The tooltip of a row, as Ditto puts it together. `row` holds its text and what is written under
   * it: id, added, used, neverAutoDelete, quickPaste, hotkey, sticky and path (the names of the
   * groups it is in, from the top). `limits` are the two options and the characters a description
   * keeps. Back come the text and the facts as they are drawn (the facts start with the empty lines
   * between the two) and the whole as Ditto has it.
   */
  function compose(row, { lines, chars, descChars }) {
    let text = linesOf(row.text, lines).map((line) => `${line}\r\n`).join('');
    let data = `\r\n${t('Database ID')}: ${row.id}`;
    if (row.added != null) data += `\r\n${t('Added')}: ${row.added}`;
    if (row.used != null) data += `\r\n${t('Last Used')}: ${row.used}`;
    if (row.neverAutoDelete) data += `\r\n${t('Never Auto Delete')}`;
    if (row.quickPaste) data += `\n${t('Quick Paste')} = ${row.quickPaste}`;
    if (row.hotkey) data += `\r\n${row.hotkey}`;
    if (row.sticky) data += `\r\n - ${row.sticky}`;
    if (row.path) data += `\r\n${t('Group Path')}: \\${row.path.map((name) => `\\${name}`).join('')}`;
    // What it may show is as long as a description keeps (or as the option says, if that is less)
    // and 200 more for the facts: the text is cut to what the facts leave of it.
    text = cut(text, Math.min(chars, descChars) + 200 - data.length);
    const whole = `${text}\r\n\r\n${data}`;
    const shown = drawn(text);
    const lead = shown.endsWith('\n') ? shown.slice(0, -1) : shown;
    const all = drawn(whole);
    return { text: lead, facts: lead ? all.slice(lead.length + 1) : all, whole };
  }

  /** The facts, as one line for a screen reader. */
  const spoken = (facts) => facts.split('\n').map((line) => line.trim().replace(/^- /, '')).filter(Boolean).join(', ');

  /**
   * The list's tooltips. `ctx` is what is used of popup.js: its state `S`, the list `listEl`, the row
   * an event is on (`rowIndexOf`), how a clip's hot key is shown (`shownHotkey`) and the hot keys of
   * groups (`X`, hotkey_extras.js, if it is there).
   */
  function attach(ctx) {
    const { S, listEl } = ctx;
    const box = el('div', 'clip-tooltip');
    box.setAttribute('aria-hidden', 'true');
    box.hidden = true;
    const textEl = el('div', 'tip-text');
    const factsEl = el('div', 'tip-facts');
    box.append(textEl, factsEl);
    document.body.append(box);

    // The dates as the system writes them, by the moment: the page cannot ask the system itself.
    const dates = new Map();
    // The row under the pointer and where the pointer is.
    let hover = -1;
    let pointer = { x: 0, y: 0 };
    let screen = null;
    // The row whose tooltip is shown and its clip or group.
    let shownIndex = -1;
    let shownItem = null;
    // The tooltip of the row under the pointer has been and gone or was called off: it comes again
    // on another row (as Windows' does).
    let spent = false;
    // The pointer has come from a row whose tooltip was shown: the next one comes quickly.
    let quick = false;
    let showTimer = null;
    let popTimer = null;

    const options = () => optionsOf(S.settings);
    // Ditto has none with 0 or with any other time but -1 (its default) or more than 0.
    const enabled = () => { const time = options().tooltip_timeout_ms; return time === -1 || time > 0; };
    /** How long it stays, or null for as long as nothing sends it away. */
    const showFor = () => { const time = options().tooltip_timeout_ms; return time > 0 ? time : null; };
    const limits = () => ({ lines: options().tooltip_lines, chars: options().tooltip_chars, descChars: S.settings.description_chars || 500 });
    const timesOf = (item) => (item.group ? [] : [item.created_at, item.last_used_at]);

    /** The names of a group and of those it is in, from the top. */
    function pathOf(id) {
      const names = [];
      for (let at = id, depth = 0; at != null && depth < 100; depth++) {
        const group = S.groups.find((g) => g.id === at);
        if (!group) break;
        names.unshift(group.name);
        at = group.parent_id;
      }
      return names.length ? names : null;
    }

    /** What the tooltip of a row says. A group that a search found has no dates here. */
    function rowOf(item) {
      if (item.group) {
        const { group } = item;
        return { text: group.name, id: group.id, hotkey: ctx.X ? ctx.X.shownKeyOfGroup(group.id) : '', path: pathOf(group.parent_id) };
      }
      // Whether it is sticky where the window is (Ditto: theApp.m_GroupID).
      const inGroup = S.scope.kind === 'group';
      const sticky = inGroup ? item.group_sticky && t('Sticky In Group') : item.sticky && t('Sticky');
      return {
        text: item.description, id: item.id, added: dates.get(item.created_at), used: dates.get(item.last_used_at),
        neverAutoDelete: item.never_auto_delete, quickPaste: item.quick_paste_text,
        hotkey: item.hotkey ? ctx.shownHotkey(item) : '', sticky: sticky || '', path: pathOf(item.group_id),
      };
    }

    /** Have the system write these moments, those it has not written yet. */
    async function learn(times) {
      const wanted = [...new Set(times.filter((ms) => !dates.has(ms)))];
      if (!wanted.length) return;
      let answer = null;
      try {
        answer = await invoke('format_dates', { times: wanted });
      } catch (e) {
        answer = null;
      }
      if (dates.size + wanted.length > MOST_DATES) dates.clear();
      // A program that cannot say has them written the page's way.
      const ok = Array.isArray(answer) && answer.length === wanted.length;
      wanted.forEach((ms, i) => dates.set(ms, ok ? String(answer[i]) : D.formatDate(ms)));
    }

    // ---- what screen readers are told -------------------------------------------------------

    // The facts of each row, in a hidden box that the row points to: a description given to the row
    // itself is not read by every system's web view.
    const spokenBox = el('div', 'clip-facts');
    spokenBox.hidden = true;
    document.body.append(spokenBox);
    const spokenRows = [];
    let waiting = [];

    function describeNow(row, item, index) {
      if (!spokenRows[index]) {
        spokenRows[index] = el('span');
        spokenRows[index].id = `clip-facts-${index}`;
        spokenBox.append(spokenRows[index]);
      }
      spokenRows[index].textContent = spoken(compose(rowOf(item), limits()).facts);
      row.setAttribute('aria-describedby', spokenRows[index].id);
    }

    async function describeWaiting() {
      const rows = waiting;
      waiting = [];
      await learn(rows.flatMap(([, item]) => timesOf(item)));
      // Those the list has drawn again meanwhile have been described already.
      for (const [row, item, index] of rows) if (row.isConnected) describeNow(row, item, index);
    }

    /** A row of the list has been drawn. */
    function describe(row, item, index) {
      // Another clip is where the shown tooltip was: it goes and comes again when the pointer moves.
      if (index === shownIndex && shownItem && (item.id !== shownItem.id || !!item.group !== !!shownItem.group)) {
        hide();
        hover = -1;
      }
      if (timesOf(item).every((ms) => dates.has(ms))) {
        describeNow(row, item, index);
        return;
      }
      if (!waiting.length) queueMicrotask(() => { describeWaiting().catch(() => {}); });
      waiting.push([row, item, index]);
    }

    // ---- showing it -------------------------------------------------------------------------

    function hide() {
      clearTimeout(showTimer);
      clearTimeout(popTimer);
      showTimer = null;
      popTimer = null;
      box.hidden = true;
      shownIndex = -1;
      shownItem = null;
    }

    /** It goes and does not come again until the pointer is on another row (Ditto: CancelToolTips). */
    function callOff() {
      hide();
      spent = true;
      quick = false;
    }

    /** The pointer is on no row any more or the rows have moved under it. */
    function lost() {
      hide();
      hover = -1;
      quick = false;
    }

    function wait(ms) {
      clearTimeout(showTimer);
      showTimer = setTimeout(() => { show().catch(() => {}); }, ms);
    }

    /** Within the window, below the pointer or else above it. */
    function place() {
      box.style.left = '0px';
      box.style.top = '0px';
      textEl.style.maxHeight = '';
      box.hidden = false;
      // A text that the window is too low for ends with the last line that fits whole.
      if (textEl.scrollHeight > textEl.clientHeight + 1 && typeof getComputedStyle === 'function') {
        const line = parseFloat(getComputedStyle(textEl).lineHeight);
        if (line > 0) textEl.style.maxHeight = `${Math.floor(textEl.clientHeight / line) * line}px`;
      }
      const width = box.offsetWidth || 0;
      const height = box.offsetHeight || 0;
      const right = (window.innerWidth || Infinity) - EDGE;
      const bottom = (window.innerHeight || Infinity) - EDGE;
      let top = pointer.y + BELOW;
      if (top + height > bottom) top = pointer.y - EDGE - height;
      if (top < EDGE) top = Math.max(EDGE, bottom - height);
      const left = Math.max(EDGE, Math.min(pointer.x, right - width));
      box.style.left = `${left}px`;
      box.style.top = `${top}px`;
    }

    async function show() {
      showTimer = null;
      const index = hover;
      const item = S.items[index];
      if (!item || spent || !enabled() || !document.hasFocus()) return;
      await learn(timesOf(item));
      if (hover !== index || spent || S.items[index] !== item) return;
      const { text, facts } = compose(rowOf(item), limits());
      textEl.textContent = text;
      textEl.hidden = !text;
      factsEl.textContent = facts;
      place();
      shownIndex = index;
      shownItem = item;
      quick = true;
      clearTimeout(popTimer);
      const time = showFor();
      if (time !== null) {
        popTimer = setTimeout(() => {
          hide();
          spent = true;
          quick = false;
        }, time);
      }
    }

    /** The pointer has moved, onto the row `index` (-1: none). */
    function moved(index) {
      if (index !== hover) {
        const fromShown = shownIndex >= 0 && quick;
        hide();
        hover = index;
        spent = false;
        quick = fromShown;
        if (index >= 0 && enabled()) wait(fromShown ? RESHOW_MS : INITIAL_MS);
        return;
      }
      // On the same row it has to rest before the first one shows.
      if (index >= 0 && !spent && shownIndex < 0 && !quick && enabled()) wait(INITIAL_MS);
    }

    listEl.addEventListener('mousemove', (e) => {
      // The page moved, not the pointer: the browser says so after scrolling.
      if (screen && e.screenX === screen.x && e.screenY === screen.y) return;
      screen = { x: e.screenX, y: e.screenY };
      pointer = { x: e.clientX, y: e.clientY };
      // While a button is held nothing is looked at (as MFC's tooltips).
      if (e.buttons) return;
      moved(ctx.rowIndexOf(e));
    });
    listEl.addEventListener('mouseleave', lost);
    listEl.addEventListener('scroll', lost);
    // A key or a button calls it off, wherever in the window (CWnd::FilterToolTipMessage).
    document.addEventListener('keydown', callOff, true);
    document.addEventListener('mousedown', callOff, true);
    window.addEventListener('blur', lost);
    listen('popup-shown', () => {
      lost();
      spent = false;
      screen = null;
    });

    return { describe };
  }

  /** Ditto's three options of it (its Advanced dialog), for the options window (settings.js). */
  function options({ draft, number }) {
    if (!draft.advanced || !('tooltip_timeout_ms' in draft.advanced)) return [];
    const time = number('advanced.tooltip_timeout_ms', t('Tooltip display time'), { min: -1, max: 32000, suffix: 'ms' });
    time.append(el('p', 'hint', t('-1 is the default and 0 turns the tooltips off.')));
    return [
      time,
      number('advanced.tooltip_lines', t('Tooltip maximum display lines'), { min: 0, max: 10000 }),
      number('advanced.tooltip_chars', t('Tooltip display characters'), { min: 0, max: 100000 }),
    ];
  }

  D.clipTooltip = { attach, compose, spoken, options };
})();
