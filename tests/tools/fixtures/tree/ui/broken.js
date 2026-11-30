// What the extractor must report instead of putting it in the list: text that cannot be a key,
// and names that hide the translation function.
'use strict';

(function () {
  const { t } = window.Ditto;
  function show(clips) {
    return t(`Copied ${clips.length} clips`);
  }
  function hide(desc) {
    let t = desc.trim();
    return t;
  }
  const labels = [1, 2].map((t) => String(t));
  show(labels);
  hide('');
})();
