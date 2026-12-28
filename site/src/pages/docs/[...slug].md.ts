import type { APIRoute } from 'astro';
import { allDocs, markdown, type Doc } from '../../lib/docs';

export async function getStaticPaths() {
  return (await allDocs()).filter((doc) => doc.id !== 'index').map((doc) => ({ params: { slug: doc.id }, props: { doc } }));
}

export const GET: APIRoute<{ doc: Doc }> = ({ props }) => new Response(markdown(props.doc));
