const SIGNS = { '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;', "'": '&#39;' };

export function thread(comments) {
  const known = new Map(comments.map((comment) => [comment.id, { ...comment, replies: [] }]));
  const tops = [];
  for (const comment of known.values()) {
    const parent = isTop(comment, known) ? null : known.get(comment.parent);
    if (!parent) tops.push(comment);
    else if (!parent.parent) parent.replies.push(comment);
  }
  const sort = (list) => list.sort((a, b) => a.at - b.at || (a.id < b.id ? -1 : 1));
  for (const comment of known.values()) sort(comment.replies);
  return sort(tops);
}

function isTop(comment, known) {
  const seen = new Set([comment.id]);
  let least = comment.id;
  for (let above = known.get(comment.parent); above; above = known.get(above.parent)) {
    if (above.id === comment.id) return least === comment.id;
    if (seen.has(above.id)) return false;
    seen.add(above.id);
    if (above.id < least) least = above.id;
  }
  return !known.has(comment.parent);
}

export function format(text) {
  return text
    .replace(/[&"']/g, (sign) => SIGNS[sign])
    .replace(/(?<![\w@&#;])@(\w+)/g, '<b>@$1</b>')
    .replace(/\r?\n/g, '<br>');
}

export function render(tree) {
  if (!tree.length) return '';
  return `<ul>${tree.map((comment) => `<li>${format(comment.text)}${render(comment.replies)}</li>`).join('')}</ul>`;
}
