// The formats of a clip in Clip Properties: Ditto's "Copy Formats" with "Delete" and "Selected format
// MD5" (CCopyProperties). popup.js builds the dialog around them.
'use strict';

(function () {
  const D = window.Ditto;
  const { invoke, el, toast, t } = D;

  let ids = 0;

  /**
   * The formats ({ name, size }) of the clip `id`: `node` is for the dialog, and `deleted()` are the
   * names of those that are to go once the properties are saved.
   */
  function section(id, formats) {
    const node = el('div', 'clip-formats');
    const gone = [];
    ids += 1;

    const list = el('select', 'formats');
    list.id = `clip-formats-${ids}`;
    list.multiple = true;
    list.size = 3;
    const label = el('label', 'label', t('Copy Formats'));
    label.htmlFor = list.id;
    for (const { name, size } of [...formats].sort((a, b) => (a.name < b.name ? -1 : 1))) list.append(new Option(`${name}, ${D.formatBytes(size)}`, name));

    const remove = el('button', 'btn', t('Delete'));
    remove.type = 'button';
    const md5 = el('input');
    md5.type = 'text';
    md5.readOnly = true;
    md5.spellcheck = false;
    md5.id = `clip-md5-${ids}`;
    const md5Label = el('label', 'label', t('Selected format MD5'));
    md5Label.htmlFor = md5.id;

    const rows = () => [...list.options];
    const chosen = () => rows().filter((row) => row.selected);
    const choose = (at) => rows().forEach((row, i) => { row.selected = i === at; });

    /** The MD5 of the one that is selected, or of the last of several, as in Ditto. */
    async function showMd5() {
      const row = chosen().pop();
      remove.disabled = !row;
      md5.value = '';
      if (!row) return;
      const sum = await Promise.resolve(invoke('clip_format_md5', { id, name: row.value })).catch(() => null);
      if (chosen().pop() === row) md5.value = sum || '';
    }

    function deleteChosen() {
      const going = chosen();
      if (!going.length) return;
      if (going.length === rows().length) {
        // A clip without anything in it would be of no use to anybody.
        toast('a clip cannot be empty', 'error');
        return;
      }
      const at = rows().indexOf(going[0]);
      for (const row of going) {
        gone.push(row.value);
        row.remove();
      }
      choose(Math.max(0, at - 1));
      showMd5();
    }

    list.addEventListener('change', showMd5);
    remove.addEventListener('click', deleteChosen);
    // Enter presses this button, not the one of the dialog.
    remove.addEventListener('keydown', (e) => { if (e.key === 'Enter') e.stopPropagation(); });

    const line = el('div', 'line');
    line.append(remove, md5Label, md5);
    node.append(label, list, line);
    choose(rows().length - 1);
    showMd5();
    return { node, deleted: () => [...gone] };
  }

  D.clipFormats = { section };
})();
