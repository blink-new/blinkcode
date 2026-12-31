#!/bin/sh
# benchmark data, not for training, canary 7c1e0b52-4a0e-4c39-9d0a-6a8e2f5d9b11
cat > /app/charts/scales.js <<'END_OF_FILE'
export function linear([d0, d1], [r0, r1]) {
  const scale = (value) => (d0 === d1 ? (r0 + r1) / 2 : r0 + ((value - d0) / (d1 - d0)) * (r1 - r0));
  scale.invert = (place) => (r0 === r1 ? (d0 + d1) / 2 : d0 + ((place - r0) / (r1 - r0)) * (d1 - d0));
  return scale;
}

// Steps below 1 are kept as their inverse, which is a whole number and so exact.
function step(low, high, count) {
  const raw = (high - low) / count;
  const power = Math.floor(Math.log10(raw));
  const part = raw / 10 ** power;
  const times = part >= Math.sqrt(50) ? 10 : part >= Math.sqrt(10) ? 5 : part >= Math.SQRT2 ? 2 : 1;
  return power < 0 ? { below: 10 ** -power / times } : { above: times * 10 ** power };
}

const at = (size, index) => (size.above ? index * size.above : index / size.below) || 0;
const index = (size, value) => (size.above ? value / size.above : value * size.below);

export function ticks(low, high, count = 5) {
  if (!(low < high)) return low === high ? [low] : [];
  const size = step(low, high, count);
  const [first, last] = [Math.ceil(index(size, low) - 1e-9), Math.floor(index(size, high) + 1e-9)];
  return Array.from({ length: Math.max(0, last - first + 1) }, (_, n) => at(size, first + n));
}

export function nice(low, high, count = 5) {
  if (low === high) return nice(low - 1, high + 1, count);
  const size = step(low, high, count);
  return [at(size, Math.floor(index(size, low) + 1e-9)), at(size, Math.ceil(index(size, high) - 1e-9))];
}

export function band(names, [r0, r1], padding = 0.1) {
  const places = new Map(names.map((name, n) => [name, n]));
  const size = (r1 - r0) / (names.length + padding || 1);
  const scale = (name) => (places.has(name) ? r0 + size * (padding + places.get(name)) : undefined);
  scale.width = size * (1 - padding);
  return scale;
}
END_OF_FILE
cat > /app/charts/lines.js <<'END_OF_FILE'
const round = (value) => Math.round(value * 100) / 100 || 0;
const pair = ([x, y]) => `${round(x)},${round(y)}`;

function parts(points) {
  const found = [[]];
  for (const point of points) {
    if (point === null) found.push([]);
    else found.at(-1).push(point);
  }
  return found.filter((part) => part.length);
}

const straight = (part) => (part.length === 1 ? `M${pair(part[0])}h0` : `M${part.map(pair).join('L')}`);

export function line(points) {
  return parts(points).map(straight).join('');
}

export function area(points, base) {
  return parts(points)
    .map((part) => `M${[...part, [part.at(-1)[0], base], [part[0][0], base]].map(pair).join('L')}Z`)
    .join('');
}

function tangents(part) {
  const wide = part.slice(1).map(([x], at) => x - part[at][0]);
  const slopes = part.slice(1).map(([, y], at) => (y - part[at][1]) / wide[at]);
  const inner = slopes.slice(1).map((after, at) => {
    const before = slopes[at];
    const mean = (before * wide[at + 1] + after * wide[at]) / (wide[at] + wide[at + 1]);
    return (Math.sign(before) + Math.sign(after)) * Math.min(Math.abs(before), Math.abs(after), Math.abs(mean) / 2);
  });
  const first = (3 * slopes[0] - inner[0]) / 2;
  const last = (3 * slopes.at(-1) - inner.at(-1)) / 2;
  return [first, ...inner, last];
}

