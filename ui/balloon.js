// A message beside the tray icon (app/src/balloon.rs; Ditto: the balloon of its tray icon). The app
// says what it is. This page shows it, measures it so that the window can be as high as it is, and
// says when the pointer is on it and when it is clicked.
'use strict';

(function () {
  const D = window.Ditto;
  const { invoke, listen, t } = D;
  const $ = (id) => document.getElementById(id);

  /** The message the app gave: { number, text, detail, opens_window }. */
  let shown = null;

  /** A path in a text that runs from right to left still runs from left to right. */
  const isolated = (text) => (D.i18n.direction === 'rtl' ? `⁦${text}⁩` : text);

  /** What it says: its text in the language of the interface, with what comes after that as it is. */
  function words(balloon) {
    const text = t(balloon.text);
    return balloon.detail ? `${text} ${isolated(balloon.detail)}` : text;
  }

  async function draw(balloon) {
    shown = balloon;
    $('balloon-message').textContent = words(balloon);
    $('balloon').classList.toggle('opens', !!balloon.opens_window);
    const { height } = $('balloon').getBoundingClientRect();
    await invoke('balloon_fit', { number: balloon.number, height: Math.ceil(height) });
  }

  /** Tell the app about the message that is shown. */
  const tell = (command, more = {}) => {
    if (shown) invoke(command, { number: shown.number, ...more }).catch(() => {});
  };

  async function init() {
    const box = $('balloon');
    box.addEventListener('click', (e) => tell(e.target.closest('#balloon-close') ? 'balloon_close' : 'balloon_clicked'));
    box.addEventListener('mouseenter', () => tell('balloon_hover', { on: true }));
    box.addEventListener('mouseleave', () => tell('balloon_hover', { on: false }));
    // Another message in its place.
    listen('balloon-show', (e) => draw(e.payload)).catch(() => {});
    try {
      const settings = await invoke('get_settings');
      if (settings) {
        D.applyAppearance(settings);
        await D.setLanguage(settings.language);
      }
    } catch (e) {
      /* the look and the language are extras */
    }
    const balloon = await invoke('balloon_message');
    if (balloon) await draw(balloon);
  }

  D.balloon = { words };
  if ($('balloon')) init().catch(() => {});
})();
