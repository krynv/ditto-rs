// The window that lists the global hot keys, the app's own and those of clips and groups, and says
// which of them could be registered (Ditto: "Global Hot Keys", GlobalClips.cpp).
'use strict';

(function () {
  const D = window.Ditto;
  const { invoke, listen, isMac, el, t } = D;
  const $ = (id) => document.getElementById(id);

  /** The list as a table, in the order the app has it. */
  function table(hotkeys) {
    const node = el('table');
    const head = el('thead');
    const titles = el('tr');
    for (const title of [t('Description'), t('Hot Key'), t('Registered')]) {
      const cell = el('th', null, title);
      cell.scope = 'col';
      titles.append(cell);
    }
    head.append(titles);
    const body = el('tbody');
    for (const { description, accelerator, registered } of hotkeys) {
      const row = el('tr');
      const key = el('td');
      key.append(el('kbd', null, D.prettyAccelerator(accelerator)));
      row.append(el('td', null, description), key, el('td', registered ? null : 'failed', registered ? t('Yes') : t('Error')));
      body.append(row);
    }
    node.append(head, body);
    return node;
  }

  let last = '';
  /** Ask for the list and draw it, if it is another one or is to be drawn anyway. */
  async function refresh(anyway = false) {
    const hotkeys = (await invoke('global_hotkeys_list').catch(() => null)) || [];
    const now = JSON.stringify(hotkeys);
    if (now === last && !anyway) return;
    last = now;
    $('rows').replaceChildren(table(hotkeys));
  }

  const close = () => Promise.resolve(invoke('global_hotkeys_close')).catch(() => {});

  async function init() {
    $('close').addEventListener('click', close);
    document.addEventListener('keydown', (e) => {
      if (e.key === 'Escape' || ((isMac ? e.metaKey : e.ctrlKey) && !e.altKey && e.key.toLowerCase() === 'w')) {
        e.preventDefault();
        close();
      }
    });
    // Hot keys are set in the options and in the properties of clips and groups.
    for (const event of ['clips-changed', 'groups-changed', 'hotkeys-changed']) listen(event, () => refresh());
    listen('settings-changed', async (e) => {
      if (!e.payload) return;
      D.applyAppearance(e.payload);
      await D.setLanguage(e.payload.language);
      refresh();
    });
    D.i18n.onChange(() => refresh(true));
    const settings = await invoke('get_settings').catch(() => null);
    if (settings) {
      D.applyAppearance(settings);
      await D.setLanguage(settings.language);
    }
    await refresh(true);
    $('close').focus();
  }

  D.globalHotkeys = { table };
  if ($('global-hotkeys')) init().catch(() => {});
})();
