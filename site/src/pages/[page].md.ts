import { pages, plain } from '../plain';

export async function getStaticPaths() {
  return (await pages()).map((entry) => ({ params: { page: entry.id }, props: { entry } }));
}

export function GET({ props }: { props: { entry: Parameters<typeof plain>[0] } }) {
  return new Response(plain(props.entry), { headers: { 'content-type': 'text/markdown; charset=utf-8' } });
}
