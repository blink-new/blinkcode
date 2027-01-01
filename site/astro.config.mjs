import starlight from '@astrojs/starlight';
import { defineConfig } from 'astro/config';

export default defineConfig({
  site: 'https://blink-new.github.io',
  base: '/blinkcode',
  devToolbar: { enabled: false },
  // The logo and the pages lie beside this folder.
  vite: { server: { fs: { allow: ['..'] } } },
  integrations: [
    starlight({
      title: 'Blink Code',
      description: 'The open-source AI coding agent for your terminal.',
      logo: {
        light: '../.github/readme/wordmark-light.svg',
        dark: '../.github/readme/wordmark-dark.svg',
        replacesTitle: true,
      },
      social: [{ icon: 'github', label: 'GitHub', href: 'https://github.com/blink-new/blinkcode' }],
      editLink: { baseUrl: 'https://github.com/blink-new/blinkcode/edit/main/docs/guide/' },
      customCss: ['./src/styles/site.css'],
      // More follow when this page is right.
      sidebar: [{ label: 'Start here', items: [{ label: 'Get started', slug: 'index' }] }],
    }),
  ],
});
