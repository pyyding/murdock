import type { APIRoute } from 'astro';
import { absolute } from '../lib/docs';

export const GET: APIRoute = () => new Response(`User-agent: *\nDisallow: /backoffice\nDisallow: /api/\n\nSitemap: ${absolute('/sitemap.xml')}\n`);
