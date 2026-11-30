// Stands in for the translator itself: its own text is not text of the interface.
'use strict';

(function () {
  function t(english) {
    return english;
  }
  window.Ditto = { t, i18n: { mark: (english) => english }, note: 'Text inside the translator' };
})();
