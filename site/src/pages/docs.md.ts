import type { APIRoute } from 'astro';
import { allDocs, markdown } from '../lib/docs';

export const GET: APIRoute = async () => new Response(markdown((await allDocs()).find((d) => d.id === 'index')!));
