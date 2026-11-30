// Compare window: two clips line by line, with what differs marked. The comparing is done by
// the app (ditto_core::diff); this draws its result. Not in Ditto, which hands the two clips to
// an external diff program.
'use strict';

(function () {
  const D = window.Ditto;
  const { invoke, listen, isMac, el, t, tn } = D;
  const { mark } = D.i18n;
  const $ = (id) => document.getElementById(id);
  const root = $('compare');
  const scroller = $('diff');
  const rowsEl = $('rows');

  /** Lines that are the same in both clips and stay in view before and after a difference. */
  const CONTEXT = 3;
  /** Of two clips with no difference in their lines, this many lines are shown to begin with. */
  const HEAD = 200;
  /** Lines drawn at a time, so that a comparison of many thousands of lines opens at once. */
  const BATCH = 1500;
  /** How many lines a long fold shows at each of its ends when it is opened. */
  const FOLD_STEP = 500;
  /**
   * Of a stretch of a line longer than about twice this many characters, only the beginning and
   * the end are drawn: a line of a million characters would take the window seconds to lay out.
   */
  const KEEP = 400;

  const S = {
    settings: null,
    info: null,
    loads: 0,
    // What was drawn last, kept to draw it again when the language changes.
    view: null,
    // What is to be drawn, in order: differences, lines that are the same, folds. See plan().
    items: [],
    at: 0,
    // The differences drawn so far (elements), the one "Next" and "Previous" are at, and how many there are.
    changes: [],
    current: -1,
    total: 0,
  };

  // ---- wording --------------------------------------------------------------------------

  const count = (n) => D.i18n.number(n);
  const lines = (n) => tn('{count} line', '{count} lines', n, { count: count(n) });
  // Translated where they are shown.
  const ENDINGS = { lf: mark('Unix line endings (LF)'), crlf: mark('Windows line endings (CRLF)'), cr: mark('old Mac line endings (CR)'), mixed: mark('mixed line endings') };

  /** Whether the two texts differ in nothing but the line break at their end. */
  function onlyTheEndDiffers(d) {
    const [l, r] = [d.left, d.right];
    return l.ends_with_line_break !== r.ends_with_line_break && (l.line_endings === r.line_endings || l.line_endings === 'none' || r.line_endings === 'none');
  }

  /** "12 lines changed, 3 added, 1 removed", or what the clips have in common. */
  function summaryText(d) {
    const s = d.summary;
    if (d.identical) return t('The clips are identical');
    if (!s.differences) {
      if (d.left.truncated || d.right.truncated) return t('No differences in the part that was compared');
      return onlyTheEndDiffers(d) ? t('The clips differ only in the line break at the end') : t('The clips differ only in their line endings');
    }
    // The first part names the lines ("12 lines changed"), the others only count ("3 added").
    // Each is a text of its own, so that a translation can word it as a whole.
    const kinds = [
      [s.changed, mark('{count} line changed'), mark('{count} lines changed'), mark('{count} changed')],
      [s.added, mark('{count} line added'), mark('{count} lines added'), mark('{count} added')],
      [s.removed, mark('{count} line removed'), mark('{count} lines removed'), mark('{count} removed')],
    ];
    const parts = [];
    for (const [n, one, other, later] of kinds) {
      if (n) parts.push(parts.length ? tn(later, later, n, { count: count(n) }) : tn(one, other, n, { count: count(n) }));
    }
    return parts.join(', ');
  }

  /** What the reader should know besides: [kind, text] with kind 'warn' or 'info'. */
  function noteTexts(d) {
    const notes = [];
    if (d.approximate) {
      notes.push(['warn', t('These clips are too long or too different to compare in full detail, so this comparison is approximate: some lines or words that are the same may be shown as changed.')]);
    }
    const cut = [d.left.truncated && 'left', d.right.truncated && 'right'].filter(Boolean);
    if (cut.length === 2) notes.push(['warn', t('Both clips are too long to compare in full: only the beginning of each is compared.')]);
    else if (cut.length) {
      notes.push(['warn', cut[0] === 'left'
        ? t('The left clip is too long to compare in full: only its beginning is compared.')
        : t('The right clip is too long to compare in full: only its beginning is compared.')]);
    }
    if (d.identical) return notes;
    if (d.summary.differences && d.only_whitespace) notes.push(['info', t('The clips differ only in white space: spaces, tabs or line breaks.')]);
    const [l, r] = [d.left, d.right];
    if (l.line_endings !== r.line_endings && ENDINGS[l.line_endings] && ENDINGS[r.line_endings]) {
      notes.push(['info', t('The line endings differ: {left} on the left, {right} on the right. They are not marked in the lines.', { left: t(ENDINGS[l.line_endings]), right: t(ENDINGS[r.line_endings]) })]);
    }
    if (!cut.length && l.ends_with_line_break !== r.ends_with_line_break) {
      notes.push(['info', l.ends_with_line_break
        ? t('The left clip ends with a line break, the right clip does not.')
        : t('The right clip ends with a line break, the left clip does not.')]);
    }
    return notes;
  }

  // ---- drawing --------------------------------------------------------------------------

  /**
   * A stretch of a line, changed or not, as nodes. A very long one is shortened to its beginning
   * and its end, with a button between them that shows what was left out.
   */
  function stretch(text, changed) {
    const node = (part) => (changed ? el('mark', null, part) : document.createTextNode(part));
    if (text.length <= 2 * KEEP + 200) return [node(text)];
    // Not between the two halves of one character (a surrogate pair).
    const whole = (at) => (text.charCodeAt(at) >= 0xdc00 && text.charCodeAt(at) <= 0xdfff ? at + 1 : at);
    const [from, to] = [whole(KEEP), whole(text.length - KEEP)];
    const [head, tail] = [node(text.slice(0, from)), node(text.slice(to))];
    const more = el('button', 'elide', t('⋯ {count} more characters ⋯', { count: count(to - from) }));
    more.title = t('Show all of this line');
    more.addEventListener('click', () => {
      head.replaceWith(node(text));
      tail.remove();
      more.remove();
      scroller.focus({ preventScroll: true });
    });
    return [head, more, tail];
  }

  /** One side of a row. `kind`: 'both', 'removed' (only in the left clip) or 'added' (only in the right). */
  function cell(side, kind, leftNumber, rightNumber, pieces) {
    const c = el('div', `cell ${side} ${kind}`);
    // Both numbers are there; which of them shows depends on the layout (compare.css).
    c.append(el('span', 'num l', leftNumber == null ? '' : String(leftNumber)), el('span', 'num r', rightNumber == null ? '' : String(rightNumber)));
    const sign = el('span', 'sign', kind === 'removed' ? '−' : kind === 'added' ? '+' : '');
    sign.setAttribute('aria-hidden', 'true');
    c.append(sign);
    if (kind !== 'both') c.append(el('span', 'sr', `${kind === 'removed' ? t('Only in the left clip:') : t('Only in the right clip:')} `));
    const text = el('span', 'text');
    for (const [part, changed] of pieces) text.append(...stretch(part, changed));
    c.append(text);
    return c;
  }

  /** The side of a row on which there is no line. */
  function gap(side) {
    const c = el('div', `cell ${side} empty`);
    c.setAttribute('aria-hidden', 'true');
    return c;
  }

  function sameRows(block, from, to) {
    const frag = document.createDocumentFragment();
    for (let i = from; i < to; i++) {
      const pieces = block.lines[i] ? [[block.lines[i], false]] : [];
      const row = el('div', 'row');
      row.append(cell('left', 'both', block.left + i, block.right + i, pieces), cell('right', 'both', block.left + i, block.right + i, pieces));
      frag.append(row);
    }
    return frag;
  }

  /** Rows `item.done` to `upto` of a difference. */
  function changeRows(item, upto) {
    const frag = document.createDocumentFragment();
    for (; item.done < upto; item.done++) {
      const { left, right } = item.rows[item.done];
      const row = el('div', 'row');
      row.append(left ? cell('left', 'removed', item.left++, null, left) : gap('left'), right ? cell('right', 'added', null, item.right++, right) : gap('right'));
      frag.append(row);
    }
    return frag;
  }

  /** A button that stands for lines `from` to `to` of a block of lines that are the same. */
  function fold(block, from, to) {
    const button = el('button', 'fold');
    const dots = el('span', null, '⋯ ');
    dots.setAttribute('aria-hidden', 'true');
    button.append(dots, tn('Show {count} unchanged line', 'Show {count} unchanged lines', to - from, { count: count(to - from) }));
    button.addEventListener('click', () => {
      // A long fold opens at both ends and stays folded in the middle.
      const frag = document.createDocumentFragment();
      let rest = null;
      if (to - from > 2 * FOLD_STEP) {
        rest = fold(block, from + FOLD_STEP, to - FOLD_STEP);
        frag.append(sameRows(block, from, from + FOLD_STEP), rest, sameRows(block, to - FOLD_STEP, to));
      } else {
        frag.append(sameRows(block, from, to));
      }
      button.replaceWith(frag);
      (rest || scroller).focus({ preventScroll: true });
    });
    return button;
  }

  /**
   * What to draw for the blocks of a comparison: every difference, and of the lines that are
   * the same only those next to a difference. The rest is folded away behind a button.
   */
  function plan(blocks) {
    const items = [];
    const anyChange = blocks.some((b) => b.kind === 'change');
    blocks.forEach((block, index) => {
      if (block.kind === 'change') {
        items.push({ type: 'change', rows: block.rows, done: 0, left: block.left, right: block.right, el: null });
        return;
      }
      const n = block.lines.length;
      const group = { el: null };
      const top = !anyChange ? HEAD : index === 0 ? 0 : CONTEXT;
      const bottom = !anyChange || index === blocks.length - 1 ? 0 : CONTEXT;
      // Folding away a line or two would save nothing.
      if (n - top - bottom < 4) {
        items.push({ type: 'same', block, from: 0, to: n, group });
        return;
      }
      if (top) items.push({ type: 'same', block, from: 0, to: top, group });
      items.push({ type: 'fold', block, from: top, to: n - bottom, group });
      if (bottom) items.push({ type: 'same', block, from: n - bottom, to: n, group });
    });
    return items;
  }

  /** Draw the next lines, BATCH of them at most. */
  function drawMore() {
    const old = rowsEl.querySelector('.more');
    if (old) old.remove();
    let room = BATCH;
    while (S.at < S.items.length && room > 0) {
      const item = S.items[S.at];
      if (item.type === 'change') {
        if (!item.el) {
          item.el = el('div', 'change');
          S.changes.push(item.el);
          rowsEl.append(item.el);
        }
        const upto = Math.min(item.rows.length, item.done + room);
        room -= upto - item.done;
        item.el.append(changeRows(item, upto));
        if (item.done < item.rows.length) break;
      } else {
        if (!item.group.el) {
          item.group.el = el('div', 'same');
          rowsEl.append(item.group.el);
        }
        if (item.type === 'fold') {
          item.group.el.append(fold(item.block, item.from, item.to));
        } else {
          item.group.el.append(sameRows(item.block, item.from, item.to));
          room -= item.to - item.from;
        }
      }
      S.at++;
    }
    const left = S.items.slice(S.at).reduce((n, item) => n + (item.type === 'change' ? item.rows.length - item.done : item.type === 'same' ? item.to - item.from : 0), 0);
    if (S.at < S.items.length) {
      const more = el('button', 'more', tn('Show more ({count} line to go)', 'Show more ({count} lines to go)', left, { count: count(left) }));
      more.addEventListener('click', () => {
        const hadFocus = document.activeElement === more;
        drawMore();
        if (hadFocus) scroller.focus({ preventScroll: true });
      });
      rowsEl.append(more);
    }
  }

  function drawSides(view) {
    const box = $('sides');
    box.textContent = '';
    for (const [side, sign, label, clip, info] of [['left', '−', t('Left'), view.left, view.diff.left], ['right', '+', t('Right'), view.right, view.diff.right]]) {
      const name = String(clip.description || '').split(/\r\n?|\n/).map((line) => line.trim()).find(Boolean) || t('(blank)');
      const title = el('div', 'title');
      const signNode = el('span', 'sign', sign);
      signNode.setAttribute('aria-hidden', 'true');
      title.append(signNode, el('span', 'tag', `${label}:`), el('span', 'name', name));
      const meta = [lines(info.lines)];
      if (clip.source_app) meta.push(t('copied in {app}', { app: clip.source_app }));
      if (clip.created_at) meta.push(D.timeAgo(clip.created_at));
      const head = el('div', `side ${side}`);
      head.title = name;
      head.append(title, el('div', 'meta', meta.join(' - ')));
      box.append(head);
    }
    box.hidden = false;
  }

  function drawNotes(d) {
    const box = $('notes');
    box.textContent = '';
    for (const [kind, text] of noteTexts(d)) {
      const note = el('p', `note ${kind}`);
      note.append(el('strong', null, `${t('Note:')} `), text);
      box.append(note);
    }
    box.hidden = !box.childNodes.length;
  }

  function message(text, kind) {
    const node = $('message');
    node.textContent = text || '';
    node.className = `message${kind ? ` ${kind}` : ''}`;
    node.hidden = !text;
  }

  function draw(view) {
    S.view = view;
    const d = view.diff;
    message('');
    $('summary').textContent = summaryText(d);
    drawNotes(d);
    drawSides(view);
    rowsEl.textContent = '';
    rowsEl.style.setProperty('--digits', String(Math.max(2, String(Math.max(d.left.lines, d.right.lines)).length)));
    Object.assign(S, { items: plan(d.blocks), at: 0, changes: [], current: -1, total: d.summary.differences });
    drawMore();
    if (!d.blocks.length) message(d.left.truncated || d.right.truncated ? '' : t('Both clips are empty.'));
    $('legend').hidden = !S.total;
    scroller.scrollTop = 0;
    // Like a diff program, start at the first difference, but only if that takes no scrolling:
    // the notes and the names of the clips are to be seen first.
    if (S.total && inView(0)) select(0);
    else updatePosition();
  }

  /** Nothing can be shown: say why. */
  function fail(reason) {
    S.view = null;
    $('summary').textContent = t('These clips cannot be compared');
    for (const id of ['notes', 'sides', 'legend']) $(id).hidden = true;
    rowsEl.textContent = '';
    Object.assign(S, { items: [], at: 0, changes: [], current: -1, total: 0 });
    message(reason, 'error');
    updatePosition();
  }

  // ---- from difference to difference ------------------------------------------------------

  function updatePosition() {
    const position = S.current >= 0
      ? t('Difference {current} of {total}', { current: count(S.current + 1), total: count(S.total) })
      : tn('{count} difference', '{count} differences', S.total, { count: count(S.total) });
    $('position').textContent = S.total ? position : '';
    $('previous').disabled = S.current <= 0;
    $('next').disabled = S.current >= S.total - 1;
  }

  /** Where difference `index` is among the lines: its top, its height and the room there is to show it. */
  function place(index) {
    const block = S.changes[index];
    const sides = $('sides');
    // The names of the clips stay at the top (side by side) and cover what is under them.
    const covered = !sides.hidden && getComputedStyle(sides).position === 'sticky' ? sides.offsetHeight : 0;
    return { top: block.offsetTop - covered, height: block.offsetHeight, room: scroller.clientHeight - covered };
  }

  /** Whether all of difference `index` can be seen as the lines are scrolled now. */
  function inView(index) {
    if (!S.changes[index]) return false;
    const { top, height, room } = place(index);
    return top >= scroller.scrollTop && top + height <= scroller.scrollTop + room;
  }

  /** Bring difference `index` into view: all of it if it fits, otherwise its beginning. */
  function reveal(index) {
    if (!S.changes[index] || inView(index)) return;
    const { top, height, room } = place(index);
    // A third of the spare room above it, so the lines before it can be seen too.
    scroller.scrollTop = Math.max(0, height < room ? top - (room - height) / 3 : top - 4);
  }

  function select(index) {
    if (S.changes[S.current]) S.changes[S.current].classList.remove('current');
    S.current = index;
    if (S.changes[index]) S.changes[index].classList.add('current');
    reveal(index);
    updatePosition();
  }

  function go(step) {
    if (!S.total) return;
    const target = Math.max(0, Math.min(S.total - 1, S.current + step));
    // The difference may be further down than has been drawn so far.
    while (target >= S.changes.length && S.at < S.items.length) drawMore();
    if (target !== S.current) select(target);
    else reveal(target);
  }

  // ---- layout, keys, start ----------------------------------------------------------------

  /** Side by side while there is room for two columns of text, otherwise one column. */
  function layout() {
    const size = parseFloat(getComputedStyle(document.documentElement).getPropertyValue('--font-size')) || 13;
    const wanted = scroller.clientWidth < size * 50 ? 'single' : 'split';
    if (root.dataset.layout === wanted) return;
    root.dataset.layout = wanted;
    if (S.current >= 0) reveal(S.current);
  }

  function onKeyDown(e) {
    // ⌘+ / ⌘− change the interface size, as in the other windows.
    const zoomStep = S.info && S.info.zoom_supported && S.settings ? D.zoomKey(e) : 0;
    if (zoomStep) {
      e.preventDefault();
      invoke('set_ui_zoom', { percent: D.nextZoom(S.settings.ui_zoom || 100, zoomStep) })
        .then((settings) => { if (settings) S.settings = settings; })
        .catch(() => {});
      return;
    }
    const mod = isMac ? e.metaKey : e.ctrlKey;
    if (e.key === 'Escape' || (mod && !e.altKey && e.key.toLowerCase() === 'w')) {
      e.preventDefault();
      invoke('compare_close').catch(() => {});
      return;
    }
    // Text selected in the lines can be copied. (The app has no Edit menu to do it on a Mac.)
    if (mod && !e.altKey && e.key.toLowerCase() === 'c' && String(window.getSelection() || '')) {
      if (document.execCommand('copy')) e.preventDefault();
      return;
    }
    const plain = !e.ctrlKey && !e.metaKey && !e.altKey;
    const alt = e.altKey && !e.ctrlKey && !e.metaKey;
    let step = 0;
    if ((plain && (e.key.toLowerCase() === 'n' || (e.key === 'F8' && !e.shiftKey))) || (alt && e.key === 'ArrowDown')) step = 1;
    else if ((plain && (e.key.toLowerCase() === 'p' || e.key === 'F7' || (e.key === 'F8' && e.shiftKey))) || (alt && e.key === 'ArrowUp')) step = -1;
    if (step) {
      e.preventDefault();
      go(step);
    }
  }

  async function load() {
    const turn = ++S.loads;
    if (!rowsEl.childNodes.length) message(t('Comparing…'));
    let view;
    try {
      view = await invoke('compare_result');
    } catch (e) {
      if (turn === S.loads) fail(String(e));
      return;
    }
    // Other clips were chosen while these were being compared.
    if (turn !== S.loads) return;
    if (view && view.diff && view.left && view.right) draw(view);
    else fail(t('There is nothing to compare.'));
  }

  /** The text of the page that is not drawn by anything else. */
  function applyLanguage() {
    $('previous').title = t('Previous difference (P or F7)');
    $('next').title = t('Next difference (N or F8)');
    $('hint').textContent = t('N or F8: next difference - P or F7: previous - Esc: close');
  }

  /** Another language was chosen: everything that is on screen is drawn again. */
  function retranslate() {
    applyLanguage();
    if (S.view) draw(S.view);
    else load();
  }

  async function init() {
    $('summary').textContent = t('Comparing…');
    applyLanguage();
    $('previous').addEventListener('click', () => go(-1));
    $('next').addEventListener('click', () => go(1));
    document.addEventListener('keydown', onKeyDown);
    // An old web view (macOS 10.15) has no ResizeObserver: there the window is what is watched.
    if (window.ResizeObserver) new ResizeObserver(layout).observe(scroller);
    else window.addEventListener('resize', layout);
    // The app tells when other clips are to be compared, and when the options change.
    Promise.all([
      listen('compare-changed', load),
      listen('settings-changed', async (e) => {
        if (!e.payload) return;
        S.settings = e.payload;
        D.applyAppearance(S.settings);
        // Another language: retranslate() draws the window again.
        await D.setLanguage(S.settings.language);
        layout();
      }),
    ]).catch(() => {});
    try {
      S.settings = await invoke('get_settings');
      if (S.settings) {
        D.applyAppearance(S.settings);
        await D.setLanguage(S.settings.language);
      }
      S.info = await invoke('app_info');
    } catch (e) {
      /* the look, the language and the interface size keys are extras */
    }
    $('summary').textContent = t('Comparing…');
    applyLanguage();
    D.i18n.onChange(retranslate);
    layout();
    await load();
    scroller.focus({ preventScroll: true });
  }

  init().catch((e) => fail(String(e)));
})();
