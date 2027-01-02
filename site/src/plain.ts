import { getCollection, type CollectionEntry } from 'astro:content';

const site = 'https://blink-new.github.io/blinkcode';
/** As in the list at the side. A page that isn't named here comes last. */
const order = ['index', 'models', 'permissions', 'mcp', 'from-claude-code', 'settings'];

export async function pages() {
  const all = await getCollection('docs');
  const place = (id: string) => (order.indexOf(id) + 1 || order.length + 1);
  return all.sort((one, other) => place(one.id) - place(other.id));
}

export const address = (id: string) => `${site}/${id}.md`;

/** A page as Markdown, with addresses that work from anywhere. */
export function plain({ data, body = '' }: CollectionEntry<'docs'>) {
  const text = body
    .replace(/!\[([^\]]*)\]\(\.\.\/\.\.\/(\.github\/[^)]+)\)/g, '![$1](https://raw.githubusercontent.com/blink-new/blinkcode/main/$2)')
    .replace(/\]\(([a-z-]+)\.md(#[^)]*)?\)/g, (_, page, part = '') => `](${address(page)}${part})`);
  return `# ${data.title}\n\n> ${data.description}\n\n${text.trim()}\n`;
}
