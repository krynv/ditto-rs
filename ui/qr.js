// "View as QRCode" (Ditto): the text of a clip as a QR code for a phone to scan. The app makes
// the code itself (qr.rs) and nothing is sent anywhere. Ditto shows it in a window of its own;
// here it is a dialog of the quick-paste window, like the other things Ditto opens windows for.
'use strict';

(function () {
  const D = window.Ditto;
  const { invoke, isMac, el, toast, t } = D;

  // Fewer screen pixels than this to a module and a phone may not make the code out.
  const SMALL_MODULE = 3;

  /**
   * How wide to draw one module, in screen pixels, of a picture that is `modules` wide in a
   * space of `available` screen pixels. Whole pixels wherever there is room for them, so that
   * every module is the same width; the picture then fills the space as far as that allows, as
   * Ditto's does.
   */
  function moduleWidth(available, modules) {
    if (!(available > 0) || !(modules > 0)) return 0;
    const exact = available / modules;
    return exact >= 1 ? Math.floor(exact) : exact;
  }

  /** The clip's description as the list shows it, for naming the clip under its code. */
  function nameOf(description) {
    return String(description || '').replace(/\r\n?/g, '\n').trim() || t('(blank)');
  }

  /** What a screen reader says the picture and the dialog are: the start of the clip's name. */
  function labelOf(name) {
    const line = [...name.split('\n')[0]];
    return t('QR code of {name}', { name: line.length > 80 ? `${line.slice(0, 80).join('')}…` : line.join('') });
  }

  /**
   * The entry of the clip menu, with Ditto's label. `clip` is the first selected clip: like
   * Ditto, the code is of that one alone however many are selected. `openDialog` is the
   * quick-paste window's own and `shortcut` the keys of the entry.
   */
  function menuItem(clip, openDialog, shortcut = '') {
    return { label: t('View as QRCode'), shortcut, disabled: !clip, action: () => view(clip, openDialog) };
  }

  /** Show the QR code of `clip`. Resolves once the dialog is open, or with nothing to show. */
  async function view(clip, openDialog) {
    let code;
    try {
      code = await invoke('qr_code', { id: clip.id });
    } catch (e) {
      // The clip has no text, or more than a QR code holds. Ditto shows nothing; say why.
      toast(String(e), 'error');
      return null;
    }
    // A backend without QR codes (the demo on the website) answers with nothing.
    if (!code || !code.image) return null;

    const name = nameOf(code.description);
    const body = el('div', 'qr-view');
    const frame = el('div', 'qr-frame');
    const picture = el('img', 'qr-picture');
    picture.src = code.image;
    picture.alt = labelOf(name);
    picture.draggable = false;
    frame.append(picture);
    const note = el('div', 'qr-note', t('Make the window larger if a phone cannot read the code.'));
    note.hidden = true;
    body.append(frame, el('div', 'qr-name', name), note);

    const copy = async () => {
      try {
        await invoke('qr_copy_image', { id: clip.id });
        toast(t('Copied to the clipboard'));
      } catch (e) {
        toast(String(e), 'error');
      }
    };
    const save = async () => {
      try {
        const path = await invoke('qr_save_image', { id: clip.id });
        if (path) toast(t('Saved to {path}', { path }));
      } catch (e) {
        toast(String(e), 'error');
      }
    };

    const mod = isMac ? '⌘' : 'Ctrl+';
    let dlg;
    dlg = openDialog({
      title: t('QR Code'),
      body,
      full: true,
      buttons: [
        { label: t('Copy Image'), action: copy },
        { label: t('Save Image…'), action: save },
        { label: t('Close'), primary: true, action: () => dlg.close() },
      ],
    });
    dlg.hint.textContent = t('Esc closes');

    const box = body.closest('.dialog');
    box.classList.add('qr-dialog');
    box.setAttribute('aria-label', labelOf(name));
    const [copyButton, saveButton] = box.querySelectorAll('.actions .btn');
    copyButton.title = t('Copy the picture to the clipboard ({shortcut})', { shortcut: `${mod}C` });
    saveButton.title = t('Save the picture as a PNG file ({shortcut})', { shortcut: `${mod}S` });

    // Keys of this dialog, seen before the dialog's usual ones (where ⌘S, and Enter on any
    // button, would press Close).
    box.addEventListener('keydown', (e) => {
      const key = e.key.toLowerCase();
      const focused = document.activeElement;
      if ((isMac ? e.metaKey : e.ctrlKey) && !e.altKey && (key === 'c' || key === 's')) {
        e.preventDefault();
        e.stopPropagation();
        if (key === 'c') copy();
        else save();
      } else if (e.key === 'Enter' && focused && focused.tagName === 'BUTTON' && box.contains(focused)) {
        // Enter presses the button that has the focus.
        e.preventDefault();
        e.stopPropagation();
        focused.click();
      } else if (e.key === 'Tab') {
        // Tab goes round the buttons and stays in the dialog.
        const stops = [...box.querySelectorAll('button')];
        const at = stops.indexOf(document.activeElement);
        const next = at < 0 ? (e.shiftKey ? stops.length - 1 : 0) : (at + (e.shiftKey ? stops.length - 1 : 1)) % stops.length;
        e.preventDefault();
        stops[next].focus();
      }
    }, true);
    // A click on the code or beside the dialog must not take the keyboard away from it, or
    // Esc would no longer close it.
    box.tabIndex = -1;
    box.addEventListener('focusout', (e) => {
      if (box.contains(e.relatedTarget)) return;
      setTimeout(() => {
        if (box.isConnected && !box.contains(document.activeElement)) box.focus();
      }, 0);
    });

    // The code is as large as the dialog allows, and follows the window when it is resized.
    let observer = null;
    const fit = () => {
      if (!frame.isConnected) {
        if (observer) observer.disconnect();
        return;
      }
      // Sizes and places are worked out in screen pixels and kept on whole ones, so that no
      // module is drawn across two of them.
      const scale = window.devicePixelRatio || 1;
      const room = frame.getBoundingClientRect();
      const width = moduleWidth(Math.min(room.width, room.height) * scale, code.modules);
      const side = (width * code.modules) / scale;
      // In the middle of the room, moved to the nearest whole screen pixel that is still in it.
      const place = (start, length) => {
        const spare = Math.max(0, length - side);
        const middle = Math.round((start + spare / 2) * scale) / scale;
        return Math.min(Math.max(middle, start), start + spare) - start;
      };
      picture.style.width = `${side}px`;
      picture.style.height = `${side}px`;
      picture.style.left = `${place(room.left, room.width)}px`;
      picture.style.top = `${place(room.top, room.height)}px`;
      note.hidden = width >= SMALL_MODULE;
    };
    fit();
    if (window.ResizeObserver) {
      // On the next frame: showing or hiding the note changes the size that is being watched.
      observer = new ResizeObserver(() => requestAnimationFrame(fit));
      observer.observe(frame);
    } else {
      requestAnimationFrame(fit);
    }
    return dlg;
  }

  D.qr = { menuItem, view, moduleWidth };
})();
