// A stand-in for a page of the interface: just enough of a document for the scripts in ui/ that
// build controls (common.js, shortcuts-options.js) or listen to keys (popup.js) to run in Node,
// without a browser and without npm packages. Nothing is laid out and nothing is drawn.
import { readFileSync } from 'node:fs';

const read = (name) => readFileSync(new URL(`../../ui/${name}`, import.meta.url), 'utf8');

function matches(node, selector) {
  const attribute = /^\[data-([a-z-]+)(?:="([^"]*)")?\]$/.exec(selector);
  if (attribute) return attribute[2] === undefined ? attribute[1] in node.dataset : node.dataset[attribute[1]] === attribute[2];
  if (selector.startsWith('.')) return selector.slice(1).split('.').every((name) => node.className.split(' ').includes(name));
  if (selector.startsWith('#')) return node.id === selector.slice(1);
  const tag = /^([a-z0-9]+)(?:\.([a-z-]+))*$/.exec(selector);
  if (tag) return node.tagName === tag[1].toUpperCase() && selector.split('.').slice(1).every((name) => node.className.split(' ').includes(name));
  throw new Error(`a selector this stand-in does not know: ${selector}`);
}

class Element {
  constructor(page, tag) {
    Object.assign(this, {
      page, tagName: tag.toUpperCase(), className: '', id: '', parent: null, children: [], listeners: [], attributes: {}, dataset: {}, style: {}, title: '', text: '',
      hidden: false, disabled: false, checked: false, offsetTop: 0, offsetHeight: 20, clientHeight: 200, scrollHeight: 200, scrollTop: 0, selectionStart: 0, selectionEnd: 0,
    });
    this.style.setProperty = () => {};
    this.content = '';
    const classes = () => this.className.split(' ').filter(Boolean);
    this.classList = {
      add: (name) => this.classList.toggle(name, true),
      remove: (name) => this.classList.toggle(name, false),
      contains: (name) => classes().includes(name),
      toggle: (name, on = !classes().includes(name)) => { this.className = [...classes().filter((c) => c !== name), ...(on ? [name] : [])].join(' '); },
    };
  }

  // The caret goes to the end when a text is set, as in a browser, and a field of one line has no more.
  get value() { return this.content; }
  set value(text) { this.content = this.tagName === 'INPUT' ? String(text).replace(/[\r\n]/g, '') : String(text); this.selectionStart = this.selectionEnd = this.content.length; }
  get textContent() { return this.children.length ? this.children.map((c) => (typeof c === 'string' ? c : c.textContent)).join('') : this.text; }
  set textContent(text) { this.replaceChildren(); this.text = String(text); }
  // What is written as HTML (the icons) is one element; what is in it makes no difference here.
  set innerHTML(_) { this.replaceChildren(new Element(this.page, 'svg')); }
  get firstChild() { return this.children[0] || null; }
  get childNodes() { return this.children; }
  get options() { return this.children; }
  get childElementCount() { return this.children.filter((c) => c instanceof Element).length; }
  append(...kids) {
    for (const kid of kids.flatMap((k) => (k && k.fragment ? k.children.slice() : [k]))) {
      if (kid instanceof Element) { kid.remove(); kid.parent = this; }
      this.children.push(kid instanceof Element ? kid : String(kid));
    }
  }
  insertBefore(kid) { this.append(kid); }
  replaceChildren(...kids) {
    for (const kid of this.children) if (kid instanceof Element) kid.parent = null;
    this.children = [];
    this.text = '';
    this.append(...kids);
  }
  remove() { if (this.parent) this.parent.children = this.parent.children.filter((c) => c !== this); this.parent = null; }
  setAttribute(name, value) { this.attributes[name] = String(value); if (name === 'title') this.title = String(value); }
  getAttribute(name) { return name in this.attributes ? this.attributes[name] : null; }
  removeAttribute(name) { delete this.attributes[name]; }
  get isConnected() { return this.page.document.body.contains(this); }
  contains(other) { for (let n = other; n; n = n.parent) if (n === this) return true; return false; }
  closest(selector) { for (let n = this; n; n = n.parent) if (selector.split(', ').some((one) => matches(n, one))) return n; return null; }
  all() { return this.children.filter((c) => c instanceof Element).flatMap((c) => [c, ...c.all()]); }
  querySelectorAll(selector) { return this.all().filter((n) => selector.split(', ').some((one) => matches(n, one))); }
  querySelector(selector) { return this.querySelectorAll(selector)[0] || null; }
  addEventListener(type, handler) { this.listeners.push([type, handler]); }
  /** Send an event from this element outwards. Returns it, to look at what became of it. */
  fire(type, init = {}, bubbles = true) {
    const event = { type, target: this, currentTarget: this, stopped: false, prevented: false, ...init, preventDefault() { event.prevented = true; }, stopPropagation() { event.stopped = true; } };
    for (let n = this; n; n = bubbles && !event.stopped ? n.parent : null) {
      for (const [t, handler] of n.listeners.slice()) if (t === type) handler(event);
      if (n === this.page.document.body && bubbles && !event.stopped) for (const [t, handler] of this.page.listeners.slice()) if (t === type) handler(event);
    }
    return event;
  }
  focus() {
    const before = this.page.document.activeElement;
    if (before === this) return;
    this.page.document.activeElement = this;
    if (before) before.fire('blur', {}, false);
    this.fire('focus', {}, false);
  }
  select() { this.selectionStart = 0; this.selectionEnd = this.value.length; }
  setSelectionRange(start, end) { this.selectionStart = start; this.selectionEnd = end; }
  click(init = {}) {
    if (this.disabled) return;
    if (this.tagName === 'BUTTON' || this.tagName === 'INPUT' || this.tabIndex === 0) this.focus();
    if (this.type === 'checkbox') { this.checked = !this.checked; this.fire('change'); }
    this.fire('click', init);
  }
  scrollIntoView() {}
  getBoundingClientRect() { return { left: 10, right: 110, top: 20, bottom: 40, width: 100, height: 20 }; }
}

