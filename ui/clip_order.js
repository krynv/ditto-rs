// "Reset Clip Order" in the options (Ditto: the button in its Advanced options with the window
// "Select group to reset clip order" that it opens). The clips of the main list or of one group are
// numbered 1 to n again (clip_order.rs). Nothing that is shown moves. Ditto picks the group in
// its group tree, "-No Group-" first; here it is a list of the groups with the main list first, as
// the quick-paste window's group menu has them.
'use strict';

(function () {
  const D = window.Ditto;
  const { invoke, el, toast, t } = D;

  /** The groups each after its parent, with how deep each one is. */
  function tree(groups) {
    const byParent = new Map();
    for (const g of groups) {
      const key = g.parent_id == null ? 'top' : g.parent_id;
      if (!byParent.has(key)) byParent.set(key, []);
      byParent.get(key).push(g);
    }
    const out = [];
    const seen = new Set();
    const visit = (key, depth) => (byParent.get(key) || []).forEach((g) => {
      if (seen.has(g.id)) return;
      seen.add(g.id);
      out.push({ group: g, depth });
      visit(g.id, depth + 1);
    });
    visit('top', 0);
    return out;
  }

  /** The row of the Database page, in a section made by settings.js's `section`. */
  function section(makeSection) {
    const row = el('div', 'row');
    const name = el('span', 'label', t('Select group to reset clip order'));
    name.id = 'reset-clip-order-label';
    const list = el('select');
    list.setAttribute('aria-labelledby', name.id);
    list.append(new Option(t('All clips'), ''));
    Promise.resolve(invoke('list_groups')).then((groups) => {
      // Spaces that are not run together, so that a group stands under the one it is in.
      for (const { group, depth } of tree(groups || [])) list.append(new Option(`${'   '.repeat(depth)}${group.name}`, String(group.id)));
    }, () => {});
    const button = el('button', 'btn', t('Reset Clip Order'));
    button.addEventListener('click', async () => {
      // As Ditto's wait cursor: nothing else is said, unless something went wrong.
      button.disabled = true;
      try {
        await invoke('reset_clip_order', { group_id: list.value ? Number(list.value) : null });
      } catch (e) {
        toast(String(e), 'error');
      } finally {
        button.disabled = false;
      }
    });
    row.append(name, list, button);
    return makeSection(null, row);
  }

  D.clipOrder = { section, tree };
})();
