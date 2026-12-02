// The editor window of Ditto (CEditFrameWnd, CEditWnd): several clips in tabs, each in an editor of
// its own (editor.js), with a toolbar over them and "Update clip description on save?" below. popup.js
// opens it as a dialog and only calls in here.
'use strict';

(function () {
  const D = window.Ditto;
  const { invoke, isMac, el, toast, t } = D;

  const ICONS = {
    new: '<path d="M14 3H7a2 2 0 0 0-2 2v14a2 2 0 0 0 2 2h10a2 2 0 0 0 2-2V8z"/><path d="M14 3v5h5M12 11v6M9 14h6"/>',
    save: '<path d="M5 3h11l3 3v13a2 2 0 0 1-2 2H7a2 2 0 0 1-2-2z"/><path d="M8 3v5h7V3M8 21v-7h8v7"/>',
    saveAll: '<path d="M3 7v12a2 2 0 0 0 2 2h11"/><path d="M8 3h9l3 3v9a2 2 0 0 1-2 2H10a2 2 0 0 1-2-2z"/><path d="M11 3v4h5V3M11 17v-5h6v5"/>',
    clipboard: '<rect x="5" y="5" width="14" height="16" rx="2"/><path d="M9 5V3h6v4H9V5M9 14l2.200 2.200L15.500 12"/>',
    closeTab: '<rect x="4" y="5" width="16" height="15" rx="2"/><path d="m9.500 10 5 5M14.500 10l-5 5"/>',
    close: '<path d="M6 6l12 12M18 6 6 18"/>',
  };

  const primaryMod = (e) => (isMac ? e.metaKey : e.ctrlKey);
  const keyName = (key, shift) => (isMac ? `${shift ? '⇧' : ''}⌘${key}` : `Ctrl+${shift ? 'Shift+' : ''}${key}`);
  /** What a tab is called: as much of the text as Ditto takes for it. */
  /** The text of HTML, read without loading anything that is named in it. */
  const textOf = (html) => (html && typeof DOMParser === 'function' ? new DOMParser().parseFromString(html, 'text/html').body.textContent : '');
  const nameOf = (text) => [...String(text || '').trim().split('\n')[0]].slice(0, 15).join('');

  function icon(name) {
    const holder = document.createElement('span');
    holder.innerHTML = `<svg class="icon" viewBox="0 0 24 24" aria-hidden="true">${ICONS[name]}</svg>`;
    return holder.firstChild;
  }

  let open = null; // the editor window, while there is one

  /**
   * Ditto asks for the properties of a new clip when it is saved (CDittoRulerRichEditCtrl::SaveToDB).
   * Answers with them, or with null when nothing is to be saved. `over` is what the question covers.
   */
  function askProperties(host, over, text) {
    return new Promise((answer) => {
      const title = el('input');
      title.type = 'text';
      title.value = String(text).slice(0, host.settings().description_chars || 500);
      const before = title.value;
      const quick = el('input');
      quick.type = 'text';
      quick.placeholder = t('Search with /q <text> to find this clip');
      const hotkey = D.hotkeyField(t('Hot Key'), '', false);
      const never = el('input');
      never.type = 'checkbox';
      const neverLabel = el('label', 'check');
      neverLabel.append(never, t('Never auto delete'));
      const group = host.groupSelect();

      const box = el('div', 'dialog');
      box.setAttribute('role', 'dialog');
      box.setAttribute('aria-modal', 'true');
      const content = el('div', 'content');
      content.append(host.field(t('Item title'), title), host.field(t('Quick paste text'), quick), hotkey.node, neverLabel, host.field(t('Group'), group));
      const actions = el('div', 'actions');
      const button = (label, primary, action) => {
        const b = el('button', `btn${primary ? ' primary' : ''}`, label);
        b.type = 'button';
        b.addEventListener('click', action);
        actions.append(b);
      };
      const layer = el('div', 'editor-over');
      const covered = [...over.children];
      const done = (properties) => {
        layer.remove();
        for (const part of covered) part.inert = false;
        if (open) open.asking = null;
        answer(properties);
      };
      const ok = () => done({
        group_id: group.value === '' ? null : Number(group.value),
        // What was left as it is says nothing: the same clip may have been there before.
        changed: {
          ...(title.value.trim() && title.value !== before ? { description: title.value } : {}),
          ...(quick.value.trim() ? { quick_paste_text: quick.value } : {}),
          ...(never.checked ? { never_auto_delete: true } : {}),
          ...(hotkey.value ? { hotkey: hotkey.value, hotkey_global: hotkey.global } : {}),
        },
      });
      const cancel = () => done(null);
      button(t('Cancel'), false, cancel);
      button(t('Save'), true, ok);
      box.append(el('h2', null, t('Clip Properties')), content, actions);
      layer.append(box);
      for (const part of covered) part.inert = true;
      over.append(layer);
      // Every key is for this while it is open.
      open.asking = {
        focus: () => title.focus(),
        keydown(e) {
          if (e.key === 'Escape') cancel();
          else if (e.key === 'Enter' && e.target.tagName !== 'BUTTON') ok();
          else return true;
          e.preventDefault();
          return true;
        },
      };
      title.focus();
      title.select();
    });
  }

  /** Save the properties that were asked for, and nothing else of what the clip has. */
  async function setProperties(id, changed) {
    if (!Object.keys(changed).length) return;
    const { summary: s } = await invoke('clip_details', { id });
    const problems = await invoke('update_clip_properties', {
      id,
      properties: { description: s.description, quick_paste_text: s.quick_paste_text, never_auto_delete: s.never_auto_delete, hotkey: s.hotkey, ...changed },
    });
    (problems || []).forEach((problem) => toast(problem, 'error'));
  }

  function makeWindow(host) {
    const node = el('div', 'editor-window');
    const tools = el('div', 'editor-tools');
    const strip = el('div', 'editor-strip');
    const page = el('div', 'editor-page');
    const foot = el('div', 'editor-foot');
    const tabs = [];
    let active = -1;
    let dlg = null;
    const now = () => tabs[active];

    // ---- the tabs -------------------------------------------------------------------------------

    function drawStrip() {
      strip.replaceChildren(...tabs.map((tab, i) => {
        const b = el('button', 'editor-tab', tab.name || t('New'));
        b.type = 'button';
        b.setAttribute('role', 'tab');
        b.setAttribute('aria-selected', i === active ? 'true' : 'false');
        b.tabIndex = i === active ? 0 : -1;
        b.title = tab.name || t('New');
        b.addEventListener('click', () => activate(i));
        return b;
      }));
      heading.textContent = now() && now().id == null ? t('New Clip') : t('Edit Clip');
      const shown = strip.children[active];
      if (shown && shown.scrollIntoView) shown.scrollIntoView({ block: 'nearest', inline: 'nearest' });
    }

    function activate(index) {
      active = Math.max(0, Math.min(tabs.length - 1, index));
      // They all stay in the page and are laid out: what can be undone in them would be lost otherwise.
      tabs.forEach((tab, i) => tab.editor.node.classList.toggle('away', i !== active));
      drawStrip();
      // The dialog gives it the keyboard when it opens.
      if (dlg) now().editor.focus();
    }

    function add({ id = null, name = '', text = '', html = null }) {
      const there = id == null ? -1 : tabs.findIndex((tab) => tab.id === id);
      if (there >= 0) {
        activate(there);
        return;
      }
      const settings = host.settings();
      const tab = { id, name: nameOf(name), saving: null };
      tab.editor = D.editor({
        text,
        html,
        label: id == null ? t('New Clip') : t('Edit Clip'),
        wrap: settings.edit_word_wrap !== false,
        onWrap: (on) => host.saveSettings({ edit_word_wrap: on }),
        onClipboard: () => saveToClipboard(),
        clipboardButton: false,
      });
      tabs.push(tab);
      page.append(tab.editor.node);
      activate(tabs.length - 1);
    }

    function remove(tab) {
      const at = tabs.indexOf(tab);
      if (at < 0) return;
      tabs.splice(at, 1);
      tab.editor.node.remove();
      if (!tabs.length) dlg.close();
      else activate(at <= active ? Math.max(0, active - 1) : active);
    }

    // ---- saving ---------------------------------------------------------------------------------

    async function saveNow(tab) {
      const { editor } = tab;
      // Saving what has not been changed could only lose something.
      if (!editor.changed()) return true;
      const { text, html } = editor.value();
      const saved = editor.saving();
      try {
        let renamed = true;
        if (tab.id == null) {
          activate(tabs.indexOf(tab));
          const properties = await askProperties(host, node, text);
          editor.focus();
          if (!properties) return false;
          tab.id = await invoke('new_clip', { text, html, group_id: properties.group_id });
          saved();
          await setProperties(tab.id, properties.changed);
        } else {
          if (html != null) await invoke('update_clip_rich', { id: tab.id, html });
          else await invoke('update_clip_text', { id: tab.id, text });
          saved();
          renamed = update.checked;
        }
        // A formatted clip's text is in its HTML.
        if (renamed) tab.name = nameOf(text || textOf(html));
        drawStrip();
        return true;
      } catch (e) {
        toast(`${t('Error saving clip')} '${tab.name || nameOf(text)}': ${e}`, 'error');
        return false;
      }
    }

    /** Save the clip of a tab (Ditto: DoSaveItem). Whether it is saved now. */
    function save(tab) {
      if (!tab.saving) tab.saving = saveNow(tab).finally(() => { tab.saving = null; });
      return tab.saving;
    }

    async function saveAndSay() {
      const tab = now();
      const changed = tab.editor.changed();
      if (await save(tab) && changed) toast(t('Saved'));
    }

    async function saveAll() {
      let saved = 0;
      for (const tab of [...tabs]) {
        const changed = tab.editor.changed();
        if (await save(tab) && changed) saved += 1;
      }
      if (saved) toast(t('Saved'));
    }

    async function saveAndClose() {
      const tab = now();
      if (await save(tab)) remove(tab);
    }

    async function saveToClipboard() {
      const tab = now();
      if (!await save(tab)) return;
      try {
        if (tab.id != null) await invoke('copy_clips', { ids: [tab.id], plain_text: false });
      } catch (e) {
        toast(String(e), 'error');
      }
      remove(tab);
    }

    // ---- closing --------------------------------------------------------------------------------

    /** Close a tab, and what comes after that. Ditto asks too, before it throws away what was written. */
    function closeTab(tab, then = () => {}) {
      if (!tab.editor.changed()) {
        remove(tab);
        then();
        return;
      }
      activate(tabs.indexOf(tab));
      dlg.ask(`${t('Do you want to save changes to')} '${tab.name || nameOf(tab.editor.value().text)}'`, [
        { label: t('Yes'), primary: true, action: async () => { if (await save(tab)) { remove(tab); then(); } } },
        { label: t('No'), action: () => { remove(tab); then(); } },
        { label: t('Cancel'), action: () => {} },
      ]);
    }

    /** Close the window: one tab after the other, until one is to stay (Ditto: CloseEdits). */
    function closeAll() {
      if (tabs.length) closeTab(tabs[0], closeAll);
    }

    // ---- keys -----------------------------------------------------------------------------------

    function keydown(e) {
      if (open.asking) return open.asking.keydown(e);
      const key = e.key.toLowerCase();
      const mod = primaryMod(e) && !e.altKey;
      const digit = /^(?:Digit|Numpad)([1-9])$/.exec(e.code || '');
      if (now().editor.keydown(e)) return true;
      if (e.key === 'Escape') closeTab(now());
      else if (mod && key === 's' && e.shiftKey) saveAll();
      else if (mod && key === 's') saveAndSay();
      else if (mod && key === 'n' && !e.shiftKey) add({});
      else if (mod && e.key === 'Enter') saveAndClose();
      else if ((e.ctrlKey || e.metaKey) && e.code === 'Backquote') activate((active + (e.shiftKey ? tabs.length - 1 : 1)) % tabs.length);
      else if (mod && digit && !e.shiftKey && Number(digit[1]) <= tabs.length) activate(Number(digit[1]) - 1);
      else return false;
      e.preventDefault();
      return true;
    }

    // ---- how it looks ---------------------------------------------------------------------------

    function tool(name, title, keys, action) {
      const b = el('button');
      b.type = 'button';
      b.append(icon(name));
      b.title = keys ? `${title} (${keys})` : title;
      b.setAttribute('aria-label', title);
      b.addEventListener('click', action);
      return b;
    }
    const set = (...buttons) => {
      const s = el('span', 'set');
      s.append(...buttons);
      return s;
    };
    const heading = el('h2', null, t('Edit Clip'));
    tools.setAttribute('role', 'group');
    tools.setAttribute('aria-label', t('Edit Clip'));
    // Ditto's toolbar and its order.
    tools.append(
      heading,
      set(tool('new', t('New Clip'), keyName('N'), () => add({}))),
      set(tool('save', t('Save'), keyName('S'), saveAndSay), tool('saveAll', t('Save All'), keyName('S', true), saveAll)),
      set(tool('clipboard', t('Save, Close and place on clipboard'), 'Shift+Esc', saveToClipboard)),
      set(tool('closeTab', t('Close Current Tab'), 'Esc', () => closeTab(now()))),
      set(tool('close', t('Close Window'), '', closeAll)),
    );
    tools.addEventListener('mousedown', (e) => e.preventDefault());
    // The browser undoes what was done last, whichever tab that was in. That one is shown then.
    page.addEventListener('input', (e) => {
      const changed = tabs.findIndex((tab) => tab.editor.node.contains(e.target));
      if (changed >= 0 && changed !== active) activate(changed);
    });
    strip.setAttribute('role', 'tablist');
    strip.addEventListener('keydown', (e) => {
      const by = { ArrowLeft: -1, ArrowRight: 1 }[e.key];
      if (!by) return;
      e.preventDefault();
      activate((active + (D.i18n.direction === 'rtl' ? -by : by) + tabs.length) % tabs.length);
      strip.children[active].focus();
    });
    const update = el('input');
    update.type = 'checkbox';
    const viewer = () => host.settings().viewer || {};
    update.checked = viewer().update_description !== false;
    update.addEventListener('change', () => host.saveSettings({ viewer: { ...viewer(), update_description: update.checked } }));
    const updateLabel = el('label', 'check');
    updateLabel.append(update, t('Update clip description on save?'));
    foot.append(updateLabel, el('span', 'hint', t('{key} saves - Esc cancels', { key: `${isMac ? '⌘' : 'Ctrl+'}Enter` })));
    node.append(tools, strip, page, foot);

    return {
      add,
      focus: () => (open && open.asking ? open.asking : now().editor).focus(),
      /** Open it as a dialog, once there is something in it. */
      show() {
        dlg = host.openDialog({
          body: node,
          full: true,
          buttons: [],
          initialFocus: { focus: () => now() && now().editor.focus() },
          keys: keydown,
          mayClose: () => false,
          onClose: () => {
            open = null;
            host.editing(null);
          },
        });
        host.editing(this);
      },
    };
  }

  /** Edit clips ({ id, name, text, html }), or a new one, which has no id. Those that are open are gone to. */
  function edit(host, clips) {
    const opening = !open;
    if (opening) open = { window: makeWindow(host), asking: null };
    const { window: w } = open;
    for (const clip of clips) w.add(clip);
    if (opening) w.show();
  }

  D.editorTabs = { edit };
})();