/** The body of one of the pages in ui/, as elements. */
function buildPage(page, file) {
  const html = read(file);
  const open = [page.document.body];
  for (const [, closing, tag, attributes, text] of html.slice(html.indexOf('<body>') + 6, html.indexOf('</body>')).matchAll(/<(\/?)([a-z0-9]+)([^>]*)>|([^<]+)/g)) {
    if (text !== undefined) {
      if (text.trim()) open.at(-1).append(text.trim());
    } else if (closing) {
      open.pop();
    } else {
      const node = new Element(page, tag);
      for (const [, name, value = ''] of attributes.matchAll(/([a-z][a-z0-9-]*)(?:="([^"]*)")?/g)) {
        if (name === 'id') node.id = value;
        else if (name === 'class') node.className = value;
        else if (name === 'hidden') node.hidden = true;
        else node.setAttribute(name, value);
      }
      open.at(-1).append(node);
      if (tag !== 'input') open.push(node);
    }
  }
}

/**
 * A page with the scripts of ui/ that are named, after common.js and i18n.js. `html` is the page
 * they run on, `invoke` the program behind it and `menu` what a native menu is made with.
 */
export function makePage(scripts, { isMac = false, invoke = async () => null, html, menu } = {}) {
  const page = { timers: [], frames: [], listeners: [], windowListeners: [], now: 0 };
  const document = {
    activeElement: null,
    createElement: (tag) => new Element(page, tag),
    createDocumentFragment: () => Object.assign(new Element(page, 'fragment'), { fragment: true }),
    addEventListener: (type, handler) => page.listeners.push([type, handler]),
    execCommand: (command) => { page.commands.push(command); return true; },
    hasFocus: () => true,
  };
  page.commands = [];
  page.document = document;
  document.body = new Element(page, 'body');
  document.documentElement = new Element(page, 'html');
  document.querySelector = (selector) => document.body.querySelector(selector);
  // What the translator looks for: this stand-in is in English, so there is nothing to translate.
  document.querySelectorAll = (selector) => (selector.startsWith('[data-i18n') ? [] : document.body.querySelectorAll(selector));
  document.getElementById = (id) => document.body.all().find((n) => n.id === id) || null;
  if (html) buildPage(page, html);

  const events = new Map();
  const listen = async (event, handler) => { events.set(event, [...(events.get(event) || []), handler]); return () => {}; };
  const navigator = { platform: isMac ? 'MacIntel' : 'Win32', userAgent: '' };
  const window = {
    document, navigator, innerHeight: 500,
    addEventListener: (type, handler) => page.windowListeners.push([type, handler]),
    getSelection: () => page.selection || null,
    __TAURI__: { core: { invoke }, event: { listen }, menu, dpi: { LogicalPosition: class { constructor(x, y) { Object.assign(this, { x, y }); } } } },
  };
  let timerIds = 0;
  const setTimeout = (run, ms = 0) => { page.timers.push({ id: ++timerIds, at: page.now + ms, run }); return timerIds; };
  const clearTimeout = (id) => { page.timers = page.timers.filter((timer) => timer.id !== id); };
  const requestAnimationFrame = (run) => page.frames.push(run);
  class IntersectionObserver { observe() {} unobserve() {} }
  const Option = class { constructor(text, value) { const node = new Element(page, 'option'); node.text = text; node.value = value; return node; } };
  for (const name of ['common.js', 'i18n.js', ...scripts]) {
    new Function('window', 'document', 'navigator', 'setTimeout', 'clearTimeout', 'requestAnimationFrame', 'IntersectionObserver', 'Option', read(name))(window, document, navigator, setTimeout, clearTimeout, requestAnimationFrame, IntersectionObserver, Option);
  }
  page.Ditto = window.Ditto;
  /** Run everything that is waited for, however long it would take. */
  page.settle = () => { while (page.timers.length || page.frames.length) [...page.timers.splice(0).map((timer) => timer.run), ...page.frames.splice(0)].forEach((run) => run()); };
  /** Let this much time go by. */
  page.pass = (ms) => {
    page.now += ms;
    for (let due; (due = page.timers.filter((timer) => timer.at <= page.now).sort((a, b) => a.at - b.at)[0]);) {
      page.timers = page.timers.filter((timer) => timer !== due);
      due.run();
    }
  };
  /** Something the program has to say. */
  page.emit = (event, payload) => Promise.all((events.get(event) || []).map((handler) => handler({ event, payload })));
  /** What was told to screen readers last. */
  page.said = () => { page.settle(); const node = document.getElementById('announcer'); return node ? node.textContent : ''; };
  /** Press a key on the element that has the keyboard: key('Enter'), key('e', 'ctrl'). 'repeat' is a key held down. */
  page.key = (key, ...mods) => {
    const letter = /^[a-z]$/i.test(key);
    const code = { ' ': 'Space', ',': 'Comma' }[key] || (letter ? `Key${key.toUpperCase()}` : /^[0-9]$/.test(key) ? `Digit${key}` : key);
    const on = (name) => mods.includes(name);
    return (document.activeElement || document.body).fire('keydown', { key, code, ctrlKey: on('ctrl'), altKey: on('alt'), shiftKey: on('shift'), metaKey: on('meta'), repeat: on('repeat'), getModifierState: (name) => name === 'AltGraph' && on('altgr') });
  };
  return page;
}
