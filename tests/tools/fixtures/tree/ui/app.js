// A script in the style of ui/popup.js, for the tests of tools/i18n_extract.py.
// A comment may hold 'a string' or a call such as t('Not this, it is a comment').
'use strict';

(function () {
  const D = window.Ditto;
  const { t, tn, el, invoke, toast } = D;
  const mark = D.i18n.mark;
  /* A block comment: t("Nor this") */
  const MODES = { wildcard: mark('Wildcard'), regex: mark('Regex') };
  const pattern = /it's "quoted" \/ t('not a call')/g;
  const ratio = 6 / 2 / 1; // divisions, not a regular expression: 'still a comment'

  function draw(clips, name) {
    const row = el('div', 'clip', t('Paste'));
    row.title = t('Delete group “{name}”?', { name });
    row.append(el('span', 'more', tn('Delete this clip?', 'Delete {count} clips?', clips.length)));
    toast(t("Paste, Don't Change Clip Order"), 'error');
    invoke('paste_clips', { kind: 'main' });
    if (row.dataset.kind === 'image') row.classList.add('selected');
    row.setAttribute('aria-label', D.t(`Search clips`));
    row.setAttribute('role', 'button');
    row.addEventListener('click', () => {
      row.textContent = 'Click again to confirm';
    });
    const label = t(MODES[name]);
    const count = `Copied ${clips.length} clips`;
    const where = `Saved to ${name} - ${clips.length > 1 ? 'clips' : 'clip'}`;
    const escaped = t('A \'quoted\' word and a line\nbreak');
    switch (name) {
      case 'Enter': return null;
      default:
    }
    return { label: 'A Label', shortcut: 'Ctrl+K', suffix: 'days', kind: 'main', hint: t('Esc cancels'), all: [label, count, where, escaped, pattern, ratio] };
  }

  draw([], 'wildcard');
})();
