import { isDeepStrictEqual } from 'node:util';

export function merge(base, mine, theirs) {
  const cards = {};
  const conflicts = [];
  for (const id of new Set([...Object.keys(base), ...Object.keys(mine), ...Object.keys(theirs)])) {
    const [old, own, other] = [base, mine, theirs].map((side) => (Object.hasOwn(side, id) ? side[id] : null));
    if (own && other) {
      cards[id] = mergeCard(id, old ?? {}, own, other, conflicts);
      continue;
    }
    const left = own ?? other;
    if (!left) continue;
    if (!old) cards[id] = left;
    else if (left !== old) {
      cards[id] = left;
      conflicts.push(id);
    }
  }
  return { cards, conflicts: conflicts.sort() };
}

function mergeCard(id, old, own, other, conflicts) {
  const card = {};
  for (const field of new Set([...Object.keys(own), ...Object.keys(other), ...Object.keys(old)])) {
    const [was, one, two] = [old[field], own[field], other[field]];
    const value = two !== undefined ? two : one;
    if (value !== undefined) card[field] = value;
    if (![two, was].some((known) => isDeepStrictEqual(one, known)) && !isDeepStrictEqual(two, was)) {
      conflicts.push(`${id}.${field}`);
    }
  }
  return card;
}