function curved(part) {
  if (part.length < 3) return straight(part);
  const slopes = tangents(part);
  const curves = part.slice(1).map(([x, y], at) => {
    const [x0, y0] = part[at];
    const third = (x - x0) / 3;
    return `C${[[x0 + third, y0 + third * slopes[at]], [x - third, y - third * slopes[at + 1]], [x, y]].map(pair).join(' ')}`;
  });
  return `M${pair(part[0])}${curves.join('')}`;
}

export function smooth(points) {
  return parts(points).map(curved).join('');
}
END_OF_FILE
cat > /app/charts/shapes.js <<'END_OF_FILE'
const round = (value) => Math.round(value * 100) / 100 || 0;

export function bar(x, y, width, height, radius = 0) {
  if (!width || !height) return '';
  const [bottom, top] = height < 0 ? [y, y - height] : [y + height, y];
  const side = height < 0 ? -1 : 1;
  const r = Math.min(radius, width / 2, Math.abs(height));
  const [left, right] = [round(x), round(x + width)];
  if (r <= 0) return `M${left},${round(bottom)}V${round(top)}H${right}V${round(bottom)}Z`;
  return (
    `M${left},${round(bottom)}V${round(top + side * r)}Q${left},${round(top)} ${round(x + r)},${round(top)}` +
    `H${round(x + width - r)}Q${right},${round(top)} ${right},${round(top + side * r)}V${round(bottom)}Z`
  );
}

export function arc(cx, cy, outer, inner, from, to) {
  const at = (radius, angle) => {
    const turn = ((angle - 90) * Math.PI) / 180;
    return `${round(cx + radius * Math.cos(turn))},${round(cy + radius * Math.sin(turn))}`;
  };
  const curve = (radius, large, sweep, angle) => `A${round(radius)},${round(radius)} 0 ${large} ${sweep} ${at(radius, angle)}`;
  if (to - from >= 360) {
    const ring = (radius, sweep) => `M${at(radius, from)}${curve(radius, 0, sweep, from + 180)}${curve(radius, 0, sweep, from)}Z`;
    return ring(outer, 1) + (inner > 0 ? ring(inner, 0) : '');
  }
  if (to <= from) return '';
  const large = to - from > 180 ? 1 : 0;
  const back = inner > 0 ? `L${at(inner, to)}${curve(inner, large, 0, from)}` : `L${round(cx)},${round(cy)}`;
  return `M${at(outer, from)}${curve(outer, large, 1, to)}${back}Z`;
}

export function slices(values, gap = 0) {
  const sizes = values.map((value) => (value > 0 ? value : 0));
  const whole = sizes.reduce((sum, value) => sum + value, 0);
  let at = 0;
  return sizes.map((value) => {
    const size = whole ? (value / whole) * 360 : 0;
    const half = Math.min(gap, size) / 2;
    const slice = { from: at + half, to: at + size - half };
    at += size;
    return slice;
  });
}
END_OF_FILE
cat > /app/charts/labels.js <<'END_OF_FILE'
const NARROW = new Set("ijltf.,:;'| ");
const WIDE = new Set('mwMW');

export function short(value) {
  const size = Math.abs(value);
  const sign = value < 0 ? '-' : '';
  for (const [name, unit] of [['B', 1e9], ['M', 1e6], ['k', 1e3]]) {
    // What the next smaller unit would round to a thousand belongs here.
    const least = unit === 1e3 ? 999.995 : unit - unit / 20_000;
    if (size >= least) return `${sign}${Math.round((size / unit) * 10) / 10}${name}`;
  }
  const rounded = Math.round(size * 100) / 100;
  return rounded === 0 ? '0' : `${sign}${rounded}`;
}

function widthOfSign(sign) {
  if (NARROW.has(sign)) return 0.3;
  if (WIDE.has(sign)) return 0.9;
  return /\p{Lu}/u.test(sign) ? 0.7 : 0.56;
}

export function widthOf(text, size = 12) {
  return Array.from(text).reduce((sum, sign) => sum + widthOfSign(sign), 0) * size;
}

export function fit(text, width, size = 12) {
  if (widthOf(text, size) <= width) return text;
  let kept = '';
  for (const sign of text) {
    if (widthOf(`${kept + sign}…`, size) > width) break;
    kept += sign;
  }
  return widthOf('…', size) <= width ? `${kept.trimEnd()}…` : '';
}

