// The made-up game's own windows, drawn for Dopamisk's site: plain shapes and
// bars, no text. On a screen of 1920x1080, with room for a row of previews
// between them, right above the ship's own controls.
function drawInterface(x, seed) {
  const random = () => (seed = (seed * 16807) % 2147483647) / 2147483647;
  const between = (a, b) => a + (b - a) * random();
  const box = (color, ...at) => { x.fillStyle = color; x.fillRect(...at); };
  const white = (a) => `rgba(255,255,255,${a})`;
  const RED = 'rgba(230,110,90,.85)', BLUE = '#6fb7d6', GREEN = 'rgba(140,220,190,.8)', AMBER = '#d9a35f';
  const arc = (X, Y, r, from, to, width, color) => {
    x.strokeStyle = color; x.lineWidth = width;
    x.beginPath(); x.arc(X, Y, r, from * Math.PI, to * Math.PI); x.stroke();
  };
  const panel = (X, Y, w, h, title) => {
    box('rgba(6,10,14,.8)', X, Y, w, h);
    box(white(.07), X, Y, w, 26);
    box(white(.2), X, Y, w, 1);
    box(white(.55), X + 12, Y + 10, title, 7);
  };

  // The bar of icons down the left edge.
  box('rgba(6,10,14,.75)', 0, 0, 44, 1080);
  box(white(.12), 44, 0, 1, 1080);
  box(white(.4), 8, 10, 28, 28);
  for (let k = 0; k < 11; k++) {
    const Y = 76 + k * 46;
    if (k % 3 == 1) arc(22, Y, 9, 0, 2, 2.5, white(.42));
    else if (k % 3 == 2) for (let i = 0; i < 3; i++) box(white(.42), 12, Y - 8 + i * 7, 20, 3);
    else { x.strokeStyle = white(.42); x.lineWidth = 2.5; x.strokeRect(13, Y - 9, 18, 18); }
  }
  box(white(.4), 9, 1056, 26, 6);

  // Two chat windows, bottom left.
  for (const [Y, title] of [[572, 60], [824, 84]]) {
    panel(56, Y, 298, 240, title);
    box(white(.25), 70 + title + 20, Y + 10, 46, 7);
    box(white(.1), 276, Y + 34, 1, 162);
    for (let k = 0; k < 8; k++) {
      const name = between(34, 62);
      box(white(.5), 68, Y + 42 + k * 19, name, 6);
      box(white(.24), 76 + name, Y + 42 + k * 19, between(30, 190 - name), 6);
      box(k == 2 ? RED : k % 3 ? white(.24) : BLUE, 286, Y + 41 + k * 19, 8, 8);
      box(white(.24), 299, Y + 42 + k * 19, between(24, 46), 6);
    }
    box(white(.06), 64, Y + 206, 282, 26);
  }

  // The overview, top right, and the directional scanner under it.
  panel(1566, 24, 342, 536, 90);
  for (let k = 0; k < 4; k++) box(white(k ? .22 : .6), 1580 + k * 66, 64, 44, 6);
  box(BLUE, 1580, 76, 44, 2);
  box(white(.12), 1566, 84, 342, 1);
  for (let k = 0; k < 17; k++) {
    const Y = 100 + k * 27, hostile = k == 1 || k == 2 || k == 5;
    box(hostile ? RED : white(.4), 1580, Y - 2, 10, 10);
    box(white(.3), 1602, Y, between(26, 44), 6);
    box(hostile ? RED : white(.42), 1660, Y, between(60, 128), 6);
    box(white(.24), 1810, Y, between(40, 84), 6);
  }
  panel(1566, 572, 342, 492, 120);
  for (const [Y, at] of [[620, 150], [644, 96]]) {
    box(white(.14), 1580, Y, 200, 4);
    box(BLUE, 1580, Y, at, 4);
    box(white(.8), 1578 + at, Y - 5, 5, 14);
  }
  box('rgba(111,183,214,.4)', 1804, 612, 90, 42);
  box(white(.7), 1828, 630, 42, 7);
  box(white(.12), 1566, 672, 342, 1);
  for (let k = 0; k < 14; k++) {
    const Y = 690 + k * 26;
    box(white(.3), 1580, Y - 2, 10, 10);
    box(white(.42), 1602, Y, between(56, 116), 6);
    box(white(.24), 1736, Y, between(40, 74), 6);
    box(white(.24), 1840, Y, between(24, 50), 6);
  }

  // The ship's controls, bottom middle: what's left in the capacitor, shield,
  // armour and hull around it, the speed under it, and the modules.
  const X = 850, Y = 980;
  x.fillStyle = 'rgba(6,10,14,.68)'; x.beginPath(); x.arc(X, Y, 96, 0, 7); x.fill();
  const lines = [[88, BLUE, .82], [76, '#c9d3d8', 1], [64, AMBER, 1]];
  for (const [r, color, left] of lines) {
    arc(X, Y, r, 1.1, 1.9, 8, white(.14));
    arc(X, Y, r, 1.1, 1.1 + .8 * left, 8, color);
  }
  for (let k = 0; k < 18; k++) for (let i = 0; i < 4; i++)
    arc(X, Y, 18 + i * 9, k / 9 + .015, k / 9 + .085, 6, k > 13 && i > 0 ? white(.12) : AMBER);
  arc(X, Y, 84, .2, .8, 9, white(.14));
  arc(X, Y, 84, .36, .8, 9, BLUE);
  for (let k = 0; k < 4; k++) arc(X - 122 - (k % 2) * 6, Y - 48 + k * 32, 10, 0, 2, 2, white(.4));
  [[5, 3], [5, 1], [4, 2]].forEach(([count, on], row) => {
    for (let k = 0; k < count; k++) {
      const cx = X + 130 + k * 50 + (row == 1 ? 25 : 0), cy = Y - 48 + row * 48;
      x.fillStyle = 'rgba(6,10,14,.68)'; x.beginPath(); x.arc(cx, cy, 20, 0, 7); x.fill();
      arc(cx, cy, 20, 0, 2, 2.5, k < on ? GREEN : white(.3));
      box(k < on ? GREEN : white(.35), cx - 7, cy - 7, 14, 14);
    }
  });
}
