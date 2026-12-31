const ROLES = ['viewer', 'editor', 'owner'];
const NEEDS = { read: 'viewer', write: 'editor', share: 'owner', delete: 'owner', name: 'viewer' };
const own = (table, key) => (table && Object.hasOwn(table, key) ? table[key] : undefined);
const strength = (role) => ROLES.indexOf(role);

export function roleOn(state, person, card) {
  if (card !== undefined && !Object.hasOwn(state.cards, card)) throw new Error(`there is no card ${card}`);
  const onCards = Object.values(state.cards).map((people) => own(people, person));
  const roles = [own(state.people, person), ...(card === undefined ? onCards : [own(state.cards[card], person)])];
  return ROLES.findLast((role) => roles.includes(role)) ?? null;
}

export function can(state, person, action, card) {
  if (!Object.hasOwn(NEEDS, action)) throw new Error(`there is no action ${action}`);
  if (action === 'name' && !state.removed.includes(person)) {
    if (Object.values(state.cards).some((people) => own(people, person))) return true;
  }
  return strength(roleOn(state, person, card)) >= strength(NEEDS[action]);
}

export function invite(state, by, person, role, card) {
  if (!ROLES.includes(role)) throw new Error(`there is no role ${role}`);
  if (!can(state, by, 'share', card) || strength(role) > strength(roleOn(state, by, card))) {
    throw new Error(`${by} can't share this`);
  }
  const removed = state.removed.filter((other) => other !== person);
  if (card === undefined) return { ...state, removed, people: { ...state.people, [person]: role } };
  return { ...state, removed, cards: { ...state.cards, [card]: { ...state.cards[card], [person]: role } } };
}
