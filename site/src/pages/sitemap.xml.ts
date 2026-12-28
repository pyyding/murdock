import type { APIRoute } from 'astro';
import { absolute, allDocs } from '../lib/docs';

export const GET: APIRoute = async () => {
  const pages = [{ path: '/' }, { path: '/changelog' }, ...(await allDocs())];
  const urls = pages.map((p) => `<url><loc>${absolute(p.path)}</loc>${'checked' in p && p.checked ? `<lastmod>${p.checked}</lastmod>` : ''}</url>`);
  return new Response(`<?xml version="1.0" encoding="UTF-8"?>\n<urlset xmlns="http://www.sitemaps.org/schemas/sitemap/0.9">\n${urls.join('\n')}\n</urlset>\n`);
};
