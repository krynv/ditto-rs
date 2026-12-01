// Helpers shared by the quick-paste and options windows.
'use strict';

(function () {
  const T = window.__TAURI__;
  const invoke = (cmd, args) => T.core.invoke(cmd, args || {});
  const listen = (event, cb) => T.event.listen(event, cb);
  const isMac = /Mac|iPhone|iPad/.test(navigator.platform || navigator.userAgent);
  // The translator (i18n.js) is loaded after this file: it is looked up when a text is needed.
  const t = (english, params) => window.Ditto.t(english, params);

  function applyAppearance(settings) {
    const root = document.documentElement;
    root.dataset.theme = settings.theme || 'system';
    root.style.setProperty('--font-size', `${settings.font_size || 13}px`);
    root.style.setProperty('--lines', String(settings.lines_per_clip || 2));
  }

  // ---- interface size ----------------------------------------------------------------------
  // Both windows are zoomed by the app ("Interface size", settings.ui_zoom, in per cent).

  const ZOOM_STEPS = [75, 80, 90, 100, 110, 125, 150, 175, 200, 250, 300];

  /** The next interface size up (direction > 0) or down from `current`. */
  function nextZoom(current, direction) {
    if (direction > 0) return ZOOM_STEPS.find((z) => z > current) || current;
    return [...ZOOM_STEPS].reverse().find((z) => z < current) || current;
  }

  /** +1 for ⌘+ / Ctrl++ (also without Shift, on the = key), -1 for ⌘− / Ctrl+−, otherwise 0. */
  function zoomKey(e) {
    if (!(isMac ? e.metaKey : e.ctrlKey) || e.altKey) return 0;
    if (e.key === '+' || e.key === '=' || e.code === 'NumpadAdd') return 1;
    if (e.key === '-' || e.key === '_' || e.code === 'NumpadSubtract') return -1;
    return 0;
  }

  function el(tag, className, text) {
    const node = document.createElement(tag);
    if (className) node.className = className;
    if (text !== undefined && text !== null) node.textContent = text;
    return node;
  }

  function formatBytes(n) {
    if (!Number.isFinite(n)) return '';
    if (n < 1024) return `${n} B`;
    const units = ['KB', 'MB', 'GB'];
    let v = n / 1024;
    let i = 0;
    while (v >= 1024 && i < units.length - 1) { v /= 1024; i++; }
    return `${v < 10 ? v.toFixed(1) : Math.round(v)} ${units[i]}`;
  }

  function timeAgo(ms) {
    if (!ms) return '';
    const s = Math.max(0, (Date.now() - ms) / 1000);
    if (s < 45) return t('just now');
    if (s < 3600) return t('{count} min ago', { count: Math.round(s / 60) });
    if (s < 86400) return t('{count} h ago', { count: Math.round(s / 3600) });
    if (s < 86400 * 30) return t('{count} d ago', { count: Math.round(s / 86400) });
    return new Date(ms).toLocaleDateString();
  }

  function formatDate(ms) {
    return ms ? new Date(ms).toLocaleString() : '-';
  }

  // ---- accelerators ------------------------------------------------------------------
  // Stored in the syntax of the global-hotkey crate: "Ctrl+Shift+KeyV", "Super+Backquote".

  const MODIFIER_CODES = new Set(['ShiftLeft', 'ShiftRight', 'ControlLeft', 'ControlRight', 'AltLeft', 'AltRight', 'MetaLeft', 'MetaRight', 'OSLeft', 'OSRight', 'CapsLock', 'Fn']);

  function acceleratorFromEvent(e) {
    if (MODIFIER_CODES.has(e.code) || !e.code) return null;
    const parts = [];
    if (e.ctrlKey) parts.push('Ctrl');
    if (e.altKey) parts.push('Alt');
    if (e.shiftKey) parts.push('Shift');
    if (e.metaKey) parts.push('Super');
    parts.push(e.code);
    return parts.join('+');
  }

  const KEY_NAMES = {
    Backquote: '`', Minus: '-', Equal: '=', BracketLeft: '[', BracketRight: ']', Backslash: '\\',
    Semicolon: ';', Quote: "'", Comma: ',', Period: '.', Slash: '/', Space: 'Space', Enter: 'Enter',
    Escape: 'Esc', Backspace: 'Backspace', Delete: 'Del', Insert: 'Ins', Tab: 'Tab',
    ArrowUp: '↑', ArrowDown: '↓', ArrowLeft: '←', ArrowRight: '→', PageUp: 'PgUp', PageDown: 'PgDn',
    Home: 'Home', End: 'End',
    // ISO keyboards: the extra key next to Z (Apple ISO keyboards: the § key left of 1).
    IntlBackslash: isMac ? '§' : 'ISO \\', IntlRo: 'Ro', IntlYen: '¥',
  };

  function prettyKey(code) {
    if (/^Key[A-Z]$/.test(code)) return code.slice(3);
    if (/^Digit\d$/.test(code)) return code.slice(5);
    if (/^Numpad\d$/.test(code)) return `Num ${code.slice(6)}`;
    return KEY_NAMES[code] || code;
  }

  function prettyAccelerator(acc) {
    if (!acc) return '';
    const parts = acc.split('+').filter(Boolean);
    const key = prettyKey(parts.pop() || '');
    const mods = parts.map((m) => {
      const k = m.toLowerCase();
      if (isMac) {
        return { ctrl: '⌃', control: '⌃', alt: '⌥', option: '⌥', shift: '⇧', super: '⌘', cmd: '⌘', command: '⌘', cmdorctrl: '⌘', commandorcontrol: '⌘' }[k] || m;
      }
      return { ctrl: 'Ctrl', control: 'Ctrl', alt: 'Alt', option: 'Alt', shift: 'Shift', super: 'Win', cmd: 'Win', command: 'Win', cmdorctrl: 'Ctrl', commandorcontrol: 'Ctrl' }[k] || m;
    });
    return isMac ? mods.join('') + key : [...mods, key].join('+');
  }

  /** What the app says about a hotkey, with the hotkey as it is shown everywhere else. */
  const prettyProblem = (text) => String(text).replace(/(?:\b(?:Ctrl|Alt|Shift|Super)\+)+\w+/g, prettyAccelerator);

  /** Tell something to screen readers only. */
  function announce(message) {
    let node = document.getElementById('announcer');
    if (!node) {
      node = el('div', 'sr-only');
      node.id = 'announcer';
      node.setAttribute('role', 'status');
      document.body.append(node);
    }
    // Emptied first and filled a moment later: otherwise the same words again are not read out,
    // and neither are the first ones of a line that has only just been made.
    node.textContent = '';
    setTimeout(() => { node.textContent = message; }, 60);
  }

  /**
   * Turn an element into a "press a shortcut" field. `onChange(accelerator|'')`. `label` names it
   * for screen readers where no label on the page does.
   *
   * A field can take something else than a global hot key: `read(event)` says what a key press
   * is in it (null when it is nothing yet, a modifier say), `show` and `speak` turn that into
   * words, and `refuse(value)` says why it cannot be had, or ''. `onRefuse` is told the reason
   * and the field goes on waiting.
   */
  function hotkeyInput(value, onChange, { placeholder, label, read = acceleratorFromEvent, show = prettyAccelerator, speak = show, refuse = () => '', onRefuse = () => {} } = {}) {
    const box = el('div', 'hotkey-input');
    box.tabIndex = 0;
    box.setAttribute('role', 'button');
    let current = value || '';
    let recording = false;
    let used = false; // a recording is over and the field still has the keyboard
    const state = () => (recording ? t('Press a shortcut…') : current ? speak(current) : placeholder || t('Not set'));
    const render = () => {
      box.textContent = '';
      if (recording) {
        box.append(el('span', 'placeholder', t('Press a shortcut…')));
      } else if (current) {
        box.append(el('kbd', null, show(current)));
      } else {
        box.append(el('span', 'placeholder', placeholder || t('Not set')));
      }
      box.classList.toggle('recording', recording);
      box.title = recording ? t('Esc cancels, Backspace clears') : t('Click and press a key combination');
      if (label) box.setAttribute('aria-label', `${label}: ${state()}`);
    };
    // The app's own hotkeys never get here, unless they are off.
    let off = false;
    const suspend = (on) => {
      if (on === off) return;
      off = on;
      Promise.resolve(invoke('suspend_hotkeys', { on })).catch(() => {});
    };
    const start = () => {
      recording = true;
      suspend(true);
      render();
      announce(`${t('Press a shortcut…')} ${t('Esc cancels, Backspace clears')}`);
    };
    const stop = () => {
      recording = false;
      used = true;
      suspend(false);
      render();
      announce(state());
    };
    const plain = (e) => !e.ctrlKey && !e.altKey && !e.metaKey && !e.shiftKey;
    box.addEventListener('click', start);
    box.addEventListener('blur', () => { recording = false; used = false; suspend(false); render(); });
    box.addEventListener('keydown', (e) => {
      if (!recording) {
        // After a recording Enter is for the dialog around the field, as it is in Ditto: it saves.
        // So is Enter with another key at any time.
        if (e.key === 'Enter' && (used || !plain(e)) && box.closest('.dialog')) return;
        // Otherwise it is not for anything around the field: it would press the dialog's button.
        if (e.key === 'Enter' || e.key === ' ') { e.preventDefault(); e.stopPropagation(); start(); }
        return;
      }
      // Tab leaves the field as it leaves any other. (Ctrl+Tab and the like are keys to record.)
      if (e.key === 'Tab' && !e.ctrlKey && !e.altKey && !e.metaKey) return;
      e.preventDefault();
      e.stopPropagation();
      // With another key Esc is no global hot key either.
      if (e.key === 'Escape' && (plain(e) || read === acceleratorFromEvent)) { stop(); return; }
      if ((e.key === 'Backspace' || e.key === 'Delete') && plain(e)) {
        current = '';
        stop();
        onChange('');
        return;
      }
      const taken = read(e);
      if (!taken) return;
      const reason = refuse(taken);
      if (reason) {
        onRefuse(reason);
        return;
      }
      current = taken;
      stop();
      onChange(taken);
    });
    box.setValue = (v) => { current = v || ''; recording = false; suspend(false); render(); };
    render();
    return box;
  }

  /**
   * A hot key of a clip or a group, and whether it works everywhere or only in the quick-paste
   * window (Ditto: "Hotkey available globally"). `value` and `global` are what is chosen.
   */
  function hotkeyField(label, value, global) {
    const chosen = { node: el('div', 'hotkey-field'), value: value || '', global: !!value && !!global };
    const box = hotkeyInput(chosen.value, (v) => { chosen.value = v; }, { label });
    const input = el('input');
    input.type = 'checkbox';
    input.checked = chosen.global;
    input.addEventListener('change', () => { chosen.global = input.checked; });
    const everywhere = el('label', 'check');
    everywhere.append(input, t('Hotkey available globally'));
    chosen.node.append(label, box, everywhere);
    return chosen;
  }

  let toastTimer = null;
  function toast(message, kind) {
    let node = document.getElementById('toast');
    if (!node) {
      node = el('div', 'toast');
      node.id = 'toast';
      document.body.append(node);
    }
    // What the program reports as an error is English text: a fixed one has a translation.
    node.textContent = kind === 'error' ? prettyProblem(t(String(message))) : message;
    node.className = `toast${kind === 'error' ? ' error' : ''}`;
    node.hidden = false;
    clearTimeout(toastTimer);
    toastTimer = setTimeout(() => { node.hidden = true; }, kind === 'error' ? 4500 : 2200);
  }

  window.Ditto = { T, invoke, listen, isMac, applyAppearance, ZOOM_STEPS, nextZoom, zoomKey, el, formatBytes, timeAgo, formatDate, acceleratorFromEvent, prettyAccelerator, prettyProblem, announce, hotkeyInput, hotkeyField, toast };
})();
