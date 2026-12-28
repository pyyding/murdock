import type { APIRoute } from 'astro';
import { site } from '../../site.config';
import { absolute, allDocs, bySection } from '../lib/docs';

export const GET: APIRoute = async () => {
  const sections = bySection(await allDocs());
  return new Response(
    [
      `# ${site.name}`,
      `> ${site.description}`,
      `Every page below is Markdown. All of them in one file: ${absolute('/llms-full.txt')}`,
      ...sections.map((s) => `## ${s.title}\n\n${s.docs.map((d) => `- [${d.title}](${absolute(`${d.path}.md`)}): ${d.description}`).join('\n')}`),
    ].join('\n\n') + '\n',
  );
};
