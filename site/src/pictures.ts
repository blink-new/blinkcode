import { defineRouteMiddleware } from '@astrojs/starlight/route-data';

/** The picture that other sites show beside a link to the page. */
export const onRequest = defineRouteMiddleware((context) => {
  const { entry, head } = context.locals.starlightRoute;
  const picture = new URL(`/blinkcode/og/${entry.id || 'index'}.png`, context.site).href;
  const tag = (attrs: Record<string, string>) => head.push({ tag: 'meta', attrs, content: '' });
  tag({ property: 'og:image', content: picture });
  tag({ property: 'og:image:width', content: '1200' });
  tag({ property: 'og:image:height', content: '630' });
  tag({ property: 'og:image:alt', content: entry.data.title });
  tag({ name: 'twitter:image', content: picture });
});
