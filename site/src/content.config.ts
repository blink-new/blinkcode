import { docsSchema } from '@astrojs/starlight/schema';
import { glob } from 'astro/loaders';
import { defineCollection } from 'astro:content';

// The pages lie in `docs/guide`, where they can be read on GitHub too.
export const collections = {
  docs: defineCollection({ loader: glob({ base: '../docs/guide', pattern: '**/*.{md,mdx}' }), schema: docsSchema() }),
};
