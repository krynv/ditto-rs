// Translations. The interface is written in British English, and that text is the key:
//
//   Ditto.t('Paste Plain Text Only')                         -> the active language, or the English
//   Ditto.t('Delete group “{name}”?', { name })              -> {name} is filled in afterwards
//   Ditto.tn('Paste', 'Paste {count} Clips', n) -> the first for 1, else the second
//   Ditto.setLanguage('de')                                  -> switches now, and tells the listeners
//
// A catalogue (lang/<code>.json) holds under "strings" what Ditto's translators wrote for the same
// English text, and under "machine" what was translated by machine for the rest. What a person
// wrote goes first. A string that is in neither is shown in English, so nothing is ever blank.
//
// Many languages have more forms than one for "lines" in "2 lines" and "5 lines". The string for
// "other" counts may therefore be a set of forms by the plural categories of Unicode (CLDR):
// { "few": "{count} řádky", "other": "{count} řádků" }.
'use strict';

(function (root, factory) {
  const core = factory();
  // Node (the tests in tests/ui/) takes the plain logic; a window gets Ditto.t and the rest.
  if (typeof module === 'object' && module.exports) module.exports = core;
  if (root && root.document) core.install(root);
})(typeof window === 'undefined' ? null : window, function () {
  /** The language the interface is written in. It needs no catalogue. */
  const SOURCE_LANGUAGE = Object.freeze({ code: 'en', name: 'English', english_name: 'English', direction: 'ltr' });
  /** Attributes whose text people read: data-i18n-title and so on mark them for translation. */
  const TEXT_ATTRIBUTES = ['title', 'placeholder', 'aria-label', 'alt'];
  const PLACEHOLDER = /\{([A-Za-z0-9_]+)\}/g;
  const CATEGORIES = ['one', 'two', 'few', 'many', 'other'];

  /**
   * Which form of a word a whole number takes in a language: one of CATEGORIES. The rules are
   * Unicode's (CLDR) for the languages of Ditto; ditto_core::i18n has the same ones.
   */
  function pluralCategory(code, n) {
    if (!Number.isInteger(n) || n < 0) return 'other';
    const ten = n % 10;
    const hundred = n % 100;
    const twoToFour = ten >= 2 && ten <= 4 && !(hundred >= 12 && hundred <= 14);
    switch (code) {
      case 'ja': case 'ko': case 'zh-Hans': case 'zh-Hant': return 'other';
      case 'cs': case 'sk': return n === 1 ? 'one' : n >= 2 && n <= 4 ? 'few' : 'other';
      case 'pl': return n === 1 ? 'one' : twoToFour ? 'few' : 'many';
      case 'uk': return ten === 1 && hundred !== 11 ? 'one' : twoToFour ? 'few' : 'many';
      case 'hr': return ten === 1 && hundred !== 11 ? 'one' : twoToFour ? 'few' : 'other';
      case 'sl': return hundred === 1 ? 'one' : hundred === 2 ? 'two' : hundred === 3 || hundred === 4 ? 'few' : 'other';
      case 'ro': return n === 1 ? 'one' : n === 0 || (hundred >= 1 && hundred <= 19) ? 'few' : 'other';
      case 'he': return n === 1 ? 'one' : n === 2 ? 'two' : 'other';
      case 'fa': case 'fr': case 'pt-BR': return n <= 1 ? 'one' : 'other';
      default: return n === 1 ? 'one' : 'other';
    }
  }

  /** The {name} placeholders of a string, sorted. */
  function placeholders(text) {
    return [...new Set(Array.from(String(text).matchAll(PLACEHOLDER), (m) => m[1]))].sort();
  }

  /** Fill the {name} placeholders. One that `params` does not name is left as it is written. */
  function format(template, params) {
    return String(template).replace(PLACEHOLDER, (whole, name) => {
      const known = params != null && Object.prototype.hasOwnProperty.call(params, name) && params[name] != null;
      return known ? String(params[name]) : whole;
    });
  }

  /** A language code that is safe to put in a file name, or '' ("pt-BR", "zh-Hans"; not "../x"). */
  function cleanCode(code) {
    const text = typeof code === 'string' ? code.trim() : '';
    return /^[A-Za-z0-9]{1,8}(-[A-Za-z0-9]{1,8}){0,3}$/.test(text) ? text : '';
  }

  /** A translation as it is kept: text, or forms that hold at least "other". Otherwise null. */
  function readText(english, value) {
    const usable = (text) => typeof text === 'string' && text.trim() !== '' && placeholders(english).join() === placeholders(text).join();
    if (usable(value)) return value;
    if (!value || typeof value !== 'object' || Array.isArray(value)) return null;
    const forms = new Map();
    for (const [category, text] of Object.entries(value)) {
      if (!CATEGORIES.includes(category) || !usable(text)) return null;
      forms.set(category, text);
    }
    return forms.has('other') ? forms : null;
  }

  /**
   * A catalogue as it is used: its language and a map of its strings. Entries that are not text,
   * that are empty or that lost a placeholder of their English are left out, so they fall back.
   * Returns null when `data` is not a catalogue at all.
   */
  function readCatalogue(data) {
    if (!data || typeof data !== 'object' || !data.strings || typeof data.strings !== 'object') return null;
    const language = data.language && typeof data.language === 'object' ? data.language : {};
    const code = cleanCode(language.code);
    if (!code) return null;
    const strings = new Map();
    for (const part of [data.strings, data.machine]) {
      if (!part || typeof part !== 'object') continue;
      for (const [english, value] of Object.entries(part)) {
        const text = strings.has(english) ? null : readText(english, value);
        if (text !== null) strings.set(english, text);
      }
    }
    return { language: { ...language, code, direction: language.direction === 'rtl' ? 'rtl' : 'ltr' }, strings };
  }

  /**
   * The translator. `loadCatalogue(code)` resolves to the data of lang/<code>.json or null;
   * `loadLanguages()` to the data of lang/index.json or null; `onApply(language)` is called
   * whenever the language has changed, before the listeners.
   */
  function createI18n({ loadCatalogue, loadLanguages, onApply } = {}) {
    let active = null; // the catalogue in use; null while the interface is in English
    let applied = false;
    let request = 0;
    let languageList = null;
    const cache = new Map();
    const listeners = new Set();

    function t(english, params) {
      if (english == null) return '';
      const key = String(english);
      const translated = active ? active.strings.get(key) : undefined;
      if (translated === undefined) return format(key, params);
      return format(typeof translated === 'string' ? translated : translated.get('other'), params);
    }

    /**
     * For a count: `one` when it is 1, otherwise `other`, in the form the language has for that
     * number. Both may use {count}.
     */
    function tn(one, other, count, params) {
      const n = Number(count);
      const key = String(n === 1 ? one : other);
      const values = { count, ...params };
      const forms = active ? active.strings.get(key) : undefined;
      if (forms instanceof Map) return format(forms.get(pluralCategory(active.language.code, n)) || forms.get('other'), values);
      return t(key, values);
    }

    /** A whole number as the language writes it: 1,234 in English, 1.234 in German. */
    function number(n) {
      try {
        return Number(n).toLocaleString(active ? active.language.code : 'en-GB');
      } catch (e) {
        return String(n);
      }
    }

    /** Marks a string for translation where it is written down; t() is called where it is shown. */
    function mark(english) {
      return english;
    }

    const info = () => (active ? active.language : SOURCE_LANGUAGE);

    async function fetchCatalogue(code) {
      if (cache.has(code)) return cache.get(code);
      let catalogue = null;
      try {
        catalogue = readCatalogue(loadCatalogue ? await loadCatalogue(code) : null);
      } catch (e) {
        catalogue = null;
      }
      // Only what was found is remembered, so a language that failed to load is tried again.
      if (catalogue) cache.set(code, catalogue);
      return catalogue;
    }

    /**
     * Switch to a language. Resolves to the code now in use: `code`, or 'en' when there is no
     * such language or it could not be loaded. It never rejects.
     *
     * `onApply` runs the first time and whenever the language is another one than before; the
     * listeners are told only when it is another one. Asking for the language already in use
     * changes nothing on the page.
     */
    async function setLanguage(code) {
      const mine = ++request;
      const wanted = cleanCode(code);
      const catalogue = wanted && wanted.toLowerCase() !== SOURCE_LANGUAGE.code ? await fetchCatalogue(wanted) : null;
      // A later call decides, also when this one's catalogue arrives after it.
      if (mine !== request) return info().code;
      const before = info().code;
      active = catalogue;
      const language = info();
      const changed = language.code !== before;
      if (onApply && (changed || !applied)) {
        try {
          onApply(language);
        } catch (e) {
          console.error(e);
        }
      }
      applied = true;
      if (changed) {
        for (const listener of [...listeners]) {
          try {
            listener({ language: language.code, direction: language.direction });
          } catch (e) {
            console.error(e);
          }
        }
      }
      return language.code;
    }

    /** Call `listener({ language, direction })` after each change. Returns a function that stops it. */
    function onChange(listener) {
      listeners.add(listener);
      return () => listeners.delete(listener);
    }

    /** The languages there are: { strings, languages: [{ code, name, english_name, direction, ... }] }. */
    async function languages() {
      if (languageList) return languageList;
      let data = null;
      try {
        data = loadLanguages ? await loadLanguages() : null;
      } catch (e) {
        data = null;
      }
      const list = data && Array.isArray(data.languages) ? data.languages.filter((l) => l && cleanCode(l.code) && typeof l.name === 'string') : [];
      if (!list.length) return { strings: 0, languages: [{ ...SOURCE_LANGUAGE }] };
      languageList = { strings: Number(data.strings) || 0, languages: list };
      return languageList;
    }

    return {
      t, tn, mark, number, format, setLanguage, onChange, languages, info,
      get language() { return info().code; },
      get direction() { return info().direction; },
    };
  }

  /** Translate the parts of a page that are marked with data-i18n or data-i18n-<attribute>. */
  function translatePage(scope, t) {
    if (!scope || typeof scope.querySelectorAll !== 'function') return;
    for (const node of scope.querySelectorAll('[data-i18n]')) {
      // Text only: an element that holds others (an icon, a <kbd>) is left as it is, because
      // writing its text would take them out. The innermost element is the one to mark.
      if (node.childElementCount) continue;
      // The English text is the key. It is kept in the attribute, for the next change of language.
      let key = node.getAttribute('data-i18n');
      if (!key) {
        key = String(node.textContent || '').replace(/\s+/g, ' ').trim();
        node.setAttribute('data-i18n', key);
      }
      if (key) node.textContent = t(key);
    }
    for (const attribute of TEXT_ATTRIBUTES) {
      const marker = `data-i18n-${attribute}`;
      for (const node of scope.querySelectorAll(`[${marker}]`)) {
        let key = node.getAttribute(marker);
        if (!key) {
          key = String(node.getAttribute(attribute) || '').trim();
          node.setAttribute(marker, key);
        }
        if (key) node.setAttribute(attribute, t(key));
      }
    }
  }

  /** Give a window its translator: Ditto.t, Ditto.tn, Ditto.setLanguage and Ditto.i18n. */
  function install(window) {
    const document = window.document;
    const D = window.Ditto || (window.Ditto = {});

    const ask = async (command, args) => {
      if (typeof D.invoke !== 'function') return null;
      try {
        return await D.invoke(command, args);
      } catch (e) {
        return null; // no backend, or one that does not know the command
      }
    };
    // The file next to the page: for the demo on the website, which has no backend.
    const read = async (file) => {
      if (typeof window.fetch !== 'function') return null;
      try {
        const response = await window.fetch(file);
        return response.ok ? await response.json() : null;
      } catch (e) {
        return null;
      }
    };

    const i18n = createI18n({
      loadCatalogue: async (code) => (await ask('language_catalogue', { code })) || read(`lang/${code}.json`),
      loadLanguages: async () => (await ask('list_languages')) || read('lang/index.json'),
      onApply(language) {
        document.documentElement.setAttribute('lang', language.code);
        document.documentElement.setAttribute('dir', language.direction);
        translatePage(document, i18n.t);
      },
    });
    i18n.translatePage = (scope) => translatePage(scope || document, i18n.t);

    D.t = i18n.t;
    D.tn = i18n.tn;
    D.setLanguage = i18n.setLanguage;
    D.i18n = i18n;
    return i18n;
  }

  return { SOURCE_LANGUAGE, TEXT_ATTRIBUTES, CATEGORIES, placeholders, format, cleanCode, pluralCategory, readCatalogue, createI18n, translatePage, install };
});
