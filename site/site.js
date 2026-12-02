// Ditto-RS website: download links for the visitor's system, and the live demo.
(function () {
  'use strict';

  const REPO = 'krynv/ditto-rs';
  const $ = (id) => document.getElementById(id);

  // ---- which system is this? ----------------------------------------------------------------

  const hint = (navigator.userAgentData && navigator.userAgentData.platform) || navigator.platform || '';
  const phone = /Android|iPhone|iPad|iPod/i.test(navigator.userAgent) || (/Mac/i.test(hint) && navigator.maxTouchPoints > 1);
  const os = phone ? null : /Mac/i.test(hint) ? 'macos' : /Win/i.test(hint) ? 'windows' : /Linux|X11|CrOS/i.test(hint + navigator.userAgent) ? 'linux' : null;
  const OS_NAME = { macos: 'macOS', windows: 'Windows', linux: 'Linux' };
  const isMac = os === 'macos';

  // Copy is ⌘C on a Mac. (The Ditto-RS hot key is Ctrl + ` everywhere.)
  if (isMac) document.querySelectorAll('.mod-key').forEach((key) => { key.textContent = '⌘'; });
  // So are the shortcuts beside the items of a menu.
  if (isMac) document.querySelectorAll('[data-mac]').forEach((hint) => { hint.textContent = hint.dataset.mac; });

  // Short blurbs are set one sentence per line (p.lines in style.css). A line is text, or a
  // list of text and elements.
  function setLines(paragraph, ...lines) {
    paragraph.replaceChildren(...lines.map((parts) => {
      const line = document.createElement('span');
      line.append(...[parts].flat());
      return line;
    }));
  }
  const heroNote = (...lines) => setLines($('hero-note'), ...lines);

  if (os) {
    const card = document.querySelector(`.os[data-os="${os}"]`);
    card.classList.add('yours');
    const tag = document.createElement('span');
    tag.className = 'yours-tag';
    tag.textContent = 'Your system';
    card.querySelector('h3').append(' ', tag);
    card.querySelector('[data-main]').classList.add('primary');
    card.parentElement.prepend(card);
    for (const id of ['hero-download', 'final-download']) $(id).textContent = `Download for ${OS_NAME[os]}`;
  } else if (phone) {
    heroNote('Ditto-RS is a desktop app for Windows, macOS and Linux.', 'Open this page on your computer to download it.');
  }

  // ---- the latest release -------------------------------------------------------------------
  // Without JavaScript, or if GitHub cannot be reached, every button leads to the releases page.

  const ASSETS = { dmg: /\.dmg$/, exe: /-setup\.exe$/, msi: /\.msi$/, zip: /-portable\.zip$/, appimage: /\.AppImage$/, deb: /\.deb$/, rpm: /\.rpm$/ };
  const PRIMARY = { macos: 'dmg', windows: 'exe', linux: 'appimage' };
  const megabytes = (bytes) => `${(bytes / 1048576).toFixed(bytes < 10485760 ? 1 : 0)} MB`;

  function showRelease(release) {
    const found = {};
    for (const [key, pattern] of Object.entries(ASSETS)) found[key] = release.assets.find((asset) => pattern.test(asset.name));
    for (const link of document.querySelectorAll('[data-asset]')) {
      const asset = found[link.dataset.asset];
      if (!asset) continue;
      link.href = asset.browser_download_url;
      if ('main' in link.dataset) link.closest('.os').querySelector('.req').append(` - ${megabytes(asset.size)}`);
      else link.textContent = `${link.textContent} (${megabytes(asset.size)})`;
    }
    // The version is a link to that release's notes.
    const versionLink = () => {
      const link = document.createElement('a');
      link.href = `https://github.com/${REPO}/releases/tag/${encodeURIComponent(release.tag_name)}`;
      link.textContent = `Version ${release.tag_name.replace(/^v/, '')}`;
      return link;
    };
    const date = new Date(release.published_at).toLocaleDateString(undefined, { year: 'numeric', month: 'long', day: 'numeric' });
    setLines($('download-version'), [versionLink(), `, released ${date}.`], 'Free, for as long as you like.');
    const mine = os && found[PRIMARY[os]];
    if (mine) {
      for (const id of ['hero-download', 'final-download']) $(id).href = mine.browser_download_url;
      const others = Object.keys(OS_NAME).filter((name) => name !== os).map((name) => OS_NAME[name]).join(' and ');
      heroNote([versionLink(), ` - ${megabytes(mine.size)} - also for ${others}.`], 'Free and open source, with no account and no tracking.');
    }
  }

  fetch(`https://api.github.com/repos/${REPO}/releases/latest`, { headers: { Accept: 'application/vnd.github+json' } })
    .then((response) => (response.ok ? response.json() : Promise.reject(new Error(String(response.status)))))
    .then(showRelease)
    .catch(() => {});

  // ---- the tour -----------------------------------------------------------------------------
  // Where there is room and motion is allowed, the tour is held in view while the page scrolls
  // through it: on a wide screen its steps are listed beside the scene with the current one
  // open, on a narrow one the current step sits on top of the scene. The scene changes with
  // the scrolling. It does not jump to where the page has scrolled to: it eases towards it, so
  // it moves smoothly however the scrolling arrives (a wheel, a trackpad, the keyboard, a
  // finger). Otherwise each step shows its own picture, which is also what the page does
  // without this script. The styles that read these values are under "tour" in style.css.

  const tour = document.querySelector('.tour');
  if (tour) {
    const body = tour.querySelector('.tour-body');
    const held = tour.querySelector('.tour-frame');
    const list = tour.querySelector('.tour-steps');
    const steps = [...tour.querySelectorAll('.tour-step')];
    const ticks = [...tour.querySelectorAll('.tour-ticks i')];
    const stage = tour.querySelector('.tour-stage');
    const END = steps.length - 1;
    // Of a step: how long the tour holds still at its start and at its end. The height of
    // .tour-body in style.css allows for both.
    const REST = 0.15;
    // One step takes more scrolling than the others, because three things are shown in it:
    // from and to, in steps, and how many times the usual scrolling. `stretch` turns a point
    // of the tour into the scrolling that reaches it, and `squeeze` goes back.
    const SLOW = [5.5, 6.5, 4];
    const SPAN = END + SLOW[2] - 1;
    const stretch = (at) => (at <= SLOW[0] ? at : at <= SLOW[1] ? SLOW[0] + (at - SLOW[0]) * SLOW[2] : at + SLOW[2] - 1);
    const squeeze = (way) => (way <= SLOW[0] ? way : way <= SLOW[0] + SLOW[2] ? SLOW[0] + (way - SLOW[0]) / SLOW[2] : way - SLOW[2] + 1);
    tour.style.setProperty('--strides', SPAN + 2 * REST);
    // The list beside the scene on a wide screen, one step at a time on a narrow one; either
    // way the tour needs height. The scene is drawn in container and small-viewport units.
    const narrow = matchMedia('(max-width: 59.99rem)');
    const room = matchMedia('(prefers-reduced-motion: no-preference) and (min-width: 60rem) and (min-height: 40rem), (prefers-reduced-motion: no-preference) and (max-width: 59.99rem) and (min-height: 34rem)');
    const able = CSS.supports('width', '1cqw') && CSS.supports('height', '1svh');
    const key = (name) => tour.querySelector(`.tour-key[data-key="${name}"]`);
    const keys = { f3: key('f3'), copy: key('copy'), esc: key('esc'), enter: key('enter'), open: key('open'), shift: key('shift'), f7: key('f7'), props: key('props'), hotkey: key('hotkey'), options: key('options') };
    const pointer = tour.querySelector('.tour-pointer');
    const chooser = tour.querySelector('.tour-pointer-2'); // the pointer in the Options window
    const ease = (x) => (x <= 0 ? 0 : x >= 1 ? 1 : x * x * (3 - 2 * x));

    // The Ditto-RS window is a stack of pictures, in the order they happen. Each entry is where
    // on the way through the tour a picture comes on top, counted in steps (1.5 is half-way from
    // the second step to the third), which picture it is, and whether the window rests there.
    // Where it rests, the next picture is the same one without the text cursor.
    const PICTURES = [
      [0, 0, true], // the list
      [0.5, 2], [0.63, 3], [0.76, 4], [0.89, 5, true], // "a", "al", "ale", "alex"
      [1.26, 7], // the search is cleared
      ...Array.from('edinburg', (letter, index) => [1.34 + index * 0.0675, 8 + index]),
      [1.88, 16, true], // "edinburgh"
      [2.5, 18, true], // F3: the preview
      [2.72, 20, true], // Text in Image
      [2.86, 22], // a line of it selected
      [3.04, 23], // copied: the window says so
      [3.42, 24, true], // Esc: back in the list, where the copy is the newest clip
    ];
    const PASTE = 3.8; // Enter: the clip goes into the note
    const AGAIN = [[4.5, 26, true]]; // the hot key: the window again, to paste the clip another way
    const MENU = 4.66; // a right-click on the clip: its menu, then Special Paste beside it
    const SPECIAL = 5.14; // a choice from Special Paste: the clip goes into the note, changed
    const PIN = 5.63; // a choice from Clip Order: the clip is pinned
    // The hot key: the window once more. A clip is pinned, two go into a group and one gets
    // a hotkey of its own.
    const KEEPING = [
      [5.5, 26, true],
      [PIN, 28], // pinned: it is at the top now
      [5.665, 29], // a click on a clip
      [5.715, 30], // Shift + Down: the next one is selected too
      [5.81, 31], // F7: a group for them, and its name is asked for
      [5.825, 32], [5.84, 33], [5.855, 34], [5.87, 35], // "W", "Wo", "Wor", "Work"
      [5.925, 36, true], // Enter: they are in it
      [6.045, 38], // a click on another clip
      [6.1, 39], // Alt + Enter: its properties
      [6.14, 40], // a click on the hotkey box: it waits for a shortcut
      [6.195, 41], // the shortcut is pressed
      [6.29, 42, true], // Enter: saved
    ];
    // Where the pointer is while no menu is open, as data-menu values (see style.css): from,
    // to and which. Then the stretches it is in sight for, and when its button is down.
    const SPOTS = [[2.64, 2.74, 9], [2.77, 2.8, 10], [2.8, 2.9, 11], [5.645, 5.675, 12], [6.02, 6.06, 8], [6.115, 6.15, 13]];
    const SIGHT = [[2.64, 2.74], [2.77, 2.9], [5.645, 5.675], [6.02, 6.06], [6.115, 6.15]];
    const CLICKS = [[2.71, 2.73], [2.795, 2.86], [MENU - 0.03, MENU + 0.03], [SPECIAL - 0.06, SPECIAL], [5.525, 5.54], [PIN - 0.015, PIN], [5.66, 5.67], [6.04, 6.055], [6.135, 6.145]];
    const OPTIONS = 6.5; // the Options window
    const THEME = 6.72; // the other theme is chosen there
    const BLINK = 0.055; // how much scrolling the cursor stays on, or off, for

    let target = 0; // where the page has scrolled to
    let shown = -1; // where the scene is
    let step = -1;
    let scene = -1;
    let picture = -1;
    let kept = null; // the pictures the window keeps to while it is not following PICTURES
    let frame = 0;
    let last = 0;
    let later = 0;

    // What follows the scrolling itself.
    function paint(at) {
      stage.style.setProperty('--p', (at / END).toFixed(4));
      stage.style.setProperty('--wipe', ease((at - THEME) / 0.24).toFixed(4));

      // Which picture of the window is on top. Where the window rests the cursor blinks, on and
      // off for each stretch of scrolling, and it is on whenever a step is in the middle of
      // its turn.
      const frames = kept || PICTURES;
      let [, now, rests] = frames[0];
      for (const entry of frames) if (at >= entry[0]) [, now, rests] = entry;
      const way = stretch(at);
      if (rests && Math.floor(Math.abs(way - stretch(Math.round(at))) / BLINK + 0.5) % 2) now += 1;
      if (now !== picture) {
        picture = now;
        stage.style.setProperty('--n', now);
      }

      // A key appears, is pressed and goes, around the change it causes. It takes the same
      // scrolling everywhere. One that is pressed more than once is shown for the nearest time.
      const press = (key, ...times) => {
        const from = times.map(stretch).reduce((near, time) => (Math.abs(way - time - 0.18) < Math.abs(way - near - 0.18) ? time : near));
        key.style.setProperty('--show', (ease((way - from) / 0.06) * (1 - ease((way - from - 0.28) / 0.08))).toFixed(3));
        key.style.setProperty('--down', way >= from + 0.13 && way < from + 0.27 ? 1 : 0);
      };
      press(keys.f3, 2.3);
      press(keys.copy, 2.9);
      press(keys.esc, 1.13, 3.28);
      press(keys.enter, 3.66, 5.885, 6.25);
      press(keys.open, AGAIN[0][0] - 0.2, KEEPING[0][0] - 0.2);
      press(keys.shift, 5.675);
      press(keys.f7, 5.77);
      press(keys.props, 6.06);
      press(keys.hotkey, 6.155);
      press(keys.options, OPTIONS - 0.05);

      // What the pointer does. It clicks a tab, drags along a line to select it, and clicks
      // clips and a box (SPOTS). For Special Paste a right-click on the clip opens its menu,
      // Special Paste opens beside it, and a choice is clicked as the paste begins. To pin a
      // clip: the same menu, Clip Order, and a choice.
      const spot = SPOTS.find(([from, to]) => at >= from && at < to);
      const menu = at >= MENU && at < SPECIAL ? (at < MENU + 0.12 ? 1 : at < MENU + 0.24 ? 2 : 3)
        : at >= 5.51 && at < PIN ? (at < 5.53 ? 4 : at < 5.56 ? 5 : at < 5.59 ? 6 : 7)
        : spot ? spot[2] : 0;
      if (stage.dataset.menu !== String(menu)) stage.dataset.menu = menu;
      const seen = (from, to, fade) => ease((at - from) / fade) * (1 - ease((at - to) / fade));
      pointer.style.setProperty('--show', Math.max(seen(MENU - 0.1, SPECIAL, 0.04), seen(5.51, PIN, 0.01), ...SIGHT.map(([from, to]) => seen(from, to, 0.01))).toFixed(3));
      pointer.style.setProperty('--down', CLICKS.some(([from, to]) => at >= from && at < to) ? 1 : 0);

      // In Options the pointer clicks the Theme box, its list opens, and the other theme is
      // clicked: then it sweeps in.
      const themes = at >= THEME - 0.1 && at < THEME ? (at < THEME - 0.05 ? 1 : 2) : 0;
      if (stage.dataset.themeMenu !== String(themes)) stage.dataset.themeMenu = themes;
      chooser.style.setProperty('--show', seen(THEME - 0.14, THEME, 0.01).toFixed(3));
      chooser.style.setProperty('--down', (at >= THEME - 0.11 && at < THEME - 0.09) || (at >= THEME - 0.015 && at < THEME) ? 1 : 0);
    }

    // What is in front: the Ditto-RS window, the note while a clip is pasted into it (first
    // with Enter, then with a choice from Special Paste), and last the Options window. These
    // are switches: the styles ease them. While the window is away it changes to the picture
    // it comes back with, and when the tour is scrolled backwards it keeps the one it had
    // until it has faded out.
    function set(at) {
      const now = at < PASTE ? 0 : at < AGAIN[0][0] ? 1 : at < SPECIAL ? 2 : at < KEEPING[0][0] ? 3 : at < OPTIONS ? 4 : 5;
      if (now === scene) return;
      scene = now;
      stage.dataset.scene = now;
      const flag = (name, on) => stage.style.setProperty(name, on ? 1 : 0);
      flag('--paste', now === 1 || now === 3);
      flag('--landed', now >= 1);
      flag('--again', now >= 3);
      flag('--t6', now === 5);
      clearTimeout(later);
      const hold = (pictures) => {
        kept = pictures;
        if (shown >= 0) paint(shown);
      };
      if (now === 0) hold(null);
      else if (now === 1) later = setTimeout(() => hold(null), 700);
      else if (now === 2) hold(AGAIN);
      else if (now === 3) later = setTimeout(() => hold(AGAIN), 700);
      else hold(KEEPING);
    }

    // The steps: which is the current one, which are behind it and which are still to come.
    function show(now) {
      if (now === step) return;
      step = now;
      stage.dataset.step = now;
      steps.forEach((item, index) => {
        item.dataset.state = index < now ? 'past' : index === now ? 'on' : 'next';
        if (index === now) item.setAttribute('aria-current', 'step');
        else item.removeAttribute('aria-current');
      });
      ticks.forEach((mark, index) => mark.classList.toggle('on', index <= now));
    }

    function tick(time) {
      frame = 0;
      const passed = Math.min(64, Math.max(1, time - last));
      last = time;
      shown += (target - shown) * (1 - Math.exp(-passed / 110));
      if (Math.abs(target - shown) < 0.0008) shown = target;
      else frame = requestAnimationFrame(tick);
      paint(shown);
    }

    // The steps and the scene are carried down .tour-body while the page scrolls through it:
    // how far they have been carried is how far the tour has got. `stride` is the scrolling
    // that one step takes.
    const stride = () => (body.offsetHeight - held.offsetHeight) / (SPAN + 2 * REST);

    function measure() {
      if (!tour.classList.contains('is-live')) return;
      const box = body.getBoundingClientRect();
      if (box.bottom < -innerHeight || box.top > 2 * innerHeight) return;
      target = squeeze(Math.min(SPAN, Math.max(0, (held.getBoundingClientRect().top - box.top) / stride() - REST)));
      set(target);
      show(Math.round(target));
      if (shown < 0) {
        shown = target;
        paint(shown);
      } else if (!frame) {
        last = performance.now();
        frame = requestAnimationFrame(tick);
      }
    }

    // In the list beside the scene each heading is a button that takes the tour to its step.
    // It is only a button while it works: otherwise the heading is plain text.
    function headings(on) {
      steps.forEach((item, index) => {
        const heading = item.querySelector('h3');
        const button = heading.querySelector('.tour-go');
        if (on && !button) {
          const go = document.createElement('button');
          go.type = 'button';
          go.className = 'tour-go';
          go.append(...heading.childNodes);
          go.addEventListener('click', () => scrollTo({ top: body.getBoundingClientRect().top + scrollY + (stretch(index) + REST) * stride(), behavior: 'smooth' }));
          heading.append(go);
        } else if (!on && button) heading.replaceChildren(...button.childNodes);
      });
    }

    function arrange() {
      const live = able && room.matches;
      tour.classList.toggle('is-live', live);
      headings(live && !narrow.matches);
      if (!live) {
        for (const item of steps) {
          item.removeAttribute('data-state');
          item.removeAttribute('aria-current');
        }
      }
      shown = -1;
      step = -1;
      scene = -1;
      picture = -1;
      kept = null;
      measure();
      // Far from the tour nothing is measured yet: it starts at its first step.
      if (live && step < 0) {
        set(0);
        show(0);
      }
    }

    // On a narrow screen the window takes the height that the steps leave. --words is how
    // tall they are, which for steps on top of one another is the tallest of them.
    new ResizeObserver(() => tour.style.setProperty('--words', `${list.offsetHeight}px`)).observe(list);

    // The scene's pictures are fetched and decoded a screen before the tour arrives, so that
    // none of them turns up late and holds a frame back.
    const ahead = new IntersectionObserver((entries) => {
      if (!tour.classList.contains('is-live') || !entries.some((entry) => entry.isIntersecting)) return;
      ahead.disconnect();
      for (const image of stage.querySelectorAll('img')) {
        image.loading = 'eager';
        image.decode().catch(() => {});
      }
    }, { rootMargin: '100% 0px' });
    ahead.observe(tour);

    room.addEventListener('change', arrange);
    narrow.addEventListener('change', arrange);
    addEventListener('scroll', measure, { passive: true });
    addEventListener('resize', measure);
    addEventListener('load', measure);
    arrange();
  }

  // ---- the live demo ------------------------------------------------------------------------
  // demo/ui/ is the app's own quick-paste page; demo/mock.js stands in for its backend and
  // calls the functions in `window.DittoDemo` below.

  const popup = $('demo-popup');
  const note = $('demo-note');
  const toast = $('demo-toast');
  if (!popup || !note) return;

  let frame = null;
  let toastTimer = null;
  const backend = () => (frame && frame.contentWindow ? frame.contentWindow.DittoDemoBackend : null);

  function say(message) {
    toast.textContent = message;
    toast.classList.add('show');
    clearTimeout(toastTimer);
    toastTimer = setTimeout(() => toast.classList.remove('show'), 4200);
  }

  function focusPopup() {
    if (!frame) return;
    frame.contentWindow.focus();
    const search = frame.contentDocument && frame.contentDocument.getElementById('search');
    if (search) search.focus({ preventScroll: true });
  }

  function showPopup() {
    if (!frame) return;
    closeMenus();
    if (popup.hidden) {
      popup.hidden = false;
      if (backend()) backend().shown();
    }
    focusPopup();
  }

  function hidePopup(focusNote) {
    closeMenus();
    hideDescription();
    popup.hidden = true;
    if (focusNote) note.focus({ preventScroll: true });
  }

  function startDemo() {
    if (frame) return showPopup();
    frame = document.createElement('iframe');
    frame.title = 'Ditto-RS quick-paste window (interactive demo)';
    frame.src = 'demo/ui/index.html?theme=system&description=window';
    frame.addEventListener('load', () => {
      $('demo-start-panel').hidden = true;
      $('demo-open').hidden = false;
      focusPopup();
      say('Ditto-RS is open. Type to search, then press Enter to paste.');
    }, { once: true });
    popup.append(frame);
    popup.hidden = false;
  }

  $('demo-start').addEventListener('click', startDemo);
  $('demo-open').addEventListener('click', showPopup);

  // ---- the description window --------------------------------------------------------------

  // As in the app (app/src/viewer.rs), F3 opens the description in a window of its own: its upper left
  // corner at the lower left corner of the clip's row, sized for what it shows (size_for in
  // crates/ditto-core/src/viewer.rs) and cut off at the edge of the screen, which here is the desktop.
  const desktop = popup.parentElement;
  let described = null;
  const sizeFor = (w, h, picture) => {
    const bounds = (side) => (picture ? side + 17 : side + 5 + 17 + 20);
    return [Math.max(Math.floor(bounds(w) * 2.25), 500), Math.floor(bounds(h) * 2.25)];
  };
  const along = (at, long, least, from, room) => {
    const end = from + room - 5;
    const most = Math.min(least, long, room);
    const start = Math.max(Math.min(at < from ? from + 5 : at, end - most), from);
    return [start, Math.max(Math.min(long, end - start), most)];
  };
  const toList = (message) => { if (frame) frame.contentWindow.postMessage(message, location.origin); };

  async function showDescription({ id, search, at }) {
    // It speaks the language and wears the theme that the list does.
    const answer = await frame.contentWindow.__TAURI__.core.invoke('get_settings').catch(() => null);
    const settings = (answer && (answer.settings || answer)) || {};
    const d = desktop.getBoundingClientRect();
    const f = frame.getBoundingClientRect();
    const [width, height] = sizeFor(at.width, at.height, at.picture);
    const [x, w] = along(f.left - d.left + at.left, width, 260, 0, d.width);
    const [y, h] = along(f.top - d.top + at.bottom, height, 140, 0, d.height);
    if (!described) {
      described = document.createElement('iframe');
      described.className = 'demo-description';
      described.title = 'Ditto-RS description window (interactive demo)';
      desktop.append(described);
    }
    Object.assign(described.style, { left: `${x}px`, top: `${y}px`, width: `${w}px`, height: `${h}px` });
    const lang = settings.language ? `&lang=${encodeURIComponent(settings.language)}` : '';
    described.src = `demo/ui/viewer.html?theme=${encodeURIComponent(settings.theme || 'system')}${lang}&viewer=${id}&search=${encodeURIComponent(search || '')}`;
  }

  function hideDescription() {
    if (!described) return;
    described.remove();
    described = null;
    toList({ dittoEmit: 'viewer-closed' });
  }

  // What the list and the description window ask of the app, which here is this page.
  window.addEventListener('message', (e) => {
    const m = e.data;
    if (e.origin !== location.origin || !m || !frame) return;
    if (e.source === frame.contentWindow) {
      if (m.ditto === 'viewer-show') showDescription(m);
      else if (m.ditto === 'viewer-hide') hideDescription();
      else if (m.ditto === 'viewer-find' && described) described.contentWindow.postMessage({ dittoEmit: 'viewer-find', payload: { back: !!m.back } }, location.origin);
    } else if (described && e.source === described.contentWindow) {
      if (m.ditto === 'viewer-hide') {
        hideDescription();
        focusPopup();
      } else if (m.ditto === 'viewer-ask') toList({ dittoEmit: 'viewer-asked', payload: m.what });
      else if (m.ditto === 'copied' && backend()) backend().copied(m.text, 'Ditto-RS');
    }
  });

  // The hot key, as in the app.
  document.addEventListener('keydown', (e) => {
    if (!e.ctrlKey || e.code !== 'Backquote') return;
    if (frame) {
      e.preventDefault();
      showPopup();
    } else if (document.activeElement === note) {
      e.preventDefault();
      startDemo();
    }
  });

  // Copying in the note adds to the history, like copying anywhere does in the app.
  for (const type of ['copy', 'cut']) {
    note.addEventListener(type, () => {
      const text = note.value.slice(note.selectionStart, note.selectionEnd);
      if (!text.trim()) return;
      if (backend() && backend().copied(text)) say('Copied. It is at the top of Ditto-RS now: press Ctrl + ` to see it.');
      else if (!frame) say('Copied. Start the demo to see it in Ditto-RS.');
    });
  }

  // Clicking back into another app hides the window, unless it is pinned.
  note.addEventListener('focus', () => {
    if (!popup.hidden && backend() && !backend().keepOpen()) hidePopup(false);
  });

  // ---- the demo's menus ---------------------------------------------------------------------

  let menus = []; // open levels: { list, parent }
  let backdrop = null;

  const KEY_NAMES = isMac
    ? { Cmd: '⌘', Ctrl: '⌃', Alt: '⌥', Shift: '⇧', Enter: '↩', Backspace: '⌫', Delete: '⌦', Comma: ',' }
    : { Cmd: 'Ctrl', Comma: ',', Delete: 'Del' };
  const prettyKeys = (accelerator) => accelerator.split('+').map((part) => KEY_NAMES[part] || part).join(isMac ? '' : '+');

  function closeFrom(level) {
    while (menus.length > level) {
      const menu = menus.pop();
      if (menu.parent) menu.parent.setAttribute('aria-expanded', 'false');
      menu.list.remove();
    }
  }

  function closeMenus(returnFocus) {
    if (!menus.length && !backdrop) return;
    closeFrom(0);
    if (backdrop) backdrop.remove();
    backdrop = null;
    if (returnFocus) focusPopup();
  }

  const enabledButtons = (list) => [...list.querySelectorAll('button:not([aria-disabled="true"])')];

  let menuIds = 0;

  function openLevel(items, x, y, parent) {
    const level = menus.length;
    const list = document.createElement('ul');
    list.className = 'demo-menu';
    list.setAttribute('role', 'menu');
    list.id = `demo-menu-${++menuIds}`;
    if (parent) parent.setAttribute('aria-controls', list.id);
    for (const item of items) {
      const row = document.createElement('li');
      if (item.item === 'Separator') {
        row.className = 'rule';
        row.setAttribute('role', 'separator');
        list.append(row);
        continue;
      }
      row.setAttribute('role', 'none');
      const button = document.createElement('button');
      button.type = 'button';
      button.tabIndex = -1;
      const disabled = item.enabled === false;
      const checkable = item.checked !== undefined;
      button.setAttribute('role', checkable ? 'menuitemcheckbox' : 'menuitem');
      if (checkable) button.setAttribute('aria-checked', String(!!item.checked));
      if (disabled) button.setAttribute('aria-disabled', 'true');
      const part = (className, text) => {
        const span = document.createElement('span');
        span.className = className;
        span.textContent = text;
        if (className !== 'name') span.setAttribute('aria-hidden', 'true');
        return span;
      };
      button.append(part('tick', item.checked ? '✓' : ''), part('name', item.text.replace(/&&/g, '&')));
      if (item.items) {
        button.setAttribute('aria-haspopup', 'menu');
        button.setAttribute('aria-expanded', 'false');
        button.append(part('hint', '›'));
      } else if (item.accelerator) {
        button.append(part('hint', prettyKeys(item.accelerator)));
      }
      const openSubmenu = () => {
        closeFrom(level + 1);
        if (disabled || !item.items) return null;
        const box = button.getBoundingClientRect();
        button.setAttribute('aria-expanded', 'true');
        return openLevel(item.items, box.right - 4, box.top - 5, button);
      };
      button.addEventListener('mouseenter', () => {
        button.focus({ preventScroll: true });
        openSubmenu();
      });
      button.addEventListener('click', () => {
        if (disabled) return;
        if (item.items) {
          const submenu = openSubmenu();
          const first = submenu && enabledButtons(submenu)[0];
          if (first) first.focus({ preventScroll: true });
          return;
        }
        closeMenus(true);
        if (item.action) item.action();
      });
      row.append(button);
      list.append(row);
    }
    document.body.append(list);
    // Inside the viewport; a submenu that does not fit on the right opens on the left.
    const box = list.getBoundingClientRect();
    let left = x;
    let top = y;
    if (left + box.width > innerWidth - 8) left = parent ? parent.getBoundingClientRect().left - box.width + 4 : innerWidth - box.width - 8;
    if (top + box.height > innerHeight - 8) top = innerHeight - box.height - 8;
    list.style.left = `${Math.max(8, left)}px`;
    list.style.top = `${Math.max(8, top)}px`;
    menus.push({ list, parent: parent || null });
    return list;
  }

  document.addEventListener('keydown', (e) => {
    if (!menus.length) return;
    const found = menus.findIndex((menu) => menu.list.contains(document.activeElement));
    const level = found < 0 ? menus.length - 1 : found;
    const buttons = enabledButtons(menus[level].list);
    const at = buttons.indexOf(document.activeElement);
    const back = () => {
      const parent = menus[level].parent;
      closeFrom(level);
      if (parent) parent.focus({ preventScroll: true });
    };
    switch (e.key) {
      case 'ArrowDown': buttons[(at + 1) % buttons.length].focus(); break;
      case 'ArrowUp': buttons[(at - 1 + buttons.length) % buttons.length].focus(); break;
      case 'Home': buttons[0].focus(); break;
      case 'End': buttons[buttons.length - 1].focus(); break;
      case 'ArrowRight': if (document.activeElement.getAttribute('aria-haspopup')) document.activeElement.click(); break;
      case 'ArrowLeft': if (level > 0) back(); break;
      case 'Escape': if (level > 0) back(); else closeMenus(true); break;
      case 'Tab': closeMenus(true); break;
      default: return;
    }
    e.preventDefault();
    e.stopPropagation();
  }, true);

  // ---- what the demo's backend calls --------------------------------------------------------

  window.DittoDemo = {
    /** A clip was chosen: in the app it is pasted into the app you came from. */
    pasted({ text, picture, count, keepOpen }) {
      note.setRangeText(picture ? '[the picture you copied]' : text, note.selectionStart, note.selectionEnd, 'end');
      if (keepOpen) focusPopup();
      else hidePopup(true);
      say(count > 1 ? `Pasted ${count} clips into the note.` : 'Pasted into the note. Press Ctrl + ` to open Ditto-RS again.');
    },
    hide() {
      hidePopup(true);
    },
    note: say,
    /** A menu, at a position inside the demo window. */
    menu(items, x, y) {
      closeMenus();
      const origin = frame.getBoundingClientRect();
      backdrop = document.createElement('div');
      backdrop.className = 'demo-menu-backdrop';
      backdrop.addEventListener('pointerdown', () => closeMenus(true));
      backdrop.addEventListener('contextmenu', (e) => e.preventDefault());
      document.body.append(backdrop);
      const first = enabledButtons(openLevel(items, origin.left + x, origin.top + y, null))[0];
      if (first) first.focus({ preventScroll: true });
    },
  };
})();
