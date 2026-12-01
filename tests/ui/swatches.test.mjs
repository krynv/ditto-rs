// Tests of ui/swatches.js: which clips a colour is drawn beside, and which colour that is. The
// answers are Ditto's (CQListCtrl::DrawCopiedColorCode).
//   node --test "tests/ui/*.test.mjs"
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { makePage } from './fake-page.mjs';

const { swatches } = makePage(['swatches.js']).Ditto;

// The text, the colour with how much it covers what is behind it, and the text as it is shown if that is another.
const ANSWERS = {
  'the colours that have a name': [
    ['red', [255, 0, 0, 255]],
    ['Red', [255, 0, 0, 255]],
    ['REBECCAPURPLE', [102, 51, 153, 255]],
    ['lightgoldenrodyellow', [250, 250, 210, 255]],
    [' teal ', [0, 128, 128, 255], 'teal'],
    ['teal;', [0, 128, 128, 255], 'teal'],
    ['»teal»', [0, 128, 128, 255], 'teal'],
    ['grey', null],
    ['darkgray', [169, 169, 169, 255]],
    ['darkgrey', null],
    ['transparent', null],
    ['teal is a colour', null],
  ],
  'hexadecimal digits after # or 0x': [
    ['#5a57d6', [90, 87, 214, 255]],
    ['#FF8800', [255, 136, 0, 255]],
    ['#f80', [255, 136, 0, 255]],
    ['#f80c', [255, 136, 0, 204]],
    ['#ff8800cc', [255, 136, 0, 204]],
    ['0xff8800', [255, 136, 0, 255]],
    ['0XFF8800', [255, 136, 0, 255]],
    ['0xf80', [255, 136, 0, 255]],
    ['#12345', null],
    ['#1234567', null],
    ['#ggg', null],
    ['# ff8800', null],
    ['##ff8800', null],
    ['#', null],
    ['0x', null],
    ['#ff8800;', [255, 136, 0, 255], '#ff8800'],
    ['  #ff8800 ; ', [255, 136, 0, 255], '#ff8800'],
  ],
  'hexadecimal digits alone': [
    ['DEADBE', [222, 173, 190, 255]],
    ['deadbe', [222, 173, 190, 255]],
    ['123456', [18, 52, 86, 255]],
    ['FF00C', null],
    ['FF00CC00', null],
    ['GG0000', null],
  ],
  'rgb': [
    ['rgb(255, 128, 0)', [255, 128, 0, 255]],
    ['rgb(255 128 0)', [255, 128, 0, 255]],
    ['RGB(255,128,0)', [255, 128, 0, 255]],
    ['rgba(255, 128, 0, 0.5)', [255, 128, 0, 128]],
    ['rgb(255 128 0 / 50%)', [255, 128, 0, 128]],
    ['rgb(100%, 50%, 0%)', [255, 127, 0, 255]],
    ['rgb(100%, 50%, 0%, 25%)', [255, 127, 0, 64]],
    ['rgb(12.9, 0, 0)', [12, 0, 0, 255]],
    ['rgb(256, 0, 0)', null],
    ['rgb(-1, 0, 0)', null],
    ['rgb(1, 2)', null],
    ['rgb(1, 2, 3, 4)', [1, 2, 3, 255]],
    ['rgb(1, 2, 3, x)', [1, 2, 3, 255]],
    ['rgb(1, 2, 3, -1)', [1, 2, 3, 0]],
    ['rgb(none 2 3)', null],
    ['rgb(1px 2px 3px)', [1, 2, 3, 255]],
    ['rgb(1, 2, 3', null],
    ['rgb()', null],
    ['rgb)', null],
    ['rgbx1 2 3)', [1, 2, 3, 255]],
  ],
  'hsl': [
    ['hsl(0, 100%, 50%)', [255, 0, 0, 255]],
    ['hsl(120deg 60% 40%)', [41, 163, 41, 255]],
    ['hsla(210, 40%, 50%, 0.3)', [77, 127, 179, 77]],
    ['hsl(-30, 50%, 50%)', [191, 64, 128, 255]],
    ['hsl(750, 50%, 50%)', [191, 128, 64, 255]],
    ['hsl(200 0% 40%)', [102, 102, 102, 255]],
    ['hsl(0.5turn, 50%, 50%)', [191, 65, 64, 255]],
    ['hsl(10, 101%, 50%)', null],
    ['hsl(10, 50%, -1%)', null],
    ['hsl(10 50 50)', [191, 85, 64, 255]],
  ],
  'oklch': [
    ['oklch(70% 0.15 200)', [0, 185, 195, 255]],
    ['oklch(0.7 0.15 200 / 50%)', [0, 185, 195, 128]],
    ['oklch(0.62 0.26 29.23)', [253, 0, 0, 255]],
    ['oklch(100% 0 0)', [255, 255, 255, 255]],
    ['oklch(0 0 0)', [0, 0, 0, 255]],
    ['oklch(1.1 0 0)', null],
    ['oklch(50% -0.1 20)', null],
    ['OKLCH(40%, 0.2, 300deg, 0.25)', [92, 18, 160, 64]],
  ],
  'three numbers': [
    ['(255, 128, 0)', [255, 128, 0, 255]],
    ['(255 128 0)', [255, 128, 0, 255]],
    ['( 1 , 2 , 3 )', [1, 2, 3, 255]],
    ['(1, 2, 3, 4)', null],
    ['(1, 2)', null],
    ['(256, 0, 0)', null],
    ['255, 128, 0', [255, 128, 0, 255]],
    ['255 , 128 , 0', [255, 128, 0, 255]],
    ['255 128 0', [255, 128, 0, 255]],
    ['1\n2\n3', [1, 2, 3, 255]],
    ['1\t2\t3', [1, 2, 3, 255]],
    ['1+2+3', [1, 2, 3, 255]],
    ['1-2-3', null],
    ['1, 2, 3, 4', null],
    ['1 2 3 x', null],
    ['1, 2 3', null],
    ['1,2,3.', null],
    ['007 8 9', [7, 8, 9, 255]],
    ['256 1 1', null],
  ],
  'nothing of the kind': [
    ['', null],
    [' ', null],
    [';', null],
    ['»', null],
    ['()', null],
    [')', null],
    ['12', null],
    ['hello', null],
    ['color: #ff8800', null],
    ['#ff8800 #00ff00', null],
  ],
};

for (const [name, answers] of Object.entries(ANSWERS)) {
  test(`${name}: as Ditto`, () => {
    for (const [text, colour, shown] of answers) {
      const found = swatches.of(text);
      assert.deepEqual(found && [found.r, found.g, found.b, found.alpha], colour, JSON.stringify(text));
      if (found) assert.equal(found.text, shown || text);
    }
  });
}

test('a clip without a text, or with a long one, has no colour', () => {
  for (const text of [undefined, null, '', `${' '.repeat(2000)}red`]) assert.equal(swatches.of(text), null);
});

test('only the letters a to z are the same in capitals', () => {
  // The sign of the kelvin, which is a small k to the browser.
  assert.equal(swatches.of('blac\u212a'), null);
});

test('the box has the colour in it, and something to see through it', () => {
  const box = swatches.box(swatches.of('#ff8800'));
  assert.equal(box.className, 'swatch');
  assert.equal(box.firstChild.style.background, 'rgba(255, 136, 0, 1)');
  assert.equal(swatches.box(swatches.of('#ff880080')).className, 'swatch see-through');
});
