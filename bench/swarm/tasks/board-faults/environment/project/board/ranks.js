const LOW = 96; // One below a: there is nothing at this place.
const HIGH = 123; // One above z.

export function between(before, after) {
  if (before !== null && after !== null && before >= after) throw new Error('the ranks are in the wrong order');
  let start = '';
  let isBelow = after !== null;
  for (let at = 0; ; at += 1) {
    const low = before !== null && before.startsWith(start) && at < before.length ? before.charCodeAt(at) : LOW;
    const high = isBelow && at < after.length ? after.charCodeAt(at) : HIGH;
    const [first, last] = [low + 1, high - 1];
    if (first <= last) return start + String.fromCharCode(Math.floor((first + last) / 2));
    const next = low === LOW ? LOW + 1 : low;
    start += String.fromCharCode(next);
  }
}

export function spread(count) {
  let length = 1;
  while (25 * 26 ** (length - 1) < count) length += 1;
  const all = 25 * 26 ** (length - 1);
  return Array.from({ length: count }, (_, at) => {
    // The last letter has 25 values, as it can't be a; the ones before it have 26.
    let left = Math.floor(((at + 0.5) * all) / count);
    let text = String.fromCharCode(98 + (left % 25));
    left = Math.floor(left / 25);
    for (let place = 1; place < length; place += 1) {
      text = String.fromCharCode(97 + (left % 26)) + text;
      left = Math.floor(left / 26);
    }
    return text;
  });
}
