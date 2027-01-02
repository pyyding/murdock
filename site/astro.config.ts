import { satteri } from '@astrojs/markdown-satteri';
import { defineConfig, fontProviders } from 'astro/config';
import { site } from './site.config';
import { hastPlugins, mdastPlugins } from './src/lib/markdown';

const home = (process.env.SITE_HOME ?? site.home) === 'launch' ? 'Launch' : 'Holding';

export default defineConfig({
  vite: {
    // In the page a script costs no request, and scripts/ships.ts lets no other into the site.
    build: { assetsInlineLimit: (file, content) => file.endsWith('.js') || content.length < 5120 },
    resolve: { alias: { '#home': new URL(`./src/components/${home}.astro`, import.meta.url).pathname } },
  },
  site: site.url,
  trailingSlash: 'never',
  build: { format: 'file', inlineStylesheets: 'always' },
  devToolbar: { enabled: false },
  image: { service: { entrypoint: './src/lib/images.ts' } },
  markdown: {
    processor: satteri({ mdastPlugins, hastPlugins, features: { smartPunctuation: false } }),
    shikiConfig: { themes: { light: 'github-light-high-contrast', dark: 'github-dark-high-contrast' }, defaultColor: 'light-dark()' },
  },
  fonts: [
    {
      provider: fontProviders.local(),
      name: 'Arimo',
      cssVariable: '--font-text',
      fallbacks: ['Arial', 'sans-serif'],
      options: {
        variants: [
          { src: ['./src/assets/fonts/arimo.woff2'], weight: '400 700', style: 'normal' },
          { src: ['./src/assets/fonts/arimo-italic.woff2'], weight: '400 700', style: 'italic' },
        ],
      },
    },
  ],
});
