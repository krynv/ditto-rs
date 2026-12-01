// The colour that a clip is the name or the code of, which is drawn beside it (Ditto:
// CQListCtrl::DrawCopiedColorCode). What counts as one, and in which order, is as in Ditto.
'use strict';

(function () {
  const D = window.Ditto;

  // The colours that CSS has a name for, as Ditto knows them.
  const NAMES = new Map(`
    aliceblue f0f8ff antiquewhite faebd7 aqua 00ffff aquamarine 7fffd4 azure f0ffff beige f5f5dc bisque ffe4c4
    black 000000 blanchedalmond ffebcd blue 0000ff blueviolet 8a2be2 brown a52a2a burlywood deb887
    cadetblue 5f9ea0 chartreuse 7fff00 chocolate d2691e coral ff7f50 cornflowerblue 6495ed cornsilk fff8dc
    crimson dc143c cyan 00ffff darkblue 00008b darkcyan 008b8b darkgoldenrod b8860b darkgray a9a9a9
    darkgreen 006400 darkkhaki bdb76b darkmagenta 8b008b darkolivegreen 556b2f darkorange ff8c00
    darkorchid 9932cc darkred 8b0000 darksalmon e9967a darkseagreen 8fbc8f darkslateblue 483d8b
    darkslategray 2f4f4f darkturquoise 00ced1 darkviolet 9400d3 deeppink ff1493 deepskyblue 00bfff
    dimgray 696969 dodgerblue 1e90ff firebrick b22222 floralwhite fffaf0 forestgreen 228b22 fuchsia ff00ff
    gainsboro dcdcdc ghostwhite f8f8ff gold ffd700 goldenrod daa520 gray 808080 green 008000 greenyellow adff2f
    honeydew f0fff0 hotpink ff69b4 indianred cd5c5c indigo 4b0082 ivory fffff0 khaki f0e68c lavender e6e6fa
    lavenderblush fff0f5 lawngreen 7cfc00 lemonchiffon fffacd lightblue add8e6 lightcoral f08080
    lightcyan e0ffff lightgoldenrodyellow fafad2 lightgray d3d3d3 lightgreen 90ee90 lightpink ffb6c1
    lightsalmon ffa07a lightseagreen 20b2aa lightskyblue 87cefa lightslategray 778899 lightsteelblue b0c4de
    lightyellow ffffe0 lime 00ff00 limegreen 32cd32 linen faf0e6 magenta ff00ff maroon 800000
    mediumaquamarine 66cdaa mediumblue 0000cd mediumorchid ba55d3 mediumpurple 9370db mediumseagreen 3cb371
    mediumslateblue 7b68ee mediumspringgreen 00fa9a mediumturquoise 48d1cc mediumvioletred c71585
    midnightblue 191970 mintcream f5fffa mistyrose ffe4e1 moccasin ffe4b5 navajowhite ffdead navy 000080
    oldlace fdf5e6 olive 808000 olivedrab 6b8e23 orange ffa500 orangered ff4500 orchid da70d6
    palegoldenrod eee8aa palegreen 98fb98 paleturquoise afeeee palevioletred db7093 papayawhip ffefd5
    peachpuff ffdab9 peru cd853f pink ffc0cb plum dda0dd powderblue b0e0e6 purple 800080 rebeccapurple 663399
    red ff0000 rosybrown bc8f8f royalblue 4169e1 saddlebrown 8b4513 salmon fa8072 sandybrown f4a460
    seagreen 2e8b57 seashell fff5ee sienna a0522d silver c0c0c0 skyblue 87ceeb slateblue 6a5acd slategray 708090
    snow fffafa springgreen 00ff7f steelblue 4682b4 tan d2b48c teal 008080 thistle d8bfd8 tomato ff6347
    turquoise 40e0d0 violet ee82ee wheat f5deb3 white ffffff whitesmoke f5f5f5 yellow ffff00 yellowgreen 9acd32
  `.match(/\w+ \w+/g).map((pair) => pair.split(' ')));

  // What CString::Trim takes for blank.
  const BLANK = '[\\t-\\r \\x85\\xa0\\u1680\\u2000-\\u200a\\u2028\\u2029\\u202f\\u205f\\u3000]';
  const ENDS = new RegExp(`^${BLANK}+|${BLANK}+$`, 'g');
  const trim = (text) => text.replace(ENDS, '');

  /** The text as it is shown beside its colour. */
  function clean(text) {
    return trim(trim(text.replace(/^»+|»+$/g, '')).replace(/;+$/, ''));
  }

  const colour = (r, g, b, alpha = 255) => ({ r, g, b, alpha });
  const isByte = (n) => n >= 0 && n <= 255;
  // What is no number any more has been too large.
  const clamp = (n) => Math.max(0, Math.min(255, n || 0));
  // std::round: a half goes away from zero, also below it.
  const round = (n) => Math.sign(n) * Math.round(Math.abs(n));

  /** The number at the beginning of a word, or null (ParseCssValue). */
  function number(word) {
    const found = /^([+-]?)(0x[0-9a-f]+|(?:\d+\.?\d*|\.\d+)(?:e[+-]?\d+)?)/.exec(trim(word));
    return found ? Number(found[2]) * (found[1] === '-' ? -1 : 1) : null;
  }

  /** The words of a function's brackets: its values and how much of the colour covers what is behind it. */
  function values(inside) {
    const words = inside.replace(/[,/]/g, ' ').split(' ').filter(Boolean);
    if (words.length < 3) return null;
    const read = words.slice(0, 3).map(number);
    if (read.includes(null)) return null;
    let alpha = 255;
    const given = words.length > 3 ? number(words[3]) : null;
    if (given !== null) alpha = round(Math.max(0, Math.min(1, words[3].includes('%') ? given / 100 : given)) * 255);
    return { read, words, alpha };
  }

  function rgb(text) {
    const found = values(text.slice(text.startsWith('rgba') ? 5 : 4, -1));
    if (!found) return null;
    const percent = found.words[0].includes('%');
    const [r, g, b] = found.read.map((n) => (percent ? round(n * 2.55) : n));
    return isByte(r) && isByte(g) && isByte(b) ? colour(Math.trunc(r), Math.trunc(g), Math.trunc(b), found.alpha) : null;
  }

  function hsl(text) {
    const found = values(text.slice(text.startsWith('hsla') ? 5 : 4, -1).replace(/deg/g, ''));
    if (!found) return null;
    let [h, s, l] = found.read;
    if (!(s >= 0 && s <= 100 && l >= 0 && l <= 100)) return null;
    h %= 360;
    if (h < 0) h += 360;
    h /= 360;
    s /= 100;
    l /= 100;
    const q = l < 0.5 ? l * (1 + s) : l + s - l * s;
    const p = 2 * l - q;
    const part = (hue) => {
      const at = hue < 0 ? hue + 1 : hue > 1 ? hue - 1 : hue;
      if (at < 1 / 6) return p + (q - p) * 6 * at;
      if (at < 1 / 2) return q;
      if (at < 2 / 3) return p + (q - p) * (2 / 3 - at) * 6;
      return p;
    };
    const parts = s === 0 ? [l, l, l] : [part(h + 1 / 3), part(h), part(h - 1 / 3)];
    return colour(...parts.map((n) => clamp(round(n * 255))), found.alpha);
  }

  function oklch(text) {
    const found = values(text.slice(6, -1));
    if (!found) return null;
    let [l, c, h] = found.read;
    if (found.words[0].includes('%')) l /= 100;
    if (!(l >= 0 && l <= 1 && c >= 0)) return null;
    const angle = (h * Math.PI) / 180;
    const a = c * Math.cos(angle);
    const b = c * Math.sin(angle);
    const cube = (n) => n * n * n;
    const long = cube(l + 0.3963377774 * a + 0.2158037573 * b);
    const medium = cube(l - 0.1055613458 * a - 0.0638541728 * b);
    const short = cube(l - 0.0894841775 * a - 1.291485548 * b);
    const x = 1.2270138511 * long - 0.5577999807 * medium + 0.281256149 * short;
    const y = -0.0405801784 * long + 1.1122568696 * medium - 0.0716766787 * short;
    const z = -0.0763812845 * long - 0.4214819784 * medium + 1.5861632204 * short;
    const linear = [
      3.2404542 * x - 1.5371385 * y - 0.4985314 * z,
      -0.969266 * x + 1.8760108 * y + 0.041556 * z,
      0.0556434 * x - 0.2040259 * y + 1.0572252 * z,
    ];
    const gamma = (n) => (n <= 0.0031308 ? 12.92 * n : 1.055 * n ** (1 / 2.4) - 0.055);
    return colour(...linear.map((n) => clamp(round(gamma(n) * 255))), found.alpha);
  }

  /** Six or eight hexadecimal digits: red, green, blue and what the last two say of it. */
  function hex(digits) {
    if (!/^([0-9a-f]{6}|[0-9a-f]{8})$/.test(digits)) return null;
    return colour(...digits.match(/../g).map((pair) => parseInt(pair, 16)));
  }

  /** Three numbers with `between` between them and nothing after them, as scanf reads them. */
  const threeNumbers = (between) => new RegExp(`^${BLANK}*([+-]?\\d+)${between}([+-]?\\d+)${between}([+-]?\\d+)${BLANK}*$`);
  const WITH_COMMAS = threeNumbers(`${BLANK}*,${BLANK}*`);
  // Where there is nothing between two numbers, a sign begins the second.
  const WITH_SPACES = threeNumbers(`(?:${BLANK}+|(?=[+-]))`);

  function three(text, pattern) {
    const found = pattern.exec(text);
    const numbers = found ? found.slice(1).map(Number) : [];
    return found && numbers.every(isByte) ? colour(...numbers) : null;
  }

  function colourOf(shown) {
    // Not toLowerCase, which makes a letter of some other sign.
    const text = shown.replace(/[A-Z]/g, (letter) => letter.toLowerCase());
    if (NAMES.has(text)) return hex(NAMES.get(text));
    const prefixed = /^(?:#|0x)(.*)$/s.exec(text);
    if (prefixed) {
      const digits = prefixed[1];
      const found = hex(digits.length === 3 || digits.length === 4 ? digits.replace(/./g, '$&$&') : digits);
      if (found) return found;
    }
    if (text.endsWith(')')) {
      const reader = text.startsWith('rgb') ? rgb : text.startsWith('hsl') ? hsl : text.startsWith('oklch') ? oklch : null;
      const found = reader && reader(text);
      if (found) return found;
      if (text.startsWith('(')) {
        const inside = three(trim(text.slice(1, -1)).replace(/,/g, ' '), WITH_SPACES);
        if (inside) return inside;
      }
    }
    return three(text, WITH_COMMAS) || three(text, WITH_SPACES) || (text.length === 6 ? hex(text) : null);
  }

  /** The colour that a clip's text stands for, and the text as it is shown beside it: { r, g, b, alpha, text } or null. */
  function of(text) {
    // The longest is an oklch with all its decimals. A long clip is not looked at any further.
    if (!text || text.length > 1000) return null;
    const shown = clean(text);
    const found = shown && colourOf(shown);
    return found ? { ...found, text: shown } : null;
  }

  /** The box with the colour in it. Where it can be seen through, there is a chequered ground behind it. */
  function box({ r, g, b, alpha }) {
    const node = D.el('span', 'swatch');
    const ink = D.el('span', 'swatch-ink');
    ink.style.background = `rgba(${r}, ${g}, ${b}, ${alpha / 255})`;
    node.append(ink);
    if (alpha < 255) node.classList.add('see-through');
    return node;
  }

  D.swatches = { of, box };
})();
