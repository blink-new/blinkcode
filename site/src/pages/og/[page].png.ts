import { getCollection } from 'astro:content';
import { readFile } from 'node:fs/promises';
import sharp from 'sharp';

/** One picture for each page: the logo and the title. */
export async function getStaticPaths() {
  const pages = await getCollection('docs');
  return pages.map(({ id, data }) => ({ params: { page: id }, props: { title: data.title } }));
}

const escaped = (text: string) => text.replace(/[&<>]/g, (sign) => `&#${sign.charCodeAt(0)};`);

function lines(title: string, most = 24) {
  return title.split(' ').reduce<string[]>((all, word) => {
    const last = all.at(-1);
    if (last && `${last} ${word}`.length <= most) all[all.length - 1] = `${last} ${word}`;
    else all.push(word);
    return all;
  }, []);
}

export async function GET({ props }: { props: { title: string } }) {
  const rows = lines(props.title)
    .map((row, at) => `<tspan x="80" y="${360 + at * 86}">${escaped(row)}</tspan>`)
    .join('');
  const text = `<svg xmlns="http://www.w3.org/2000/svg" width="1200" height="630"><rect width="1200" height="630" fill="#0a0a0a"/><text fill="#fff" font-family="DejaVu Sans, Helvetica, Arial, sans-serif" font-size="68" font-weight="700">${rows}</text></svg>`;
  const logo = await sharp(await readFile('src/assets/wordmark-dark.svg'), { density: 200 }).resize({ width: 520 }).png().toBuffer();
  const picture = await sharp(Buffer.from(text)).composite([{ input: logo, left: 80, top: 96 }]).png({ palette: true }).toBuffer();
  return new Response(new Uint8Array(picture), { headers: { 'content-type': 'image/png' } });
}
