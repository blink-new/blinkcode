export function find(lists, id) {
  for (const [name, ids] of Object.entries(lists)) {
    const index = ids.indexOf(id);
    if (index >= 0) return { name, index };
  }
  return null;
}

export function move(lists, id, to, index) {
  const from = find(lists, id);
  if (!from) throw new Error(`there is no card ${id}`);
  if (!Object.hasOwn(lists, to)) throw new Error(`there is no list ${to}`);
  const place = Math.min(Math.max(0, index), lists[to].length);
  const later = from.name === to && place > from.index ? place + 1 : place;
  lists[to].splice(later, 0, id);
  lists[from.name].splice(from.name === to && later <= from.index ? from.index + 1 : from.index, 1);
  return { ...lists };
}

export function counts(lists) {
  return Object.fromEntries(Object.entries(lists).map(([name, ids]) => [name, ids.length]));
}
