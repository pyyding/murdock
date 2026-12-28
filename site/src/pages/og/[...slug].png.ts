import type { APIRoute } from 'astro';
import { card } from '../../lib/card';
import { allDocs } from '../../lib/docs';
import { SECTIONS } from '../../lib/sections';

export async function getStaticPaths() {
  const docs = await allDocs();
  return [
    ...docs.map(doc => ({
      params: { slug: doc.id },
      props: { title: doc.id === 'index' ? 'Documentation' : doc.title, section: doc.section === 'using' || doc.section === 'reference' ? 'Docs' : SECTIONS[doc.section] },
    })),
    { params: { slug: 'changelog' }, props: { title: 'Changelog', section: 'Releases' } },
  ];
}

export const GET: APIRoute<{ title: string; section: string }> = ({ props }) => card(props.title, props.section);
