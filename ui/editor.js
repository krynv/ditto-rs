// The editor of a clip: its text with a toolbar over it (Ditto's CRulerRichEditCtrl).
//
// A plain clip is edited as plain text. The first thing that the toolbar does to it makes it a
// formatted one, as everything in Ditto's editor is.
'use strict';

(function () {
  const D = window.Ditto;
  const { invoke, isMac, el, t } = D;

  const ICONS = {
    bold: '<path d="M7 5h6a3.5 3.5 0 0 1 0 7H7zM7 12h7a3.5 3.5 0 0 1 0 7H7z"/>',
    italic: '<path d="M10 5h8M6 19h8M14.5 5l-5 14"/>',
    underline: '<path d="M7 4v7a5 5 0 0 0 10 0V4M5 20h14"/>',
    strike: '<path d="M16.5 7.5C16 5.5 14 4.5 12 4.500c-2.5 0-4.5 1.3-4.5 3.5 0 1 .4 1.8 1.1 2.400M4 12h16M15.5 14c.6.6 1 1.3 1 2.2 0 2.2-2 3.3-4.5 3.3-2.2 0-4.2-1-4.8-3"/>',
    left: '<path d="M4 6h16M4 10h10M4 14h16M4 18h10"/>',
    centre: '<path d="M4 6h16M7 10h10M4 14h16M7 18h10"/>',
    right: '<path d="M4 6h16M10 10h10M4 14h16M10 18h10"/>',
    outdent: '<path d="M4 5h16M11 10h9M11 14h9M4 19h16M7.5 9 4 12l3.5 3"/>',
    indent: '<path d="M4 5h16M11 10h9M11 14h9M4 19h16M4 9l3.5 3L4 15"/>',
    bullets: '<path d="M9 6h11M9 12h11M9 18h11"/><circle cx="4.5" cy="6" r="1.3" fill="currentColor"/><circle cx="4.5" cy="12" r="1.3" fill="currentColor"/><circle cx="4.5" cy="18" r="1.3" fill="currentColor"/>',
    wrap: '<path d="M4 5h16M4 11h12.500a3.5 3.5 0 0 1 0 7H12M14.5 15 11.5 18l3 3M4 18h4"/>',
    clipboard: '<rect x="5" y="5" width="14" height="16" rx="2"/><path d="M9 5V3h6v4H9V5M9 14l2.2 2.200L15.5 12"/>',
  };
  // Ditto's sizes, and the colours of its colour button.
  const SIZES = [8, 9, 10, 11, 12, 14, 16, 18, 20, 22, 24, 26, 28, 36, 48, 72];
  const COLOURS = ('000000 a52a00 004040 005500 00005e 00008b 4b0082 282828 8b0000 ff6820 8b8b00 009300 388e8e 0000ff 7b7bc0 666666 '
    + 'ff0000 ffad5b 32cd32 3cb371 7fffd4 7d9ec0 800080 7f7f7f ffc0cb ffd700 ffff00 00ff00 40e0d0 c0ffff 480048 c0c0c0 '
    + 'ffe4e1 d2b48c ffffe0 98fb98 afeeee 68838b e6e6fa ffffff').split(' ').map((c) => `#${c}`);
  // The browser has no command for "none", and none for a size in points. It is told these, and
  // what it makes of them is put right (see tidy).
  const NO_FONT = 'Ditto-RS-none';
  const NO_COLOUR = '#010203';
  const ANY_SIZE = '7';

  const primaryMod = (e) => (isMac ? e.metaKey : e.ctrlKey);
  const keyName = (key) => (isMac ? `⌘${key}` : `Ctrl+${key}`);

  let installed = null;
  const fonts = () => {
    if (!installed) installed = Promise.resolve(invoke('system_fonts')).then((list) => list || [], () => []);
    return installed;
  };

  function icon(name) {
    const holder = document.createElement('span');
    holder.innerHTML = `<svg class="icon" viewBox="0 0 24 24" aria-hidden="true">${ICONS[name]}</svg>`;
    return holder.firstChild;
  }

  /** The lines of a text as the editor has them. */
  function linesOf(text) {
    const all = document.createDocumentFragment();
    for (const line of text.split(/\r\n?|\n/)) {
      const div = el('div');
      div.append(line === '' ? el('br') : line);
      all.append(div);
    }
    return all;
  }

  /**
   * An editor for a text, or for what `html` says if there is any: HTML that the app has made out
   * of the clip's (ditto-core's rich.rs), with no markup but the kinds it knows. `wrap` is whether
   * long lines wrap, `onWrap` is told when that is changed, and `onClipboard` saves the clip and
   * puts it on the clipboard, for which there is a button unless `clipboardButton` says no.
   */
  function makeEditor({ text = '', html = null, label = '', wrap = true, onWrap = () => {}, onClipboard = () => {}, clipboardButton = true } = {}) {
    const node = el('div', 'editor');
    const bar = el('div', 'editor-bar');
    let area = null;
    let formatted = false; // the area is the one for formatted text
    let before = ''; // what was in it to begin with
    let converted = false;
    let range = null; // the selection, for when the keyboard is in the toolbar
    let size = '';
    let telling = false;
    // Where nothing is selected a command is for what is typed next. The browser forgets that when
    // the keyboard goes to the toolbar and back, so it is told again.
    const next = new Map();

    const selection = () => (document.getSelection ? document.getSelection() : null);
    const inArea = () => {
      const s = selection();
      return s && s.rangeCount && area.contains(s.anchorNode) ? s : null;
    };
    const same = (a, b) => !!a && !!b && a.startContainer === b.startContainer && a.startOffset === b.startOffset && a.endContainer === b.endContainer && a.endOffset === b.endOffset;

    function wrapLines() {
      area.classList.toggle('nowrap', !wrap);
      if (!formatted) area.wrap = wrap ? 'soft' : 'off';
    }

    function makeArea(contents) {
      const now = el(formatted ? 'div' : 'textarea', formatted ? 'rich-edit' : '');
      now.spellcheck = false;
      now.setAttribute('aria-label', label);
      if (formatted) {
        now.contentEditable = 'true';
        now.setAttribute('role', 'textbox');
        now.setAttribute('aria-multiline', 'true');
        document.execCommand('defaultParagraphSeparator', false, 'div');
        // Text is pasted into it as text: what else is on the clipboard stays out of the window.
        now.addEventListener('paste', (e) => {
          e.preventDefault();
          document.execCommand('insertText', false, e.clipboardData ? e.clipboardData.getData('text/plain') : '');
        });
        now.addEventListener('drop', (e) => e.preventDefault());
        now.addEventListener('click', (e) => { if (e.target.closest('a')) e.preventDefault(); });
        now.addEventListener('input', (e) => { if (telling) return; tidy(!/^insert(Text|CompositionText)$/.test(e.inputType)); next.clear(); update(); });
        if (typeof contents === 'string') now.innerHTML = contents;
        else now.append(contents);
      } else {
        now.value = contents;
      }
      if (area) area.replaceWith(now);
      area = now;
      wrapLines();
    }

    /** The place in the lines that a place in the plain text has become. */
    function placeOf(offset) {
      for (const line of area.children) {
        const length = line.textContent.length;
        if (offset <= length) return length ? [line.firstChild, offset] : [line, 0];
        offset -= length + 1;
      }
      return [area, area.childNodes.length];
    }

    function makeFormatted() {
      if (formatted) return;
      const { value, selectionStart, selectionEnd } = area;
      formatted = true;
      converted = true;
      makeArea(linesOf(value));
      area.focus();
      if (!document.createRange || !selection()) return;
      range = document.createRange();
      range.setStart(...placeOf(selectionStart));
      range.setEnd(...placeOf(selectionEnd));
      selection().removeAllRanges();
      selection().addRange(range);
    }

    /** Put right what the browser has made of the values above, and of text that it has moved. */
    function tidy(moved = true) {
      for (const f of area.querySelectorAll('font')) {
        if (f.getAttribute('size') === ANY_SIZE) {
          f.removeAttribute('size');
          f.style.fontSize = size ? `${size}pt` : '';
        }
        if ((f.getAttribute('face') || '').includes(NO_FONT)) f.removeAttribute('face');
        if (f.getAttribute('color') === NO_COLOUR) f.removeAttribute('color');
      }
      if (!moved) return;
      // WebKit writes down what a text looks like anyway when it moves it into a list, say.
      const plain = getComputedStyle(area);
      for (const n of area.querySelectorAll('[style]')) {
        if (n.style.fontFamily.includes('var(') || n.style.fontFamily === plain.fontFamily) n.style.fontFamily = '';
        if (n.style.fontSize === plain.fontSize) n.style.fontSize = '';
        if (n.style.color === plain.color) n.style.color = '';
        if (!n.getAttribute('style')) n.removeAttribute('style');
      }
    }

    function tell(command, value) {
      // For WebKit that is something typed, even where nothing is selected.
      telling = true;
      document.execCommand('styleWithCSS', false, false);
      document.execCommand(command, false, value);
      telling = false;
    }

    /** Do something to the text that is selected, or to what is typed next. */
    function run(command, value = null) {
      makeFormatted();
      if (document.activeElement !== area) {
        area.focus();
        const s = selection();
        if (s && range) {
          s.removeAllRanges();
          s.addRange(range);
          for (const [c, v] of next) tell(c, v);
        }
      }
      const s = inArea();
      tell(command, value);
      if (s && s.isCollapsed && !/^(justify|insert|indent|outdent)/.test(command)) {
        // The same switch twice is none.
        if (value === null && next.has(command)) next.delete(command);
        else next.set(command, value);
      }
      tidy();
      remember();
      update();
    }

    function remember() {
      const s = inArea();
      if (s) range = s.getRangeAt(0).cloneRange();
    }

    /** What the text at the caret was given itself, whatever it looks like otherwise. */
    function own(property, attribute) {
      const s = inArea();
      let n = s && (s.isCollapsed ? s.focusNode : s.getRangeAt(0).startContainer);
      // At the end of a text, what is selected starts after it.
      if (n && s && !s.isCollapsed && n.nodeType === 3 && s.getRangeAt(0).startOffset === n.length) {
        const walk = document.createTreeWalker(area, 4);
        walk.currentNode = n;
        n = walk.nextNode() || n;
      }
      for (; n && n !== area; n = n.parentNode) {
        if (n.nodeType !== 1) continue;
        const value = n.style[property] || (attribute && n.getAttribute(attribute));
        if (value) return value;
      }
      return '';
    }

    // ---- the toolbar ------------------------------------------------------------------------

    const buttons = [];
    function button(name, title, key, action, isOn) {
      const b = el('button');
      b.type = 'button';
      b.append(icon(name));
      b.title = key ? `${title} (${key})` : title;
      b.setAttribute('aria-label', title);
      b.addEventListener('click', action);
      if (isOn) buttons.push([b, isOn]);
      return b;
    }
    const on = (command) => () => formatted && !!inArea() && !!document.queryCommandState && document.queryCommandState(command);
    const set = (...controls) => {
      const s = el('span', 'set');
      s.append(...controls);
      return s;
    };

    function choice(name, title, values, show, action) {
      const list = el('select', name);
      list.setAttribute('aria-label', title);
      list.title = title;
      list.append(new Option(t('Automatic'), ''));
      const add = (value) => list.append(new Option(show(value), value));
      values.forEach(add);
      list.addEventListener('change', () => action(list.value));
      /** What the text has, which need not be one of those there are. */
      list.choose = (value) => {
        const there = [...list.options].find((o) => o.value.toLowerCase() === value.toLowerCase());
        if (!there && value) list.insertBefore(new Option(show(value), value), list.options[1] || null);
        list.value = there ? there.value : value;
        // A long name does not fit.
        list.title = value ? `${title}: ${show(value)}` : title;
      };
      list.addAll = (all) => {
        const value = list.value;
        all.forEach(add);
        list.choose(value);
      };
      return list;
    }

    const font = choice('editor-font', t('Font'), [], (f) => f, (f) => run('fontName', f || NO_FONT));
    const sizes = choice('editor-size', t('Font size'), SIZES.map(String), (s) => s, (s) => { size = s; run('fontSize', ANY_SIZE); });

    // ---- the colours

    const colour = el('button', 'editor-colour');
    colour.type = 'button';
    colour.title = t('Text colour');
    colour.setAttribute('aria-label', t('Text colour'));
    colour.setAttribute('aria-haspopup', 'true');
    colour.setAttribute('aria-expanded', 'false');
    const ink = el('span', 'ink');
    colour.append(el('span', null, 'A'), ink);
    const palette = el('div', 'editor-colours');
    palette.setAttribute('role', 'group');
    palette.setAttribute('aria-label', t('Text colour'));
    palette.hidden = true;
    const elsewhere = (e) => { if (!palette.contains(e.target) && !colour.contains(e.target)) showColours(false); };
    function showColours(show, byKey) {
      palette.hidden = !show;
      colour.setAttribute('aria-expanded', show ? 'true' : 'false');
      document.removeEventListener('mousedown', elsewhere, true);
      if (show) document.addEventListener('mousedown', elsewhere, true);
      if (show && byKey) automatic.focus();
    }
    const paint = (c) => { run('foreColor', c); };
    const automatic = el('button', 'plain', t('Automatic'));
    automatic.type = 'button';
    automatic.addEventListener('click', () => { showColours(false); paint(NO_COLOUR); });
    const grid = el('div', 'swatches');
    for (const c of COLOURS) {
      const swatch = el('button');
      swatch.type = 'button';
      swatch.style.background = c;
      swatch.title = c;
      swatch.setAttribute('aria-label', c);
      swatch.addEventListener('click', () => { showColours(false); paint(c); });
      grid.append(swatch);
    }
    const picker = el('input');
    picker.type = 'color';
    picker.tabIndex = -1;
    picker.setAttribute('aria-hidden', 'true');
    picker.addEventListener('input', () => paint(picker.value));
    picker.addEventListener('change', () => showColours(false));
    const more = el('button', 'plain', t('More Colours…'));
    more.type = 'button';
    more.addEventListener('click', () => picker.click());
    palette.append(automatic, grid, more, picker);
    palette.addEventListener('keydown', (e) => {
      const by = { ArrowLeft: -1, ArrowRight: 1, ArrowUp: -8, ArrowDown: 8 }[e.key];
      if (!by) return;
      e.preventDefault();
      const all = [...grid.children];
      const at = all.indexOf(document.activeElement);
      const to = at < 0 ? (by > 0 ? 0 : all.length - 1) : at + by;
      if (all[to]) all[to].focus();
      else (to < 0 ? automatic : more).focus();
    });
    colour.addEventListener('click', (e) => showColours(palette.hidden, e.detail === 0));

    const wrapButton = button('wrap', t('Wrap Text'), 'Ctrl+W', () => setWrap(!wrap), () => wrap);
    function setWrap(to) {
      wrap = to;
      wrapLines();
      update();
      onWrap(wrap);
    }

    bar.setAttribute('role', 'group');
    bar.setAttribute('aria-label', t('Formatting'));
    bar.append(
      font,
      sizes,
      colour,
      set(
        button('bold', t('Bold'), keyName('B'), () => run('bold'), on('bold')),
        button('italic', t('Italic'), keyName('I'), () => run('italic'), on('italic')),
        button('underline', t('Underline'), keyName('U'), () => run('underline'), on('underline')),
        button('strike', t('Strikethrough'), '', () => run('strikeThrough'), on('strikeThrough')),
      ),
      set(
        button('left', t('Align left'), '', () => run('justifyLeft'), on('justifyLeft')),
        button('centre', t('Centre'), '', () => run('justifyCenter'), on('justifyCenter')),
        button('right', t('Align right'), '', () => run('justifyRight'), on('justifyRight')),
      ),
      set(
        button('outdent', t('Decrease indent'), '', () => run('outdent')),
        button('indent', t('Increase indent'), '', () => run('indent')),
        button('bullets', t('Bullets'), '', () => run('insertUnorderedList'), on('insertUnorderedList')),
      ),
      set(
        wrapButton,
        ...(clipboardButton ? [button('clipboard', t('Save, Close and place on clipboard'), 'Shift+Esc', () => onClipboard())] : []),
      ),
      palette,
    );
    // The keyboard stays in the text when a button is clicked.
    bar.addEventListener('mousedown', (e) => { if (!e.target.closest('select, input')) e.preventDefault(); });

    function update() {
      for (const [b, isOn] of buttons) b.setAttribute('aria-pressed', isOn() ? 'true' : 'false');
      const name = next.has('fontName') ? next.get('fontName').replace(NO_FONT, '') : own('fontFamily', 'face');
      font.choose(name.split(',')[0].replace(/["']/g, '').trim());
      sizes.choose(next.has('fontSize') ? size : (/^([\d.]+)pt$/.exec(own('fontSize')) || ['', ''])[1]);
      const c = next.has('foreColor') ? next.get('foreColor') : own('color', 'color');
      ink.style.background = c === NO_COLOUR ? '' : c;
    }

    const changedSelection = () => {
      if (!node.isConnected) {
        document.removeEventListener('selectionchange', changedSelection);
        return;
      }
      const s = inArea();
      if (!s || !formatted) return;
      if (!same(range, s.getRangeAt(0))) next.clear();
      remember();
      update();
    };
    document.addEventListener('selectionchange', changedSelection);

    /** Keys that mean something in the editor. Returns whether this was one. */
    function keydown(e) {
      const key = e.key.toLowerCase();
      if (e.key === 'Escape' && !palette.hidden) {
        showColours(false);
        (bar.contains(document.activeElement) ? colour : area).focus();
      } else if (e.key === 'Escape' && e.shiftKey) {
        onClipboard();
      } else if (primaryMod(e) && !e.altKey && !e.shiftKey && ['b', 'i', 'u'].includes(key) && !(isMac && e.ctrlKey)) {
        run({ b: 'bold', i: 'italic', u: 'underline' }[key]);
      } else if (e.ctrlKey && !e.metaKey && !e.altKey && !e.shiftKey && key === 'w') {
        setWrap(!wrap);
      } else {
        // Enter presses the toolbar's own buttons.
        return bar.contains(e.target) && e.key === 'Enter' && !primaryMod(e);
      }
      e.preventDefault();
      return true;
    }

    formatted = html != null;
    node.append(bar);
    makeArea(formatted ? html : text);
    node.append(area);
    before = formatted ? area.innerHTML : area.value;
    update();
    fonts().then((all) => font.addAll(all));

    return {
      node,
      keydown,
      focus: () => {
        // The browser would put the caret of a formatted text at its start.
        const at = formatted && range && document.activeElement !== area && area.contains(range.startContainer) ? range : null;
        area.focus();
        if (!at || !selection()) return;
        selection().removeAllRanges();
        selection().addRange(at);
      },
      changed: () => converted || (formatted ? area.innerHTML : area.value) !== before,
      /** What is in it now is being saved. Call the answer when it has been: what was not written since is no change then. */
      saving: () => {
        const now = formatted ? area.innerHTML : area.value;
        const kind = formatted;
        return () => {
          if (formatted === kind) converted = false;
          before = now;
        };
      },
      /** The text, and what it looks like if it has been formatted. */
      value: () => {
        if (!formatted) return { text: area.value, html: null };
        tidy();
        return { text: area.innerText, html: area.innerHTML };
      },
    };
  }

  D.editor = makeEditor;
})();
