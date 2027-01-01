import starlight from '@astrojs/starlight';
import { defineConfig } from 'astro/config';

const base = '/blinkcode';

/** The pages name each other as files, so that the links work on GitHub too. */
function linksToPages() {
  const visit = (node) => {
    const page = node.tagName === 'a' && /^([a-z-]+)\.md(#.*)?$/.exec(node.properties.href ?? '');
    if (page) node.properties.href = `${base}/${page[1] === 'index' ? '' : `${page[1]}/`}${page[2] ?? ''}`;
    node.children?.forEach(visit);
  };
  return visit;
}

export default defineConfig({
  site: 'https://blink-new.github.io',
  base,
  devToolbar: { enabled: false },
  // The pages and their pictures lie beside this folder.
  vite: { server: { fs: { allow: ['..'] } } },
  markdown: { rehypePlugins: [linksToPages] },
  integrations: [
    starlight({
      title: 'Blink Code',
      description: 'The open-source AI coding agent for your terminal.',
      logo: {
        light: './src/assets/wordmark-light.svg',
        dark: './src/assets/wordmark-dark.svg',
        replacesTitle: true,
      },
      head: [
        {
          // Dark is the start, as in a terminal. Whoever has chosen something else keeps it.
          tag: 'script',
          content:
            "try{if(localStorage.getItem('starlight-theme')===null){localStorage.setItem('starlight-theme','dark');document.documentElement.dataset.theme='dark'}}catch{}",
        },
      ],
      social: [{ icon: 'github', label: 'GitHub', href: 'https://github.com/blink-new/blinkcode' }],
      editLink: { baseUrl: 'https://github.com/blink-new/blinkcode/edit/main/site/' },
      routeMiddleware: './src/pictures.ts',
      customCss: ['./src/styles/site.css'],
      expressiveCode: { defaultProps: { frame: 'none' }, styleOverrides: { borderRadius: '0.5rem' } },
      sidebar: [
        { label: 'Start here', items: ['index', 'models', 'permissions'] },
        { label: 'Make it yours', items: ['mcp', 'from-claude-code', 'settings'] },
      ],
    }),
  ],
});
