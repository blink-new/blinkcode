export function parse(query) {
  const conditions = [];
  for (const [, minus, field, quoted, plain] of query.matchAll(/(-)?(?:(label|by|list|before|after):)?(?:"([^"]*)"?|([^\s"]+))/gi)) {
    const value = (quoted ?? plain).toLowerCase();
    if (value) conditions.push({ not: Boolean(minus), field: field?.toLowerCase() ?? 'title', value });
  }
  return conditions;
}

function holds(card, { field, value }) {
  if (field === 'label') return card.labels.some((label) => label.toLowerCase() === value);
  if (field === 'before') return Boolean(card.due) && card.due < value;
  if (field === 'after') return Boolean(card.due) && card.due >= value;
  if (field === 'title') return card.title.toLowerCase().includes(value);
  return (card[field] ?? '').toLowerCase() === value;
}

export function filter(cards, query) {
  const conditions = parse(query);
  return cards.filter((card) => conditions.filter((condition) => condition.field !== 'label').every((condition) => holds(card, condition) !== condition.not) && (conditions.every((condition) => condition.field !== 'label') || conditions.some((condition) => condition.field === 'label' && (condition.not || holds(card, condition)))));
}