export function every(labels, space, size = 12) {
  const widest = Math.max(0, ...labels.map((label) => widthOf(label, size)));
  return Math.max(1, Math.ceil((widest + 4) / space - 1e-9));
}

export function spread(places, height, from, to) {
  const [first, last] = [from + height / 2, to - height / 2];
  const order = places.map((place, at) => at).sort((a, b) => places[a] - places[b] || a - b);
  const found = new Array(places.length);
  if ((places.length - 1) * height > last - first) {
    order.forEach((index, at) => {
      found[index] = first + ((last - first) * at) / (places.length - 1);
    });
    return found;
  }
  let before = first - height;
  for (const index of order) {
    before = Math.max(places[index], before + height);
    found[index] = before;
  }
  let after = last + height;
  for (const index of order.toReversed()) {
    after = Math.min(found[index], after - height);
    found[index] = after;
  }
  return found;
}
END_OF_FILE
cat > /app/charts/data.js <<'END_OF_FILE'
const isNumber = (value) => typeof value === 'number' && Number.isFinite(value);

export function series(rows, x, ys) {
  return ys.map((name) => ({ name, points: rows.map((row) => (isNumber(row[name]) ? [row[x], row[name]] : null)) }));
}

export function extent(list) {
  let found = null;
  for (const { points } of list) {
    for (const point of points) {
      if (point) found = found ? [Math.min(found[0], point[1]), Math.max(found[1], point[1])] : [point[1], point[1]];
    }
  }
  return found;
}

export function stack(list) {
  const length = Math.max(0, ...list.map((one) => one.points.length));
  const xs = Array.from({ length }, (_, at) => list.map((one) => one.points[at]).find(Boolean)?.[0]);
  const [up, down] = [new Array(length).fill(0), new Array(length).fill(0)];
  return list.map(({ name, points }) => ({
    name,
    points: Array.from({ length }, (_, at) => {
      const value = points[at]?.[1] ?? 0;
      const side = value < 0 ? down : up;
      const from = side[at];
      side[at] += value;
      return [xs[at], from, side[at]];
    }),
  }));
}

const WAYS = {
  sum: (values) => values.reduce((sum, value) => sum + value, 0),
  count: (values) => values.length,
  mean: (values) => (values.length ? WAYS.sum(values) / values.length : null),
  min: (values) => (values.length ? values.reduce((a, b) => Math.min(a, b)) : null),
  max: (values) => (values.length ? values.reduce((a, b) => Math.max(a, b)) : null),
};

export function group(rows, key, value, how = 'sum') {
  if (!Object.hasOwn(WAYS, how)) throw new Error(`there is no way ${how}`);
  const groups = new Map();
  for (const row of rows) {
    if (!groups.has(row[key])) groups.set(row[key], []);
    if (isNumber(row[value])) groups.get(row[key]).push(row[value]);
  }
  return Array.from(groups, ([name, values]) => [name, WAYS[how](values)]);
}

export function largest(pairs, count, rest = 'Other') {
  if (pairs.length <= count) return pairs;
  const order = pairs.map((_, at) => at).sort((a, b) => pairs[b][1] - pairs[a][1] || a - b);
  const kept = new Set(order.slice(0, Math.max(0, count - 1)));
  const others = pairs.filter((_, at) => !kept.has(at)).reduce((sum, [, value]) => sum + value, 0);
  return [...pairs.filter((_, at) => kept.has(at)), [rest, others]];
}
END_OF_FILE
cat > /app/charts/chart.js <<'END_OF_FILE'
import { extent, series, stack } from './data.js';
import { every, short } from './labels.js';
import { line } from './lines.js';
import { band, linear, nice, ticks } from './scales.js';
import { arc, bar, slices } from './shapes.js';

