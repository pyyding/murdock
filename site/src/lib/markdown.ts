import { existsSync, readFileSync } from 'node:fs';
import { basename } from 'node:path';
import { defineHastPlugin, defineMdastPlugin } from 'satteri';
import { pointsOf } from '../../scripts/pictures.mjs';
import { COMMAND } from '../../scripts/covers.ts';
import { site } from '../../site.config';

const escape = (text: string) => text.replaceAll('&', '&amp;').replaceAll('<', '&lt;').replaceAll('"', '&quot;');

const prompts = defineMdastPlugin({
  name: 'copy-prompt',
  code(node) {
    if (node.lang !== 'prompt') return;
    // An empty line would end the HTML and the rest would be read as Markdown.
    const text = escape(node.value).replaceAll('\n', '&#10;');
    const title = escape(node.meta || 'Prompt for your agent');
    return {
      raw: `<figure class="prompt"><figcaption><b>${title}</b><button type="button" data-copy>Copy prompt</button></figcaption><pre tabindex="0"><code>${text}</code></pre></figure>`,
      mdxExpressions: false,
    };
  },
});

const recordings = defineMdastPlugin({
  name: 'recordings',
  image(node) {
    if (!/\.(mp4|webm)$/.test(node.url)) return;
    const src = escape(node.url);
    return { raw: `<video controls muted playsinline preload="metadata" src="${src}" aria-label="${escape(node.alt ?? '')}"></video>`, mdxExpressions: false };
  },
});

const media = new URL('../content/docs/media/', import.meta.url);
// Both are in the page and the theme shows one: a lazy picture that is not shown is not fetched.
const bothThemes = defineMdastPlugin({
  name: 'both-themes',
  image(node, ctx) {
    const dark = node.url.replace(/\.webp$/, '-dark.webp');
    if (dark === node.url || /^\/|^\w+:/.test(dark) || !existsSync(new URL(basename(dark), media))) return;
    ctx.setField(node, 'data', { hProperties: { class: 'if-light' } });
    ctx.insertAfter(node, { type: 'image', url: dark, alt: node.alt, data: { hProperties: { class: 'if-dark' } } });
  },
});

const pictures = () => {
  let first = true;
  return defineHastPlugin({
    name: 'pictures',
    element: {
      filter: ['h2', 'h3', 'h4', 'img'],
      visit(node, ctx) {
        const src = String(node.properties.src ?? '');
        if (node.tagName !== 'img') first = false;
        if (!src || /^\/|^\w+:|\.svg$/.test(src)) return;
        const { width } = pointsOf(readFileSync(new URL(basename(src), media)), src);
        ctx.setProperty(node, 'style', `max-width: ${width}px`);
        for (let up = ctx.parent(node); up?.type === 'element'; up = ctx.parent(up)) if (up.tagName === 'td') return;
        ctx.setProperty(node, 'widths', [720, 1080, 1440, 2560].filter((w) => w < width * 2).concat(width * 2));
        ctx.setProperty(node, 'format', 'avif');
        ctx.setProperty(node, 'quality', 80);
        ctx.setProperty(node, 'sizes', `(max-width: 760px) min(100vw, ${width}px), ${Math.min(width, 720)}px`);
        if (first && !node.properties.className && !node.properties.class) {
          ctx.setProperty(node, 'loading', 'eager');
          ctx.setProperty(node, 'fetchpriority', 'high');
        }
        first = false;
      },
    },
  });
};

const longCode = defineMdastPlugin({
  name: 'long-code',
  inlineCode(node, ctx) {
    if (node.value.length > 28) ctx.setField(node, 'data', { hProperties: { class: 'long' } });
  },
});

const commandLinks = () => {
  const named = new Set<string>();
  return defineMdastPlugin({
    name: 'command-links',
    inlineCode(node, ctx) {
      const name = new RegExp(`^${COMMAND}`).exec(node.value)?.[1];
      if (!name || named.has(name)) return;
      for (let up = ctx.parent(node); up && up.type !== 'root'; up = ctx.parent(up)!) {
        if (up.type === 'link' || up.type === 'heading') return;
      }
      named.add(name);
      return { type: 'link', url: `/docs/reference/cli#${site.cli}-${name}`, children: [{ type: 'inlineCode', value: node.value }] };
    },
  });
};

const notInTheText = defineMdastPlugin({
  name: 'not-in-the-text',
  heading(node, ctx) {
    if (node.depth === 1) ctx.removeNode(node);
  },
  html(node, ctx) {
    if (node.value.startsWith('<!--')) ctx.removeNode(node);
  },
});

export const mdastPlugins = [prompts, recordings, bothThemes, commandLinks, longCode, notInTheText];
export const hastPlugins = [pictures];
