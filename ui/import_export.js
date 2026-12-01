// Import and export of single clips: Ditto's "Import/Export" submenu of the clip menu, and "Import
// Clip(s)" beside "New Clip" in its other menus. The app does the work (import_export.rs): it asks
// for the file and says how it went. popup.js only calls in here.
'use strict';

(function () {
  const D = window.Ditto;
  const { invoke, toast, t } = D;

  /**
   * Run a command of the app. It answers with how it went ({ text, error }) while this window is
   * there to show it. With nothing, the app has said so itself or there is nothing to say.
   */
  async function run(command, args) {
    try {
      const outcome = await invoke(command, args);
      if (outcome && outcome.text) toast(outcome.text, outcome.error ? 'error' : undefined);
    } catch (e) {
      toast(String(e), 'error');
    }
  }

  /** "Import Clip(s)": ask for a file that was exported and add its clips to the history. */
  const importClips = () => run('import_clips');
  /** "Export Clip(s)": ask for a file and write the clips to it (their ids, in list order). */
  const exportClips = (ids) => run('export_clips', { ids });

  // `keys` is what a menu shows for the shortcut of a command.
  const importItem = (keys = () => '') => ({ label: t('Import Clip(s)'), shortcut: keys('import_clips'), action: importClips });

  /** Ditto's "Import/Export" submenu, for the selected clips. clip_tools.js has `more` in it. */
  const menu = (ids, keys = () => '') => ({
    label: t('Import/Export'),
    submenu: () => [
      importItem(keys),
      { label: t('Export Clip(s)'), shortcut: keys('export_clips'), disabled: !ids.length, action: () => exportClips(ids) },
      ...(D.importExport.more ? D.importExport.more() : []),
    ],
  });

  D.importExport = { exportClips, importClips, importItem, menu };
})();
