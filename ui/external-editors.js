// The programs that clips are edited with, in the options (Ditto: Advanced, "Text editor path", "RTF
// editor path", "Image editor path" and the two delays). The app starts them (external_edit.rs).
'use strict';

(function () {
  const D = window.Ditto;
  const { invoke, el, toast, t } = D;

  /** The section of the Quick Paste page, built with the helpers of settings.js. */
  function options({ section, text, check, number, changed, draft }) {
    // Options saved by a version without them have nothing to edit here.
    if (!draft || !draft.viewer) return null;

    function program(path, label, placeholder) {
      const row = text(path, label, { placeholder });
      const input = row.querySelector('input');
      const browse = el('button', 'btn', t('Browse…'));
      browse.setAttribute('aria-label', `${label}: ${t('Browse…')}`);
      browse.addEventListener('click', async () => {
        try {
          const chosen = await invoke('pick_program');
          if (!chosen) return;
          input.value = chosen;
          changed(path, chosen);
        } catch (e) {
          toast(String(e), 'error');
        }
      });
      // The field and its button stay together when the row has to wrap.
      const picker = el('div');
      Object.assign(picker.style, { display: 'flex', flex: '1 1 260px', gap: '8px', minWidth: '0' });
      row.insertBefore(picker, input);
      picker.append(input, browse);
      return row;
    }

    const own = t('None: edit in Ditto-RS');
    const seconds = { min: 0, max: 3600, suffix: t('seconds') };
    return section(
      t('Edit Clip'),
      program('viewer.text_editor', t('Text editor path'), own),
      program('viewer.rtf_editor', t('RTF editor path'), own),
      program('viewer.image_editor', t('Image editor path'), t("None: the system's program")),
      el('p', 'hint', t('The clip is saved as a file and the program is started with it. Whenever the program saves the file, the clip is changed. Nothing leaves this computer.')),
      number('viewer.save_delay_after_load_seconds', t('Clip edit save delay after load'), seconds),
      number('viewer.save_delay_after_save_seconds', t('Clip edit save delay after Save'), seconds),
      check('viewer.update_description', t('Update description on clip edit')),
    );
  }

  D.externalEditors = { options };
})();
