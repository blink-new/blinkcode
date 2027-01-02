import { pages, plain } from '../plain';

export async function GET() {
  return new Response((await pages()).map(plain).join('\n---\n\n'));
}