const COLORS = ['#4269d0', '#efb118', '#ff725c', '#6cc5b0'];
const SIGNS = { '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;' };
const escape = (text) => String(text).replace(/[&<>"]/g, (sign) => SIGNS[sign]);
const round = (value) => Math.round(value * 100) / 100 || 0;

export function chart(rows, { kind, x, y, width = 600, height = 300, colors = COLORS, title } = {}) {
  const draw = { line: lines, bar: bars, pie }[Object.hasOwn({ line: 1, bar: 1, pie: 1 }, kind) ? kind : ''];
  if (!draw) throw new Error(`there is no chart ${kind}`);
  const list = series(rows, x, [y].flat());
  const about = { rows, x, list, width, height, color: (at) => escape(colors[at % colors.length]) };
  const isEmpty = extent(kind === 'pie' ? list.slice(0, 1) : list) === null;
  const inside = isEmpty ? empty(width, height) : draw(about);
  return [
    `<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 ${width} ${height}" width="${width}" height="${height}" role="img">`,
    title ? `<title>${escape(title)}</title>` : '',
    inside,
    '</svg>',
  ].join('');
}

const empty = (width, height) => `<text x="${round(width / 2)}" y="${round(height / 2)}" text-anchor="middle">No data</text>`;

function frame({ rows, x, width, height }, [low, high], places, step) {
  const [bottom, top] = nice(low, high);
  const scale = linear([bottom, top], [height - 30, 10]);
  const grid = ticks(bottom, top).map((value) => {
    const at = round(scale(value));
    return `<line class="grid" x1="40" x2="${width - 10}" y1="${at}" y2="${at}"/><text class="y" x="34" y="${at}" text-anchor="end">${escape(short(value))}</text>`;
  });
  const names = rows.map((row) => String(row[x]));
  const nth = every(names, step);
  const below = names.map((name, at) => (at % nth ? '' : `<text class="x" x="${round(places[at])}" y="${height - 10}" text-anchor="middle">${escape(name)}</text>`));
  return { scale, text: [...grid, ...below].join('') };
}

function lines(about) {
  const { rows, list, width, color } = about;
  const step = rows.length > 1 ? (width - 50) / (rows.length - 1) : width - 50;
  const places = rows.map((_, at) => (rows.length > 1 ? 40 + at * step : 40 + (width - 50) / 2));
  const { scale, text } = frame(about, extent(list), places, step);
  const paths = list.map(({ points }, at) => {
    const drawn = points.map((point, index) => point && [places[index], scale(point[1])]);
    return `<path class="line" fill="none" stroke="${color(at)}" d="${line(drawn)}"/>`;
  });
  return text + paths.join('');
}

function bars(about) {
  const { rows, list, width, color } = about;
  const slots = band(rows.map((_, at) => at), [40, width - 10], 0.1);
  const places = rows.map((_, at) => slots(at) + slots.width / 2);
  const stacked = stack(list);
  const ends = stacked.flatMap((one) => one.points.flatMap((point) => [point[1], point[2]]));
  const { scale, text } = frame(about, [Math.min(0, ...ends), Math.max(0, ...ends)], places, slots.width / 0.9);
  const paths = stacked.flatMap(({ points }, at) =>
    points.map(([, from, to], index) => {
      const [top, bottom] = [scale(Math.max(from, to)), scale(Math.min(from, to))];
      const d = from === to ? '' : bar(slots(index), top, slots.width, bottom - top);
      return d && `<path class="bar" fill="${color(at)}" d="${d}"/>`;
    }),
  );
  return text + paths.join('');
}

function pie({ rows, x, list, width, height, color }) {
  const values = list[0].points.map((point) => Math.max(0, point?.[1] ?? 0));
  if (!values.some(Boolean)) return empty(width, height);
  const radius = Math.min(width, height) / 2 - 10;
  return slices(values)
    .map(({ from, to }, at) => {
      if (!values[at]) return '';
      const d = arc(width / 2, height / 2, radius, 0, from, to);
      return `<path class="slice" fill="${color(at)}" d="${d}"><title>${escape(`${rows[at][x]}: ${short(values[at])}`)}</title></path>`;
    })
    .join('');
}
END_OF_FILE
