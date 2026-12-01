// The window that shows how far it has got while copied files are fetched from another computer
// (Ditto: CFileTransferProgressDlg): a line that says what is going on, a bar for all the files
// and one for the file that is arriving. Closing it ends the fetch. The fetching is done by the
// app (app/src/remote_files.rs); this draws what it is told.
'use strict';

(function () {
  const D = window.Ditto;
  const { invoke, listen, isMac, formatBytes, t } = D;

  const share = (part, whole) => (whole > 0 ? Math.min(1, Math.max(0, part / whole)) : 0);

  /**
   * A value that does not change which way the words around it run: in Hebrew, "3.0 GB" would
   * otherwise turn its line around.
   */
  const isolated = (text) => `\u2068${text}\u2069`;

  /**
   * What the window shows for a view of the app's: the words (Ditto's own) and how far the two
   * bars are, as shares of 1. `bars` is null when the fetch is over and only words are left.
   */
  function describe(view) {
    const v = view || {};
    const place = { name: v.computer || '', address: v.address || '' };
    switch (v.phase) {
      case 'over':
        return { message: v.message || '', failed: !!v.failed, bars: null, name: '', size: '', button: t('Close') };
      case 'copying':
        return {
          message: t('Copying File {number} of {count}', { number: v.number, count: v.count }),
          failed: false,
          // As in Ditto, the bar for all files moves on when a file begins.
          bars: { all: share(v.number, v.count), one: v.size > 0 ? share(v.done, v.size) : 1 },
          name: t('Copying {file}', { file: isolated(v.file || '') }),
          size: t('{count} of {max}', { count: isolated(formatBytes(v.done || 0)), max: isolated(formatBytes(v.size || 0)) }),
          button: t('Cancel'),
        };
      case 'requesting':
        return { message: t('Requesting Files from {name} ({address})', place), failed: false, bars: { all: 0, one: 0 }, name: '', size: '', button: t('Cancel') };
      default:
        // Nothing is known yet when the window is quicker than the app.
        return { message: place.name ? t('Opening Connection to {name} ({address})', place) : '', failed: false, bars: { all: 0, one: 0 }, name: '', size: '', button: t('Cancel') };
    }
  }

  const $ = (id) => document.getElementById(id);
  let last = null;

  function draw(view) {
    last = view;
    const shown = describe(view);
    const set = (id, text) => { if ($(id).textContent !== text) $(id).textContent = text; };
    set('message', shown.message);
    set('name', shown.name);
    set('size', shown.size);
    set('stop', shown.button);
    $('message').classList.toggle('failed', shown.failed);
    $('bars').hidden = !shown.bars;
    if (shown.bars) {
      $('all').value = shown.bars.all;
      $('one').value = shown.bars.one;
    }
  }

  /** "Cancel", or "Close" when it is over: the app closes the window. */
  const stop = () => invoke('remote_files_cancel').catch(() => {});

  async function init() {
    $('stop').addEventListener('click', stop);
    document.addEventListener('keydown', (e) => {
      if (e.key === 'Escape' || ((isMac ? e.metaKey : e.ctrlKey) && !e.altKey && e.key.toLowerCase() === 'w')) {
        e.preventDefault();
        stop();
      }
    });
    draw(null);
    Promise.all([
      listen('remote-files-view', (e) => draw(e.payload)),
      listen('settings-changed', async (e) => {
        if (!e.payload) return;
        D.applyAppearance(e.payload);
        await D.setLanguage(e.payload.language);
      }),
    ]).catch(() => {});
    D.i18n.onChange(() => draw(last));
    try {
      const settings = await invoke('get_settings');
      if (settings) {
        D.applyAppearance(settings);
        await D.setLanguage(settings.language);
      }
    } catch (e) {
      /* the look and the language are extras */
    }
    // What was said before the window could listen.
    const view = await invoke('remote_files_view').catch(() => null);
    if (view) draw(view);
    $('stop').focus();
  }

  D.transfer = { describe };
  if ($('transfer')) init().catch(() => {});
})();
