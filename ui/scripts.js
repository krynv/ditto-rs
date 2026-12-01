// Scripts (Ditto: "On Copy Scripts" and "On Paste Scripts"): the Options page with its two
// lists, the editor, the test area and the reference, and the entries the ticked paste
// scripts get in the Special Paste menu. The scripts themselves run in the backend.
'use strict';

(function () {
  const D = window.Ditto;
  const { invoke, listen, el, t, tn } = D;
  const { mark } = D.i18n;

  /** Ditto's Special Paste menu has room for this many scripts; so has each list. */
  const MAX_SCRIPTS = 100;
  // Translated where it is shown.
  const NO_NAME = mark('Script without a name');

  // ---- the Special Paste menu ------------------------------------------------------------

  /** Ditto's wording for a paste script in the menu: "(name) - description", or the name. */
  function menuLabel(script) {
    const name = (script.name || '').trim() || t(NO_NAME);
    return (script.description || '').trim() ? `(${name}) - ${script.description}` : name;
  }

  /** What the ticked paste scripts add to the end of Special Paste: a separator and one
   *  entry each, or nothing. `run(guid)` pastes through the script. */
  function pasteItems(settings, run, keys = () => '') {
    const list = ((settings && settings.scripts && settings.scripts.on_paste) || []).filter((script) => script && script.active);
    return list.length ? ['-', ...list.map((script) => ({ label: menuLabel(script), shortcut: keys(`paste_script:${script.guid}`), action: () => run(script.guid) }))] : [];
  }

  // ---- the Options page ------------------------------------------------------------------

  // The names and the leads are translated where they are shown.
  const LISTS = {
    on_copy: {
      tab: mark('On Copy Scripts'),
      lead: mark('Every copy goes through the ticked scripts, from the top of the list down, before it is saved. The first script to return true stops the copy from being saved.'),
    },
    on_paste: {
      tab: mark('On Paste Scripts'),
      lead: mark('A ticked script is listed at the end of the Special Paste menu and runs when you choose it there, on what is about to be pasted. Returning true cancels the paste.'),
    },
  };

  // What the page remembers while the Options window is open, also when it is drawn again.
  const view = {
    list: 'on_copy',
    selected: { on_copy: null, on_paste: null },
    sample: { input: '', app: '', title: '', html: false, rtf: false, image: false, files: false },
    outcome: {}, // guid -> the result of the last Run
    checks: {}, // guid -> null (the text can be read) or the error that stops it
    status: {}, // guid -> the last run for a real copy or paste
    reference: undefined, // undefined: not asked yet; null: this backend has none
    groups: [],
    referenceOpen: false,
    live: null, // the page that is on screen
  };

  function newGuid() {
    if (window.crypto && typeof window.crypto.randomUUID === 'function') return window.crypto.randomUUID();
    const hex = (count) => Array.from({ length: count }, () => Math.floor(Math.random() * 16).toString(16)).join('');
    return `${hex(8)}-${hex(4)}-4${hex(3)}-${'89ab'[Math.floor(Math.random() * 4)]}${hex(3)}-${hex(12)}`;
  }

  /** A backend command that may be missing (an older Ditto-RS, the website's demo). */
  async function ask(command, args) {
    try {
      return { ok: true, value: await invoke(command, args) };
    } catch (e) {
      return { ok: false, problem: String(e) };
    }
  }

  const errorText = (error) => (error && error.line
    ? t('line {line}, column {column}: {message}', { line: error.line, column: error.column, message: error.message })
    : (error && error.message) || t('unknown error'));

  /** Where line `line`, column `column` (both from 1, in characters) is in `text`. */
  function offsetOf(text, line, column) {
    let start = 0;
    for (let n = 1; n < line; n++) {
      const next = text.indexOf('\n', start);
      if (next < 0) return text.length;
      start = next + 1;
    }
    let end = text.indexOf('\n', start);
    if (end < 0) end = text.length;
    // A character outside the basic plane is one column and two units of a JavaScript string.
    let offset = start;
    let seen = 1;
    for (const character of text.slice(start, end)) {
      if (seen >= column) break;
      offset += character.length;
      seen += 1;
    }
    return offset;
  }

  function caretOf(text, offset) {
    const before = text.slice(0, offset);
    const lineStart = before.lastIndexOf('\n') + 1;
    return { line: before.split('\n').length, column: [...before.slice(lineStart)].length + 1 };
  }

  /** The element under `root` whose data-`name` is `value`, whatever characters the value has
   *  (the identity of a script comes from the settings file). */
  function find(root, name, value) {
    return [...root.querySelectorAll(`[data-${name}]`)].find((node) => node.dataset[name] === String(value)) || null;
  }

  let ids = 0;
  /** A labelled control: `<label>` and the control tied to it. */
  function labelled(text, control, className) {
    ids += 1;
    control.id = control.id || `script-field-${ids}`;
    const label = el('label', className || null, text);
    label.htmlFor = control.id;
    return label;
  }

  function page(ctx) {
    const root = el('div', 'scripts');
    const stored = ctx.draft.scripts;
    // Settings from an older Ditto-RS have no scripts; nothing is written back until one is made.
    const scripts = stored && typeof stored === 'object' ? stored : { on_copy: [], on_paste: [] };
    for (const key of Object.keys(LISTS)) if (!Array.isArray(scripts[key])) scripts[key] = [];
    const commit = () => ctx.changed('scripts', scripts);

    const list = () => scripts[view.list];
    const current = () => list().find((script) => script.guid === view.selected[view.list]) || list()[0] || null;
    const nameOf = (script) => (script.name || '').trim() || t(NO_NAME);
    const groupName = (id) => {
      const group = view.groups.find((g) => g.id === id);
      return group ? t('{name} (number {id})', { name: group.name, id }) : t('number {id}', { id });
    };

    // ---- what is known about a script without opening it ----

    function stateOf(script) {
      const mistake = view.checks[script.guid];
      if (mistake) return { text: t('Error on line {line}', { line: mistake.line }), bad: true };
      const last = view.status[script.guid];
      if (last && last.result === 'failed') return { text: t('Failed on its last run'), bad: true };
      if (!script.active) return { text: t('Not active'), bad: false };
      return { text: '', bad: false };
    }

    function showState(script) {
      const node = find(root, 'state', script.guid);
      if (!node) return;
      const state = stateOf(script);
      node.textContent = state.text;
      node.classList.toggle('bad', state.bad);
    }

    let checkTimer = null;
    async function check(script) {
      const source = script.script || '';
      const answer = await ask('check_script', { source });
      if (!answer.ok) return;
      // The text may have changed while the answer was on its way.
      if ((script.script || '') !== source) return;
      view.checks[script.guid] = answer.value || null;
      if (!root.isConnected) return;
      showState(script);
      if (current() === script) showCheck(script);
    }
    function checkSoon(script) {
      clearTimeout(checkTimer);
      checkTimer = setTimeout(() => check(script), 350);
    }

    // ---- the two lists ----

    function tabs() {
      const bar = el('div', 'script-tabs');
      bar.setAttribute('role', 'tablist');
      bar.setAttribute('aria-label', t('Kind of script'));
      const keys = Object.keys(LISTS);
      for (const key of keys) {
        const tab = el('button', 'script-tab', `${t(LISTS[key].tab)} (${scripts[key].length})`);
        tab.type = 'button';
        tab.id = `script-tab-${key}`;
        tab.dataset.key = `tab-${key}`;
        tab.setAttribute('role', 'tab');
        tab.setAttribute('aria-controls', 'script-panel');
        tab.setAttribute('aria-selected', String(view.list === key));
        tab.tabIndex = view.list === key ? 0 : -1;
        const show = (which) => {
          view.list = which;
          draw(`tab-${which}`);
        };
        tab.addEventListener('click', () => show(key));
        tab.addEventListener('keydown', (e) => {
          if (e.key !== 'ArrowLeft' && e.key !== 'ArrowRight') return;
          e.preventDefault();
          show(keys[(keys.indexOf(key) + (e.key === 'ArrowRight' ? 1 : keys.length - 1)) % keys.length]);
        });
        bar.append(tab);
      }
      return bar;
    }

    function row(script) {
      const selected = current() === script;
      const item = el('div', `script-row${selected ? ' selected' : ''}`);
      item.setAttribute('role', 'listitem');
      const tick = el('input');
      tick.type = 'checkbox';
      tick.checked = !!script.active;
      tick.title = t('Active');
      tick.dataset.key = `tick-${script.guid}`;
      tick.setAttribute('aria-label', `${t('Active')}: ${nameOf(script)}`);
      tick.addEventListener('change', () => {
        script.active = tick.checked;
        commit();
        draw(`tick-${script.guid}`);
      });
      const pick = el('button', 'script-pick');
      pick.type = 'button';
      pick.dataset.key = `pick-${script.guid}`;
      pick.setAttribute('aria-current', String(selected));
      pick.append(el('span', 'script-name', nameOf(script)));
      pick.append(el('span', 'script-about', (script.description || '').trim()));
      const choose = (which) => {
        view.selected[view.list] = which.guid;
        draw(`pick-${which.guid}`);
      };
      pick.addEventListener('click', () => choose(script));
      pick.addEventListener('keydown', (e) => {
        if (e.key !== 'ArrowUp' && e.key !== 'ArrowDown') return;
        e.preventDefault();
        const next = list()[list().indexOf(script) + (e.key === 'ArrowDown' ? 1 : -1)];
        if (next) choose(next);
      });
      const state = stateOf(script);
      const note = el('span', `script-state${state.bad ? ' bad' : ''}`, state.text);
      note.dataset.state = script.guid;
      item.append(tick, pick, note);
      return item;
    }

    function add(from, key) {
      const where = key || view.list;
      if (scripts[where].length >= MAX_SCRIPTS) return;
      // As in Ditto: a new script is called "New Script" and is active.
      const script = { active: true, name: from.name || t('New Script'), description: from.description || '', script: from.script || '', guid: newGuid(), version: '1.0.0.0' };
      scripts[where].push(script);
      view.list = where;
      view.selected[where] = script.guid;
      commit();
      draw('name');
      const name = find(root, 'key', 'name');
      if (name) name.select();
      check(script);
    }

    function remove() {
      const script = current();
      if (!script) return;
      const index = list().indexOf(script);
      list().splice(index, 1);
      delete view.outcome[script.guid];
      delete view.checks[script.guid];
      // As in Ditto, the script that takes its place is selected, or the one before it.
      const next = list()[index] || list()[index - 1] || null;
      view.selected[view.list] = next ? next.guid : null;
      commit();
      draw(next ? `pick-${next.guid}` : 'add');
    }

    function move(by) {
      const script = current();
      const index = list().indexOf(script);
      const to = index + by;
      if (!script || to < 0 || to >= list().length) return;
      list().splice(index, 1);
      list().splice(to, 0, script);
      commit();
      draw(by < 0 ? 'up' : 'down');
    }

    function listSection() {
      const info = LISTS[view.list];
      // A short list is shown whole; only a long one scrolls inside the page.
      const rows = el('div', `script-list${list().length > 8 ? ' long' : ''}`);
      rows.setAttribute('role', 'list');
      rows.setAttribute('aria-label', t(info.tab));
      list().forEach((script) => rows.append(row(script)));
      if (!list().length) rows.append(el('p', 'hint', t('There are no scripts in this list yet. Add one or start from an example in the reference below.')));

      const index = list().indexOf(current());
      const bar = el('div', 'buttons');
      const button = (label, key, enabled, action) => {
        const b = el('button', 'btn', label);
        b.type = 'button';
        b.dataset.key = key;
        b.disabled = !enabled;
        b.addEventListener('click', action);
        bar.append(b);
      };
      button(t('Add'), 'add', list().length < MAX_SCRIPTS, () => add({}));
      button(t('Delete'), 'delete', index >= 0, remove);
      button(t('Move Up'), 'up', index > 0, () => move(-1));
      button(t('Move Down'), 'down', index >= 0 && index < list().length - 1, () => move(1));
      const box = ctx.section(null, el('p', 'hint', t(info.lead)), rows, bar);
      if (list().length >= MAX_SCRIPTS) box.append(el('p', 'hint', t('A list holds {count} scripts at most.', { count: MAX_SCRIPTS })));
      return box;
    }

    // ---- the editor ----

    let showCheck = () => {};

    function field(label, key, value, onInput) {
      const line = el('div', 'script-field');
      const input = el('input');
      input.type = 'text';
      input.value = value || '';
      input.spellcheck = false;
      input.dataset.key = key;
      input.addEventListener('input', () => onInput(input.value));
      line.append(labelled(label, input), input);
      return line;
    }

    /** Type `text` at the caret, in a way the field's own undo knows about where it can. */
    function typeInto(area, text) {
      area.focus();
      let done = false;
      try {
        done = document.execCommand('insertText', false, text);
      } catch (e) {
        done = false;
      }
      if (!done) {
        area.setRangeText(text, area.selectionStart, area.selectionEnd, 'end');
        area.dispatchEvent(new Event('input', { bubbles: true }));
      }
    }

    function goTo(area, line, column) {
      const start = offsetOf(area.value, line, column);
      let end = area.value.indexOf('\n', start);
      if (end < 0) end = area.value.length;
      area.focus();
      area.setSelectionRange(start, Math.max(end, start));
      // Bring the line into view: a few lines above it at the top of the field.
      const height = parseFloat(getComputedStyle(area).lineHeight) || 18;
      area.scrollTop = Math.max(0, (line - 4) * height);
    }

    function editorSection(script) {
      const relabel = () => {
        const rowNode = find(root, 'key', `pick-${script.guid}`);
        if (rowNode) {
          rowNode.querySelector('.script-name').textContent = nameOf(script);
          rowNode.querySelector('.script-about').textContent = (script.description || '').trim();
        }
        const tick = find(root, 'key', `tick-${script.guid}`);
        if (tick) tick.setAttribute('aria-label', `${t('Active')}: ${nameOf(script)}`);
      };
      const name = field(t('Name'), 'name', script.name, (value) => {
        script.name = value;
        commit();
        relabel();
      });
      const about = field(t('Description'), 'description', script.description, (value) => {
        script.description = value;
        commit();
        relabel();
      });

      const activeLine = el('div', 'script-field');
      const activeLabel = el('label', 'check');
      const active = el('input');
      active.type = 'checkbox';
      active.checked = !!script.active;
      active.dataset.key = 'active';
      active.addEventListener('change', () => {
        script.active = active.checked;
        commit();
        draw('active');
      });
      activeLabel.append(active, t('Active'));
      activeLine.append(activeLabel);

      const code = el('textarea', 'script-code');
      code.dataset.key = 'code';
      code.value = script.script || '';
      // A script opens at its first line, not at its end.
      code.setSelectionRange(0, 0);
      code.rows = 14;
      code.wrap = 'off';
      code.spellcheck = false;
      for (const off of ['autocapitalize', 'autocomplete', 'autocorrect']) code.setAttribute(off, 'off');
      const codeLabel = labelled(t('Script'), code, 'script-label');
      const help = el('p', 'hint', t('Every script must return true or false. Return true to cancel saving the copy or to cancel the paste. The Tab key types a tab here: to move on with the keyboard, press Esc and then Tab.'));
      help.id = `${code.id}-help`;
      const status = el('div', 'script-status');
      const found = el('div', 'script-found');
      found.id = `${code.id}-found`;
      found.setAttribute('role', 'status');
      const caret = el('span', 'script-caret');
      status.append(found, caret);
      code.setAttribute('aria-describedby', `${help.id} ${found.id}`);

      const showCaret = () => {
        const at = caretOf(code.value, code.selectionStart);
        caret.textContent = t('Line {line}, column {column}', { line: at.line, column: at.column });
      };
      showCheck = (which) => {
        if (which !== script) return;
        const mistake = view.checks[script.guid];
        found.textContent = '';
        if (mistake === undefined) return;
        if (!mistake) {
          found.append(el('span', null, t('No errors found in the text of the script.')));
          return;
        }
        found.append(el('span', 'script-bad', t('Error at {where}', { where: errorText(mistake) })));
        const go = el('button', 'btn', t('Go to line {line}', { line: mistake.line }));
        go.type = 'button';
        go.addEventListener('click', () => goTo(code, mistake.line, mistake.column));
        found.append(go);
      };

      // After Esc the next Tab leaves the field instead of typing a tab.
      let leaving = false;
      code.addEventListener('keydown', (e) => {
        if (e.key === 'Escape') {
          leaving = true;
          return;
        }
        if (e.key === 'Tab' && !e.shiftKey && !e.ctrlKey && !e.metaKey && !e.altKey && !leaving) {
          e.preventDefault();
          typeInto(code, '\t');
        }
        if (!['Shift', 'Control', 'Alt', 'Meta'].includes(e.key)) leaving = false;
      });
      code.addEventListener('blur', () => { leaving = false; });
      code.addEventListener('input', () => {
        script.script = code.value;
        commit();
        showCaret();
        checkSoon(script);
      });
      for (const event of ['keyup', 'click', 'focus', 'select']) code.addEventListener(event, showCaret);
      showCaret();

      showCheck(script);
      return ctx.section(t('Script'), name, about, activeLine, codeLabel, code, status, help, lastRun(script));
    }

    function printed(title, text) {
      const frag = document.createDocumentFragment();
      const pre = el('pre', 'script-pre', text);
      pre.tabIndex = 0;
      pre.setAttribute('aria-label', title);
      frag.append(el('p', 'script-caption', title), pre);
      return frag;
    }

    function lastRun(script) {
      const box = el('div', 'script-last');
      box.dataset.last = script.guid;
      const last = view.status[script.guid];
      if (!last) {
        box.append(el('p', 'hint', t('This script has not run since Ditto-RS started.')));
        return box;
      }
      const paste = last.on === 'paste';
      let how;
      if (last.result === 'continue') how = t('It returned false.');
      else if (last.result === 'cancel') how = paste ? t('It returned true: the paste was cancelled.') : t('It returned true: the copy was not saved.');
      else if (last.result === 'not_boolean') how = t('It ended with {found}, not with true or false, so nothing was cancelled.', { found: last.found });
      else if (paste) how = t('It failed at {where}. The paste went ahead unchanged.', { where: errorText(last.error) });
      else how = t('It failed at {where}. The copy went ahead unchanged.', { where: errorText(last.error) });
      // Two sentences, each translated as a whole: when it ran and for what, then how it went.
      const when = new Date(last.at).toLocaleString();
      const ran = paste ? t('Last run: {when}, for a paste.', { when }) : t('Last run: {when}, for a copy.', { when });
      box.append(el('p', last.result === 'failed' ? 'script-bad' : 'hint', `${ran} ${how}`));
      if (last.output) box.append(printed(t('Printed by the script'), last.output));
      return box;
    }

    // ---- trying a script out ----

    function showOutcome(script, out) {
      const report = view.outcome[script.guid];
      out.textContent = '';
      if (report === undefined) {
        out.append(el('p', 'hint', t('Run tries the script on the sample. Nothing is copied, pasted or saved.')));
        return;
      }
      if (!report || report.problem) {
        out.append(el('p', 'script-bad', t('The script could not be tried: {problem}', { problem: report ? report.problem : t('this version of Ditto-RS does not run scripts') })));
        return;
      }
      const paste = view.list === 'on_paste';
      const failed = report.result === 'failed';
      let head;
      if (report.result === 'continue') head = paste ? t('Returned false: the paste would go ahead.') : t('Returned false: the copy would be saved.');
      else if (report.result === 'cancel') head = paste ? t('Returned true: the paste would be cancelled.') : t('Returned true: the copy would not be saved.');
      else if (report.result === 'not_boolean') head = t('Ended with {found}, not with true or false, so nothing would be cancelled. End the script with return false or return true.', { found: report.found });
      else head = t('Failed at {where}', { where: errorText(report.error) });
      out.append(el('p', failed || report.result === 'not_boolean' ? 'script-bad' : 'script-good', head));
      if (failed && report.error && report.error.line) {
        const code = find(root, 'key', 'code');
        const go = el('button', 'btn', t('Go to line {line}', { line: report.error.line }));
        go.type = 'button';
        go.addEventListener('click', () => code && goTo(code, report.error.line, report.error.column));
        out.append(go, el('p', 'hint', t('A script that fails changes nothing: the clip stays as it was.')));
      }
      if (!failed) {
        if (report.text === null || report.text === undefined) out.append(el('p', null, t('The clip has no text.')));
        else out.append(printed(t('Text of the clip after the script'), report.text));
        const before = (report.formats_before || []).join(', ');
        const after = (report.formats || []).join(', ') || t('none');
        out.append(el('p', null, before === after ? t('Formats: {formats}', { formats: after }) : t('Formats: {formats} - before the script: {before}', { formats: after, before: before || t('none') })));
        if (report.group_id !== null && report.group_id !== undefined) out.append(el('p', null, t('Filed in the group {group}', { group: groupName(report.group_id) })));
        // Whole sentences, so that each can be translated as one.
        const sticky = { top: t('Saved as the top sticky clip'), last: t('Saved as the last sticky clip'), replace_top: t('Saved in place of the top sticky clip') }[report.sticky];
        if (sticky) out.append(el('p', null, sticky));
      }
      if (report.output) out.append(printed(t('Printed by the script'), report.output));
      out.append(el('p', 'hint', t('{steps} steps in {millis} ms.', { steps: D.i18n.number(report.steps || 0), millis: report.millis || 0 })));
    }

    function testSection(script) {
      const paste = view.list === 'on_paste';
      const sample = view.sample;
      const input = el('textarea', 'script-sample');
      input.rows = 3;
      input.spellcheck = false;
      input.dataset.key = 'sample';
      input.value = sample.input;
      input.addEventListener('input', () => { sample.input = input.value; });
      const inputLabel = labelled(t('Sample Input'), input, 'script-label');

      const where = el('div');
      if (paste) {
        where.append(el('p', 'hint', t('As in Ditto, a paste script is not told which app or window it pastes into.')));
      } else {
        const one = (label, key, hint) => {
          const line = field(label, `sample-${key}`, sample[key], (value) => { sample[key] = value; });
          line.querySelector('input').placeholder = hint;
          return line;
        };
        where.append(one(t('App name'), 'app', 'chrome.exe, safari, firefox'), one(t('App title'), 'title', t('The title of the window')));
      }

      const also = el('div', 'chips');
      also.setAttribute('role', 'group');
      also.setAttribute('aria-label', t('Other formats of the sample clip'));
      for (const [key, label] of [['html', 'HTML'], ['rtf', t('Rich text')], ['image', t('A picture')], ['files', t('Files')]]) {
        const lab = el('label', 'check');
        const box = el('input');
        box.type = 'checkbox';
        box.checked = !!sample[key];
        box.dataset.key = `sample-${key}`;
        box.addEventListener('change', () => { sample[key] = box.checked; });
        lab.append(box, label);
        also.append(lab);
      }

      const out = el('div', 'script-output');
      out.setAttribute('role', 'status');
      out.setAttribute('aria-label', t('Sample Output'));
      const run = el('button', 'btn primary', t('Run'));
      run.type = 'button';
      run.dataset.key = 'run';
      run.addEventListener('click', async () => {
        run.disabled = true;
        out.textContent = '';
        out.append(el('p', 'hint', t('Running…')));
        const answer = await ask('test_script', { source: script.script || '', sample: { ...sample, paste } });
        view.outcome[script.guid] = answer.ok ? answer.value || null : { problem: answer.problem };
        run.disabled = false;
        if (out.isConnected) showOutcome(script, out);
      });
      const bar = el('div', 'buttons');
      bar.append(run);
      showOutcome(script, out);
      return ctx.section(t('Test'), inputLabel, input, where, el('p', 'hint', t('The sample clip also has:')), also, bar, el('p', 'script-caption', t('Sample Output')), out);
    }

    // ---- the reference ----

    function entries(title, list) {
      const frag = document.createDocumentFragment();
      if (!list || !list.length) return frag;
      const table = el('dl', 'script-ref');
      for (const entry of list) table.append(el('dt', null, entry.call), el('dd', null, t(entry.does)));
      frag.append(el('h3', null, title), table);
      return frag;
    }

    function referenceSection() {
      const box = el('details', 'section script-reference');
      box.open = view.referenceOpen;
      box.addEventListener('toggle', () => { view.referenceOpen = box.open; });
      const summary = el('summary', null, t('Reference and examples'));
      summary.dataset.key = 'reference';
      box.append(summary);
      const reference = view.reference;
      if (!reference) {
        box.append(el('p', 'hint', reference === null ? t('This version of Ditto-RS has no reference for scripts.') : t('Loading…')));
        return box;
      }
      box.append(el('p', 'hint', t('Scripts are written in ChaiScript (chaiscript.com), the language of Ditto\'s own scripts. Scripts made for Ditto run here too, apart from a few seldom used parts of the language. Ditto\'s examples are at github.com/sabrogden/Ditto/wiki/Scripting.')));
      box.append(entries(t('The clip'), reference.clip), entries(t('Format names'), reference.formats));
      box.append(el('p', 'hint', t('Formats added under "Supported types" go by their own names.')));

      box.append(el('h3', null, t('Groups')));
      if (view.groups.length) {
        const groups = el('dl', 'script-ref');
        for (const group of view.groups) groups.append(el('dt', null, `clip.SetParentId(${group.id})`), el('dd', null, t('Files the clip in the group {name}.', { name: group.name })));
        box.append(groups);
      } else {
        box.append(el('p', 'hint', t('There are no groups yet. clip.SetParentId takes the number of a group, which is listed here once there is one.')));
      }

      box.append(entries(t('The language'), reference.language), entries(t('Text'), reference.text), entries(t('Lists and maps'), reference.containers), entries(t('Regular expressions'), reference.regex));

      const limits = reference.limits;
      if (limits) {
        box.append(el('h3', null, t('Limits')));
        box.append(el('p', 'hint', tn(
          'A script is stopped when it runs for longer than {seconds} second or {steps} steps, calls functions more than {depth} deep or needs more than {megabytes} MB. The copy or paste then goes ahead unchanged. A script cannot reach files, the network or other programs.',
          'A script is stopped when it runs for longer than {seconds} seconds or {steps} steps, calls functions more than {depth} deep or needs more than {megabytes} MB. The copy or paste then goes ahead unchanged. A script cannot reach files, the network or other programs.',
          limits.max_millis / 1000,
          { seconds: D.i18n.number(limits.max_millis / 1000), steps: D.i18n.number(limits.max_steps), depth: limits.max_call_depth, megabytes: Math.round(limits.max_memory_bytes / 1048576) },
        )));
      }

      if (reference.examples && reference.examples.length) {
        box.append(el('h3', null, t('Examples')));
        for (const example of reference.examples) {
          const title = t(example.title);
          const one = el('div', 'script-example');
          const where = example.paste ? 'on_paste' : 'on_copy';
          const use = el('button', 'btn', example.paste ? t('Add to On Paste Scripts') : t('Add to On Copy Scripts'));
          use.type = 'button';
          use.disabled = scripts[where].length >= MAX_SCRIPTS;
          use.setAttribute('aria-label', `${use.textContent}: ${title}`);
          use.addEventListener('click', () => add({ name: title, script: example.script }, where));
          const pre = el('pre', 'script-pre', example.script);
          pre.tabIndex = 0;
          pre.setAttribute('aria-label', t('Example: {title}', { title }));
          one.append(el('p', 'script-caption', title), pre, use);
          box.append(one);
        }
      }
      return box;
    }

    // ---- drawing ----

    function draw(focusKey) {
      const script = current();
      if (script) view.selected[view.list] = script.guid;
      root.textContent = '';
      const panel = el('div', 'script-panel');
      panel.id = 'script-panel';
      panel.setAttribute('role', 'tabpanel');
      panel.setAttribute('aria-labelledby', `script-tab-${view.list}`);
      panel.append(listSection());
      if (script) panel.append(editorSection(script), testSection(script));
      root.append(tabs(), panel, referenceSection());
      if (!focusKey) return;
      let target = find(root, 'key', focusKey);
      // A button that has just switched itself off hands the keyboard to the selected script.
      if (!target || target.disabled) target = (script && find(root, 'key', `pick-${script.guid}`)) || find(root, 'key', 'add');
      if (target) target.focus();
    }

    /** Redraw what depends on the runs of real copies and pastes, without touching the fields. */
    function showRuns() {
      for (const script of scripts.on_copy.concat(scripts.on_paste)) showState(script);
      const script = current();
      const old = script && find(root, 'last', script.guid);
      if (old) old.replaceWith(lastRun(script));
    }

    async function loadRuns() {
      const answer = await ask('script_status');
      if (!answer.ok || !answer.value) return;
      view.status = answer.value;
      if (root.isConnected) showRuns();
    }

    async function loadOnce() {
      const [reference, groups] = await Promise.all([view.reference === undefined ? ask('script_reference') : null, ask('list_groups')]);
      if (reference) view.reference = reference.ok && reference.value ? reference.value : null;
      if (groups.ok && Array.isArray(groups.value)) view.groups = groups.value;
      if (!root.isConnected) return;
      const old = root.querySelector('.script-reference');
      if (old) old.replaceWith(referenceSection());
    }

    // When the page is drawn again (after Save, say), the keyboard stays where it was.
    const active = document.activeElement;
    const keep = active && active.closest && active.closest('.scripts') && active.dataset ? { key: active.dataset.key, start: active.selectionStart, end: active.selectionEnd, top: active.scrollTop } : null;
    draw();
    if (keep && keep.key) {
      setTimeout(() => {
        const node = root.isConnected && find(root, 'key', keep.key);
        if (!node || node.disabled) return;
        node.focus();
        if (typeof keep.start === 'number' && node.setSelectionRange) {
          try {
            node.setSelectionRange(keep.start, keep.end);
          } catch (e) {
            // Not a field with a caret.
          }
          node.scrollTop = keep.top || 0;
        }
      }, 0);
    }

    view.live = { root, loadRuns };
    loadRuns();
    loadOnce();
    // The errors in every script show in the lists, also for scripts that are not open.
    for (const script of scripts.on_copy.concat(scripts.on_paste)) if (view.checks[script.guid] === undefined) check(script);

    return [ctx.header(t('Scripts'), t('Small programs that look at a clip as it is copied or pasted, change it or cancel it.')), root];
  }

  // A script ran for a real copy or paste: show how it went if the page is open.
  if (window.__TAURI__ && window.__TAURI__.event) {
    Promise.resolve(listen('scripts-ran', () => {
      if (view.live && view.live.root.isConnected) view.live.loadRuns();
    })).catch(() => {});
  }

  D.scripts = { page, pasteItems, menuLabel, MAX_SCRIPTS };
})();
