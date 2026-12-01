// The description of a clip (F3; Ditto: CToolTipEx): what is shown of it, how, and the menu of the
// options for that. In the app it has a window of its own (viewer.html, viewer-window.js). Where
// there is none, on the website say, popup.js shows it over the list. Both draw it from here.
'use strict';

(function () {
  const D = window.Ditto;
  const { invoke, el, t } = D;

  /** What the options are while there are none: Ditto's defaults (ditto-core's viewer.rs). */
  const DEFAULTS = { remember_position: false, size_to_content: true, scale_images: true, hide_on_click: true, wrap_text: false };
  const options = (settings) => ({ ...DEFAULTS, ...((settings && settings.viewer) || {}) });

  /** As many places in the text as Ditto marks. */
  const MOST_HITS = 100;
  /** The picture's zoom changes by this much with a step of the wheel, and is never less than the other. */
  const ZOOM_STEP = 0.1;
  const ZOOM_LEAST = 0.01;

  // ---- what there is to show --------------------------------------------------------------------

  /** The kinds of view this clip has: [[id, label], …]. */
  function tabs(d) {
    const all = [];
    if (d.image) all.push(['image', t('Image')]);
    if (d.image_text) all.push(['image-text', t('Text in Image')]);
    if (d.files.length) all.push(['files', t('Files')]);
    if (d.text != null) all.push(['text', t('Text')]);
    if (d.html) all.push(['html', 'HTML']);
    if (d.rtf_text != null) all.push(['rtf', 'RTF']);
    all.push(['info', t('Info')]);
    return all;
  }

  /** The one that is shown first (Ditto: CToolTipEx::Show): a picture, HTML without RTF, RTF, the text. */
  function firstTab(d) {
    const has = (id) => tabs(d).some(([other]) => other === id);
    if (has('image') || has('files')) return has('image') ? 'image' : 'files';
    if (has('html') && !has('rtf')) return 'html';
    return ['rtf', 'text', 'info'].find(has);
  }

  const isText = (tab) => ['text', 'rtf', 'image-text'].includes(tab);

  // ---- drawing it -------------------------------------------------------------------------------

  /** Whether the page is dark now. */
  const isDark = () => {
    const { theme } = document.documentElement.dataset;
    return theme === 'dark' || (theme === 'system' && !!window.matchMedia && window.matchMedia('(prefers-color-scheme: dark)').matches);
  };

  /**
   * HTML that is the clip's own: nothing in it runs, and nothing is loaded from anywhere. In the dark
   * theme its colours are turned round as they are in the editor (viewer.css), but not its pictures.
   */
  function frameOf(html, wrap) {
    const frame = el('iframe');
    frame.setAttribute('sandbox', '');
    const pictures = isDark() ? 'html{background:#e0e1e6}img,video,picture{filter:invert(1) hue-rotate(180deg)}picture img{filter:none}' : '';
    frame.srcdoc = `<!doctype html><meta charset="utf-8"><style>body{font-family:system-ui,sans-serif;font-size:13px;margin:10px;color:#111${wrap}}img{max-width:100%}${pictures}</style>${html}`;
    return frame;
  }

  /** A clip's hot key. Whoever draws a clip may know more of it (`hotkey`). */
  const hotkeyOf = (context) => (context && context.hotkey) || ((s) => D.prettyAccelerator(s.hotkey));

  function info(d, context) {
    const { groupName = () => '' } = context;
    const s = d.summary;
    const table = el('table', 'info');
    const rows = [
      [t('Title'), s.description.split('\n')[0]],
      [t('Created'), D.formatDate(s.created_at)],
      [t('Last used'), D.formatDate(s.last_used_at)],
      [t('Copied in'), s.source_app || '-'],
      [t('Group'), s.group_id != null ? groupName(s.group_id) || s.group_id : '-'],
      [t('Hot key'), s.hotkey ? hotkeyOf(context)(s) : '-'],
      [t('Quick paste text'), s.quick_paste_text || '-'],
      [t('Sticky'), s.sticky || s.group_sticky ? t('Yes') : t('No')],
      [t('Never auto delete'), s.never_auto_delete ? t('Yes') : t('No')],
      [t('Formats'), d.formats.map((f) => `${f.name} (${D.formatBytes(f.size)})`).join(', ')],
    ];
    if (s.kind === 'image') {
      const found = d.image_text == null ? t('Not read yet') : d.image_text ? t('{count} characters, searchable', { count: D.i18n.number(d.image_text.length) }) : t('None found');
      rows.push([t('Text in image'), found]);
    }
    for (const [k, v] of rows) {
      const tr = el('tr');
      tr.append(el('td', null, k), el('td', null, String(v)));
      table.append(tr);
    }
    return table;
  }

  /**
   * The picture: as wide as the window, or as large as it is (Ditto: CImageViewer). A click goes
   * from one to the other, and the wheel with Ctrl zooms. `scaled` is told of a click, and `zoomed`
   * how large the picture is now.
   */
  function picture(body, d, { settings, scaled = () => {}, zoomed = () => {} }) {
    const img = el('img');
    const [width] = d.image_size || [0];
    let zoom = 1;
    img.src = d.image;
    img.alt = d.summary.description;
    img.draggable = false;
    const show = (to) => {
      zoom = to;
      img.style.width = to ? `${Math.max(1, Math.round(width * to))}px` : '';
      zoomed(to || (width ? img.clientWidth / width : 1));
    };
    body.classList.toggle('scaled', options(settings).scale_images);
    img.addEventListener('load', () => show(options(settings).scale_images ? 0 : 1));
    img.addEventListener('click', scaled);
    img.addEventListener('wheel', (e) => {
      if (!e.ctrlKey || !width) return;
      e.preventDefault();
      const before = zoom || img.clientWidth / width;
      // The place under the pointer stays there.
      const box = img.getBoundingClientRect();
      const [x, y] = [(e.clientX - box.left) / before, (e.clientY - box.top) / before];
      show(Math.max(ZOOM_LEAST, before + (e.deltaY < 0 ? ZOOM_STEP : -ZOOM_STEP)));
      body.scrollLeft += x * (zoom - before);
      body.scrollTop += y * (zoom - before);
    });
    body.append(img);
  }

  /** Mark what is searched for (Ditto: HighlightSearchText). How often it was found. */
  function markHits(node, search) {
    if (!search) return 0;
    const text = node.textContent;
    const wanted = new RegExp(search.replace(/[.*+?^${}()|[\]\\]/g, '\\$&'), 'giu');
    const parts = [];
    let from = 0;
    let found = 0;
    for (const hit of text.matchAll(wanted)) {
      if (found >= MOST_HITS) break;
      found += 1;
      parts.push(text.slice(from, hit.index), el('mark', null, hit[0]));
      from = hit.index + hit[0].length;
    }
    if (found) node.replaceChildren(...parts.filter((part) => part !== ''), text.slice(from));
    return found;
  }

  /** The next place that is marked, or the one before (Ditto: DoSearch). Whether there is one. */
  function find(body, back) {
    const hits = [...body.querySelectorAll('mark')];
    if (!hits.length) return false;
    const at = hits.findIndex((hit) => hit.classList.contains('current'));
    const to = at < 0 ? (back ? hits.length - 1 : 0) : (at + (back ? -1 : 1) + hits.length) % hits.length;
    hits.forEach((hit, i) => hit.classList.toggle('current', i === to));
    hits[to].scrollIntoView({ block: 'nearest', inline: 'nearest' });
    return true;
  }

  /**
   * Draw one view of a clip. `d` is what the app says about it (clip_details), `groupName` finds the
   * name of a group, `hotkey` says what a clip's hot key is and `search` is what is searched for.
   */
  function draw(body, d, tab, context) {
    const { settings, search = '' } = context;
    body.textContent = '';
    body.classList.remove('html-mode', 'picture', 'scaled');
    const { wrap_text: wrap } = options(settings);
    body.classList.toggle('wrap', wrap);
    const text = (words) => {
      const pre = el('pre', null, words);
      body.append(pre);
      markHits(pre, search);
    };
    const formatted = (html) => {
      body.classList.add('html-mode');
      body.append(frameOf(html, wrap ? '' : ';white-space:pre'));
    };
    switch (tab) {
      case 'image':
        body.classList.add('picture');
        picture(body, d, context);
        if (d.image_size && !context.footer) body.append(el('p', 'muted', `${d.image_size[0]} × ${d.image_size[1]} px`));
        break;
      case 'image-text':
        // What search matches for this image (recognised on this computer).
        text(d.image_text);
        break;
      case 'files':
        d.files.forEach((f) => body.append(el('div', 'file-line', f)));
        if (D.remoteFiles && d.remote_files) body.append(D.remoteFiles.origin(d));
        break;
      case 'text':
        text(d.text + (d.text_truncated ? '\n…' : ''));
        break;
      case 'rtf':
        // Drawn if the app has made HTML of it; what is searched for is marked in its text.
        if (d.rtf_html && !search) formatted(d.rtf_html);
        else text(d.rtf_text);
        break;
      case 'html':
        body.classList.add('html-mode');
        body.append(frameOf(d.html, ''));
        break;
      default:
        body.append(info(d, context));
    }
  }

  // ---- how large it is --------------------------------------------------------------------------

  /** The size of what is shown (Ditto: GetBoundsRect): of a picture, or of the first hundred lines of the text. */
  function size(d) {
    if (d.image && d.image_size) return { width: d.image_size[0], height: d.image_size[1], picture: true };
    const lines = String(d.text != null ? d.text : d.rtf_text != null ? d.rtf_text : d.summary.description).split('\n', MOST_HITS);
    const longest = lines.reduce((a, b) => (b.length > a.length ? b : a), '').slice(0, 5000);
    // Measured as it is drawn, beside the page.
    const ruler = el('pre', 'viewer-ruler', longest);
    document.body.append(ruler);
    const { width, height } = ruler.getBoundingClientRect();
    ruler.remove();
    return { width, height: height * lines.length, picture: false };
  }

  /** How often there is a word in a text (Ditto: WordCount). */
  const wordCount = (text) => (text.match(/[^ \r\n\t]+/g) || []).length;

  /** The line below a clip in the window (Ditto: the clip data of ShowFullDescription and Show). */
  function footer(d, { inGroup = false, zoom = null, hotkey = null } = {}) {
    const s = d.summary;
    const parts = [`${t('Added')}: ${D.formatDate(s.created_at)}`, `${t('Last used')}: ${D.formatDate(s.last_used_at)}`];
    if (s.never_auto_delete) parts.push(t('Never auto delete'));
    if (s.quick_paste_text) parts.push(`${t('Quick paste text')}: ${s.quick_paste_text}`);
    if (s.hotkey) parts.push(hotkeyOf({ hotkey })(s));
    if (inGroup ? s.group_sticky : s.sticky) parts.push(t('Sticky'));
    if (zoom != null && d.image_size) parts.push(`${d.image_size[0]} × ${d.image_size[1]}, ${Math.round(zoom * 100)}%`);
    else if (d.text != null) parts.push(t('Length: {count}', { count: D.i18n.number(d.text.length) }), t('Words: {count}', { count: D.i18n.number(wordCount(d.text)) }));
    return parts.join(' | ');
  }

  // ---- its menu -----------------------------------------------------------------------------------

  /**
   * Ditto's menu of the description window. `change` saves some of the options, `view` shows another
   * view, `onTop` is whether it is "Always on top" and `toggleOnTop` changes that. Without a window
   * of its own (`own`) what is about the window cannot be chosen. `keys` is the shortcut of a command.
   */
  function menu({ settings, details, tab, own, onTop = false, change, view, toggleOnTop = () => {}, keys = () => '' }) {
    const now = options(settings);
    const option = (label, name, more = {}) => ({ label, checked: now[name], action: () => change({ [name]: !now[name] }), ...more });
    const has = (id) => tabs(details).some(([other]) => other === id);
    const viewAs = (label, id) => ({ label, checked: tab === id, disabled: !has(id), action: () => view(id) });
    return [
      option(t('Remember window position'), 'remember_position', { disabled: !own }),
      option(t('Size window to content'), 'size_to_content', { disabled: !own }),
      option(t('Scale images to fit window'), 'scale_images'),
      option(t('Hide description window on mouse clip selection'), 'hide_on_click', { disabled: !own }),
      option(t('Wrap Text'), 'wrap_text', { shortcut: keys('toggle_description_word_wrap') }),
      { label: t('Always on top'), checked: onTop, disabled: !own, shortcut: keys('toggle_show_persistent'), action: toggleOnTop },
      '-',
      viewAs(t('View as Text'), 'text'),
      viewAs(t('View as RTF'), 'rtf'),
      viewAs(t('View as HTML'), 'html'),
      viewAs(t('View as Image'), 'image'),
    ];
  }

  /** Save some of the options. `settings` are those there are now. */
  async function change(settings, patch) {
    const saved = await invoke('save_settings', { settings: { ...settings, viewer: { ...options(settings), ...patch } } });
    return saved.settings;
  }

  /** What is searched for in the list, as it stands in a clip. */
  const searchedText = (query) => String(query || '').replace(/^[/\\][qf] /i, '').trim();

  D.viewer = { tabs, firstTab, isText, isDark, draw, markHits, find, size, footer, menu, change, options, searchedText };
})();
