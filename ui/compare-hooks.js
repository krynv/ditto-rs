// Clip compare as far as the quick-paste and options windows are concerned: Ditto's "Compare"
// submenu of the clip menu with its commands, and the option that names a diff application.
// popup.js and settings.js only call in here. The compare window itself is compare.js.
'use strict';

(function () {
  const D = window.Ditto;
  const { invoke, el, toast, t } = D;

  // The clip chosen with "Select Left Text" (Ditto: m_leftSelectedCompareId). As in Ditto it is
  // remembered until another one is chosen.
  let left = null;

  function title(clip) {
    const line = String(clip.description || '').split(/\r\n?|\n/).map((l) => l.trim()).find(Boolean) || '';
    const chars = [...line];
    return chars.length > 40 ? `${chars.slice(0, 40).join('')}…` : line;
  }

  /** Like Ditto, only text is compared. A clip that says nothing about its formats is tried. */
  const hasText = (clip) => !Array.isArray(clip.formats) || clip.formats.includes('text');

  async function compare(leftId, rightId) {
    try {
      const shown = await invoke('compare_clips', { left_id: leftId, right_id: rightId });
      // Seen when the quick-paste window is kept open; the compare window speaks for itself.
      if (shown === 'program') toast(t('The two clips were handed to the diff application'));
    } catch (e) {
      toast(String(e), 'error');
    }
  }

  function selectLeft(clip) {
    if (!hasText(clip)) {
      toast(t('Only text can be compared: this clip has no text.'), 'error');
      return;
    }
    left = { id: clip.id };
    toast(t('Selected as the left text: “{title}”', { title: title(clip) }));
  }

  D.compare = {
    /**
     * Ditto's "Compare" submenu, for the selected clips in list order. Ditto leaves its three
     * entries enabled and does nothing when one cannot be used; here they are greyed out.
     * `keys(command)` is the shortcut a command has.
     */
    menu(clips, keys = () => '') {
      return {
        label: t('Compare'),
        submenu: () => [
          { label: t('Select Left Text'), shortcut: keys('select_left_side_compare'), disabled: !clips.length, action: () => selectLeft(clips[0]) },
          { label: t('Select Right Text And Compare Against Left'), shortcut: keys('select_right_side_and_compare'), disabled: !left || !clips.length, action: () => compare(left.id, clips[0].id) },
          { label: t('Compare'), shortcut: keys('compare_selected_clips'), disabled: clips.length < 2, action: () => compare(clips[0].id, clips[1].id) },
        ],
      };
    },

    // What the shortcuts of the three entries do (shortcuts.js, popup.js).
    selected(clips) {
      if (clips.length < 2) toast(t('Select two clips to compare them'), 'error');
      else compare(clips[0].id, clips[1].id);
    },
    selectLeft(clips) {
      if (clips.length) selectLeft(clips[0]);
    },
    selectRight(clips) {
      if (!left) toast(t('Select the left text first'), 'error');
      else if (clips.length) compare(left.id, clips[0].id);
    },

    /** The "Compare" section of the Quick Paste options, built with the helpers of settings.js. */
    options({ section, text, check, changed, draft }) {
      // Options saved by a version that could not compare yet have nothing to edit here.
      if (!draft || !draft.compare) return null;
      const path = text('compare.diff_app', t('Diff application path'), {
        placeholder: t('None: compare in Ditto-RS'),
        hint: t('Empty: two clips are compared in a window of Ditto-RS. With a diff program here (WinMerge, Beyond Compare, Meld, Visual Studio Code and so on), the two clips are saved as text files and that program is started with them.'),
      });
      const input = path.querySelector('input');
      input.setAttribute('aria-label', t('Diff application path'));
      const browse = el('button', 'btn', t('Browse…'));
      browse.title = t('Choose the diff application');
      browse.addEventListener('click', async () => {
        try {
          const chosen = await invoke('compare_pick_diff_app');
          if (!chosen) return;
          input.value = chosen;
          changed('compare.diff_app', chosen);
        } catch (e) {
          toast(String(e), 'error');
        }
      });
      // The field and its button stay together when the row has to wrap.
      const picker = el('div');
      Object.assign(picker.style, { display: 'flex', flex: '1 1 260px', gap: '8px', minWidth: '0' });
      path.insertBefore(picker, input);
      picker.append(input, browse);
      const utf8 = check('compare.save_as_utf8', t('Save the files for the diff application as UTF-8'), t('Off: they are saved as UTF-16 with a byte order mark, which some Windows programs read more reliably.'));
      return section(t('Compare'), path, utf8);
    },
  };
})();
