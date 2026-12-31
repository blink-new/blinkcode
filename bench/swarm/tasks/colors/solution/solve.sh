#!/bin/sh
# benchmark data, not for training, canary 7c1e0b52-4a0e-4c39-9d0a-6a8e2f5d9b11
cat > /app/colors/parse.js <<'END_OF_FILE'
const NAMES = {
  black: '#000000', white: '#ffffff', red: '#ff0000', lime: '#00ff00', blue: '#0000ff', gray: '#808080',
  orange: '#ffa500', purple: '#800080', navy: '#000080', teal: '#008080', transparent: '#00000000',
};
const NUMBER = String.raw`[+-]?(?:\d+(?:\.\d+)?|\.\d+)`;
const cut = (value, most) => Math.min(most, Math.max(0, value));

export function parseColor(text) {
  const bare = text.trim().toLowerCase();
  if (Object.hasOwn(NAMES, bare)) return parseColor(NAMES[bare]);
  return fromHex(bare) ?? fromFunction(bare);
}

function fromHex(text) {
  if (!/^#(?:[0-9a-f]{3,4}|[0-9a-f]{6}|[0-9a-f]{8})$/.test(text)) return null;
  const digits = text.length < 6 ? text.slice(1).replace(/./g, '$&$&') : text.slice(1);
  const [r, g, b, alpha = 255] = digits.match(/../g).map((pair) => parseInt(pair, 16));
  return { rgb: [r, g, b], alpha: alpha / 255 };
}

function fromFunction(text) {
  const found = /^(rgb|hsl)a?\((.*)\)$/.exec(text);
  if (!found) return null;
  const value = `(${NUMBER}(?:%|deg)?)`;
  const commas = new RegExp(`^\\s*${value}\\s*,\\s*${value}\\s*,\\s*${value}\\s*(?:,\\s*${value}\\s*)?$`);
  const spaces = new RegExp(`^\\s*${value}\\s+${value}\\s+${value}\\s*(?:/\\s*${value}\\s*)?$`);
  const parts = commas.exec(found[2]) ?? spaces.exec(found[2]);
  if (!parts) return null;
  const [one, two, three, last = '1'] = parts.slice(1);
  if (last.endsWith('deg')) return null;
  const alpha = cut(last.endsWith('%') ? parseFloat(last) / 100 : Number(last), 1);
  const rgb = found[1] === 'rgb' ? rgbOf([one, two, three]) : hslOf([one, two, three]);
  return rgb && { rgb, alpha };
}

function rgbOf(parts) {
  const percents = parts.filter((part) => part.endsWith('%')).length;
  if (parts.some((part) => part.endsWith('deg')) || (percents && percents < 3)) return null;
  return parts.map((part) => Math.round(cut(percents ? (parseFloat(part) / 100) * 255 : Number(part), 255)));
}

function hslOf([hue, saturation, light]) {
  if (hue.endsWith('%') || !saturation.endsWith('%') || !light.endsWith('%')) return null;
  const [s, l] = [saturation, light].map((part) => cut(parseFloat(part), 100) / 100);
  const h = ((parseFloat(hue) % 360) + 360) % 360;
  return [0, 8, 4].map((n) => {
    const k = (n + h / 30) % 12;
    return Math.round(255 * (l - s * Math.min(l, 1 - l) * Math.max(-1, Math.min(k - 3, 9 - k, 1))));
  });
}

export function toHex(rgb, alpha = 1) {
  const values = alpha < 1 ? [...rgb, alpha * 255] : rgb;
  return `#${values.map((value) => Math.round(cut(value, 255)).toString(16).padStart(2, '0')).join('')}`;
}
END_OF_FILE
cat > /app/colors/spaces.js <<'END_OF_FILE'
function hue([r, g, b], most, span) {
  if (span === 0) return 0;
  const sixth = most === r ? (g - b) / span : most === g ? 2 + (b - r) / span : 4 + (r - g) / span;
  return (sixth * 60 + 360) % 360;
}

export function rgbToHsl(rgb) {
  const [most, least] = [Math.max(...rgb), Math.min(...rgb)];
  const light = (most + least) / 510;
  const room = 255 * (1 - Math.abs(2 * light - 1));
  return [hue(rgb, most, most - least), most === least ? 0 : ((most - least) / room) * 100, light * 100];
}

export function hslToRgb([h, s, l]) {
  const a = (s / 100) * Math.min(l / 100, 1 - l / 100);
  return [0, 8, 4].map((n) => {
    const k = (n + h / 30) % 12;
    return 255 * (l / 100 - a * Math.max(-1, Math.min(k - 3, 9 - k, 1)));
  });
}

export function rgbToHsv(rgb) {
  const [most, least] = [Math.max(...rgb), Math.min(...rgb)];
  return [hue(rgb, most, most - least), most ? ((most - least) / most) * 100 : 0, (most / 255) * 100];
}

export function hsvToRgb([h, s, v]) {
  return [5, 3, 1].map((n) => {
    const k = (n + h / 60) % 6;
    return 255 * (v / 100) * (1 - (s / 100) * Math.max(0, Math.min(k, 4 - k, 1)));
  });
}

const WHITE = [0.95047, 1, 1.08883];

export function rgbToLab(rgb) {
  const [r, g, b] = rgb.map((value) => {
    const part = value / 255;
    return part <= 0.04045 ? part / 12.92 : ((part + 0.055) / 1.055) ** 2.4;
  });
  const [x, y, z] = [
    0.4124564 * r + 0.3575761 * g + 0.1804375 * b,
    0.2126729 * r + 0.7151522 * g + 0.072175 * b,
    0.0193339 * r + 0.119192 * g + 0.9503041 * b,
  ].map((value, at) => {
    const part = value / WHITE[at];
    return part > 216 / 24389 ? Math.cbrt(part) : (part * (24389 / 27) + 16) / 116;
  });
  return [116 * y - 16, 500 * (x - y), 200 * (y - z)];
}

export function labToRgb([l, a, b]) {
  const y = (l + 16) / 116;
  const [x1, y1, z1] = [y + a / 500, y, y - b / 200].map((part, at) => {
    const cube = part ** 3;
    return WHITE[at] * (cube > 216 / 24389 ? cube : (116 * part - 16) / (24389 / 27));
  });
  return [
    3.2404542 * x1 - 1.5371385 * y1 - 0.4985314 * z1,
    -0.969266 * x1 + 1.8760108 * y1 + 0.041556 * z1,
    0.0556434 * x1 - 0.2040259 * y1 + 1.0572252 * z1,
  ].map((value) => {
    const part = value <= 0.0031308 ? value * 12.92 : 1.055 * value ** (1 / 2.4) - 0.055;
    return Math.min(255, Math.max(0, part * 255));
  });
}

export function rgbToCmyk(rgb) {
  const most = Math.max(...rgb);
  if (most === 0) return [0, 0, 0, 100];
  return [...rgb.map((value) => (1 - value / most) * 100), (1 - most / 255) * 100];
}
END_OF_FILE
cat > /app/colors/contrast.js <<'END_OF_FILE'
export function luminance(rgb) {
  const [r, g, b] = rgb.map((value) => {
    const part = value / 255;
    return part <= 0.04045 ? part / 12.92 : ((part + 0.055) / 1.055) ** 2.4;
  });
  return 0.2126 * r + 0.7152 * g + 0.0722 * b;
}

export function contrast(a, b) {
  const [low, high] = [luminance(a), luminance(b)].sort((x, y) => x - y);
  return (high + 0.05) / (low + 0.05);
}

export function level(a, b, isLarge = false) {
  const found = contrast(a, b);
  if (found >= (isLarge ? 4.5 : 7)) return 'AAA';
  return found >= (isLarge ? 3 : 4.5) ? 'AA' : 'fail';
}

export function textOn(background) {
  const [black, white] = [[0, 0, 0], [255, 255, 255]];
  return contrast(black, background) >= contrast(white, background) ? black : white;
}

export function readable(color, background, wanted = 4.5) {
  if (contrast(color, background) >= wanted) return color;
  const end = textOn(background);
  let mix = color;
  for (let step = 1; step <= 100; step += 1) {
    mix = color.map((value, at) => Math.round(value + ((end[at] - value) * step) / 100));
    if (contrast(mix, background) >= wanted) break;
  }
  return mix;
}

export function over(front, alpha, back) {
  return front.map((value, at) => Math.round(value * alpha + back[at] * (1 - alpha)));
}
END_OF_FILE
cat > /app/colors/palettes.js <<'END_OF_FILE'
export function mix(a, b, share = 0.5) {
  const part = Math.min(1, Math.max(0, share));
  return a.map((value, at) => Math.round(value + (b[at] - value) * part));
}

export function scale(stops, count) {
  if (stops.length < 1 || count < 1) throw new RangeError('at least one stop and one color');
  return Array.from({ length: count }, (_, at) => {
    const place = count === 1 ? 0 : (at / (count - 1)) * (stops.length - 1);
    const from = Math.min(Math.floor(place), stops.length - 1);
    return mix(stops[from], stops[Math.min(from + 1, stops.length - 1)], place - from);
  });
}

export function nearest(color, palette) {
  let best = -1;
  let least = Infinity;
  palette.forEach((other, at) => {
    const far = [2, 4, 3].reduce((sum, weight, part) => sum + weight * (color[part] - other[part]) ** 2, 0);
    if (far < least) [best, least] = [at, far];
  });
  return best;
}

export function common(pixels, count) {
  const counts = new Map();
  for (const pixel of pixels) {
    const key = pixel.join();
    const entry = counts.get(key) ?? { pixel: [...pixel], times: 0 };
    entry.times += 1;
    counts.set(key, entry);
  }
  return [...counts.values()].sort((a, b) => b.times - a.times).slice(0, count).map((entry) => entry.pixel);
}

function longest(box) {
  const sides = [0, 1, 2].map((part) => {
    const [low, high] = box.reduce(([l, h], pixel) => [Math.min(l, pixel[part]), Math.max(h, pixel[part])], [Infinity, -Infinity]);
    return high - low;
  });
  const size = Math.max(...sides);
  return { size, part: sides.indexOf(size) };
}

export function reduce(pixels, count) {
  let boxes = pixels.length ? [[...pixels]] : [];
  while (boxes.length && boxes.length < count) {
    const sides = boxes.map(longest);
    const most = Math.max(...sides.map((side) => side.size));
    if (most === 0) break;
    const at = sides.findIndex((side) => side.size === most);
    const sorted = boxes[at].toSorted((a, b) => a[sides[at].part] - b[sides[at].part]);
    const half = Math.ceil(sorted.length / 2);
    boxes = boxes.toSpliced(at, 1, sorted.slice(0, half), sorted.slice(half));
  }
  return boxes.map((box) => [0, 1, 2].map((part) => Math.round(box.reduce((sum, pixel) => sum + pixel[part], 0) / box.length)));
}
END_OF_FILE
cat > /app/colors/terminal.js <<'END_OF_FILE'
const STEPS = [0, 95, 135, 175, 215, 255];

export function from256(number) {
  if (!Number.isInteger(number) || number < 16 || number > 255) throw new RangeError(`no color ${number}`);
  if (number >= 232) return Array(3).fill(8 + 10 * (number - 232));
  const at = number - 16;
  return [Math.floor(at / 36), Math.floor(at / 6) % 6, at % 6].map((step) => STEPS[step]);
}

export function to256(rgb) {
  let [best, least] = [16, Infinity];
  for (let number = 16; number < 256; number += 1) {
    const far = from256(number).reduce((sum, value, at) => sum + (value - rgb[at]) ** 2, 0);
    if (far < least) [best, least] = [number, far];
  }
  return best;
}

export function paint(text, { color, background, bold, underline } = {}, depth = 'full') {
  const one = (code, rgb) => (depth === '256' ? `${code};5;${to256(rgb)}` : `${code};2;${rgb.join(';')}`);
  const codes = [bold && '1', underline && '4', color && one(38, color), background && one(48, background)].filter(Boolean);
  if (depth === 'none' || !codes.length) return text;
  const start = `\x1b[${codes.join(';')}m`;
  return `${start}${text.replaceAll('\x1b[0m', `\x1b[0m${start}`)}\x1b[0m`;
}

export function strip(text) {
  return text.replace(/\x1b\[[\d;]*m/g, '');
}

export function width(text) {
  return strip(text).length;
}
END_OF_FILE
