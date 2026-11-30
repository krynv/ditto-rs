// Copy buffers: Ditto's "Copy Buffers" options page, and putting the selected clip in a buffer
// from the quick-paste window. Loaded by both windows after common.js; settings.js and popup.js
// only hook it in.
'use strict';

(function () {
  const D = window.Ditto;
  const { invoke, el, toast, t } = D;
  const { mark } = D.i18n;

  // As in ditto-core's copy_buffer.rs, which has the last word on all four.
  const COUNT = 5;
  const LIST_BUFFERS = 3;
  const DEFAULT_RESTORE_DELAY_MS = 750;
  const MAX_RESTORE_DELAY_MS = 60000;

  // In the order of Ditto's page, which is also the order the Tab key takes. The labels are
  // translated where they are shown.
  const HOT_KEYS = [['copy_hotkey', mark('Copy')], ['paste_hotkey', mark('Paste')], ['cut_hotkey', mark('Cut')]];

  /** A buffer as the app first has it: nothing set. */
  const emptyBuffer = () => ({ copy_hotkey: '', paste_hotkey: '', cut_hotkey: '', play_sound_on_copy: false });

  /**
   * Give `settings.copy_buffers` every buffer and field the page edits. The app always sends
   * them; this is for a backend that knows nothing of copy buffers.
   */
  function complete(settings) {
    const given = settings.copy_buffers && typeof settings.copy_buffers === 'object' ? settings.copy_buffers : {};
    const buffers = Array.isArray(given.buffers) ? given.buffers : [];
    settings.copy_buffers = {
      ...given,
      buffers: Array.from({ length: COUNT }, (_, i) => ({ ...emptyBuffer(), ...(buffers[i] && typeof buffers[i] === 'object' ? buffers[i] : {}) })),
      restore_delay_ms: Number.isFinite(given.restore_delay_ms) ? given.restore_delay_ms : DEFAULT_RESTORE_DELAY_MS,
    };
  }

  /**
   * The "Copy Buffers" page of the options window. `helpers` are settings.js's own field
   * builders, plus the saved settings, the draft being edited and the app's info.
   */
  function optionsPage({ saved, draft, info, header, section, hotkey, check, number }) {
    // The same for both, so that opening the page is not an unsaved change.
    complete(saved);
    complete(draft);

    const nodes = [header(t('Copy Buffers'), t('Extra clipboards, each with its own hot keys. Copying into one or pasting from one leaves the normal clipboard as it was.'))];

    // Names for screen readers are built from the parts settings.js's helpers make. Should a
    // helper ever build its row differently, the name is left out and the field still works.
    const named = (control, ...parts) => {
      if (control && parts.every(Boolean)) control.setAttribute('aria-labelledby', parts.map((part) => part.id).join(' '));
    };
    const withId = (node, id) => {
      if (node) node.id = id;
      return node;
    };

    for (let i = 0; i < COUNT; i++) {
      const id = `copy-buffer-${i + 1}`;
      const fields = el('div', 'buffer-keys');
      for (const [field, label] of HOT_KEYS) {
        const row = hotkey(`copy_buffers.buffers.${i}.${field}`, t(label));
        // Named by its label and by what it shows: "Copy, Not set" or "Paste, Ctrl+Alt+V".
        const box = withId(row.querySelector('.hotkey-input'), `${id}-${field}`);
        named(box, withId(row.querySelector('.label'), `${id}-${field}-label`), box);
        fields.append(row);
      }
      fields.append(check(`copy_buffers.buffers.${i}.play_sound_on_copy`, t('Play Sound on Copy')));

      // A named group, so that five "Copy" fields can be told apart without seeing the page.
      const group = section(t('Copy Buffer {number}', { number: i + 1 }), fields);
      group.setAttribute('role', 'group');
      named(group, withId(group.querySelector('h2'), `${id}-title`));
      nodes.push(group);
    }

    const delay = number('copy_buffers.restore_delay_ms', t('Clipboard restore delay after copy buffer sent paste'), {
      min: 0, max: MAX_RESTORE_DELAY_MS, step: 50, suffix: t('ms (default: {default})', { default: DEFAULT_RESTORE_DELAY_MS }),
    });
    named(delay.querySelector('input'), withId(delay.querySelector('.label'), 'copy-buffer-delay-label'), withId(delay.querySelector('.suffix'), 'copy-buffer-delay-unit'));
    nodes.push(section(
      t('Advanced'),
      delay,
      el('p', 'hint', t('After a buffer is pasted, the clipboard is put back as it was once this time has passed. Hold Shift at that moment to keep the buffer on the clipboard instead.')),
    ));

    const notes = [t('In the quick-paste window, the Copy hot key of buffers 1 to {count} puts the selected clip in that buffer.', { count: LIST_BUFFERS })];
    if (info && info.os === 'macos' && !info.can_paste) {
      notes.push(t('Copy buffers send the copy, cut and paste keystrokes for you, which needs Accessibility access. You can allow it on the About page.'));
    }
    if (info && info.os === 'linux') {
      notes.push(t('Wayland does not let apps register global hot keys or see the Shift key, so copy buffers need X11. The sound is the bell of the desktop, which some desktops keep silent.'));
    }
    nodes.push(section(null, ...notes.map((text) => el('p', 'hint', text))));
    return nodes;
  }

  /**
   * A buffer's Copy hot key was pressed in the quick-paste window: the selected clip goes into
   * that buffer (the first one, if several are selected, as in Ditto). `buffer` counts from 0.
   */
  async function putSelected(buffer, ids) {
    if (!Number.isInteger(buffer) || buffer < 0 || buffer >= COUNT || !ids || !ids.length) return;
    try {
      await invoke('copy_buffer_put_clip', { buffer, id: ids[0] });
      toast(t('Put in Copy Buffer {number}', { number: buffer + 1 }));
    } catch (e) {
      toast(String(e), 'error');
    }
  }

  D.copyBuffers = { optionsPage, putSelected };
})();
