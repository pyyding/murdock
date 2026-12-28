import { readFile } from 'node:fs/promises';
import { glob } from 'astro/loaders';
import { z } from 'astro/zod';
import { defineCollection } from 'astro:content';
import { SECTIONS } from './lib/sections';

const docs = defineCollection({
  loader: glob({ base: './src/content/docs', pattern: '**/*.md' }),
  schema: z.strictObject({
    title: z.string().max(60),
    description: z.string().max(155),
    nav: z.string().max(32).optional(),
    section: z.enum(Object.keys(SECTIONS) as [keyof typeof SECTIONS, ...(keyof typeof SECTIONS)[]]),
    order: z.number(),
    draft: z.boolean().default(false),
    downloads: z.boolean().default(false),
    covers: z.array(z.string()).default([]),
  }),
});

const reference = defineCollection({
  loader: {
    name: 'public-cli',
    async load({ store, renderMarkdown, config, watcher }) {
      const file = new URL('../docs/cli.md', config.root);
      async function loadReference() {
        const body = await readFile(file, 'utf8');
        store.set({ id: 'reference/cli', data: {}, body, rendered: await renderMarkdown(body, { fileURL: file }) });
      }
      await loadReference();
      watcher?.add(file.pathname);
      watcher?.on('change', async (path) => { if (path === file.pathname) await loadReference(); });
    },
  },
});

const changelog = defineCollection({
  loader: glob({ base: '../release/notes', pattern: '*.md', generateId: ({ entry }) => entry.replace(/\.md$/, '') }),
});

export const collections = { docs, reference, changelog };
