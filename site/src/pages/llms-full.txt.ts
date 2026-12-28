import type { APIRoute } from 'astro';
import { allDocs, markdown } from '../lib/docs';

export const GET: APIRoute = async () => new Response((await allDocs()).map(markdown).join('\n'));
