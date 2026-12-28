import { getCollection, type CollectionEntry } from 'astro:content';
import { repository } from '../../scripts/covers.ts';
import { site } from '../../site.config';
import { COMING_SOON, offered } from './releases';
import { SECTIONS, type Section } from './sections';

export interface Doc {
  id: string;
  path: string;
  title: string;
  nav: string;
  description: string;
  section: Section;
  body: string;
  checked: string | null;
  source: string;
  downloads: boolean;
  entry: CollectionEntry<'docs'> | CollectionEntry<'reference'>;
}

const repo = repository(new URL('..', `file://${process.cwd()}/`).pathname);

const pathOf = (id: string) => (id === 'index' ? '/docs' : `/docs/${id}`);

async function load(): Promise<Doc[]> {
  const written = await getCollection('docs', ({ data }) => import.meta.env.DEV || !data.draft);
  const order = Object.keys(SECTIONS);
  const docs = written
    .toSorted((a, b) => order.indexOf(a.data.section) - order.indexOf(b.data.section) || a.data.order - b.data.order)
    .map((entry): Doc => {
      const { title, nav = title, description, section, downloads } = entry.data;
      const source = `${repo.pagesAt}/${entry.id}.md`;
      return { id: entry.id, path: pathOf(entry.id), title, nav, description, section, downloads, source, entry, body: entry.body ?? '', checked: repo.checkedIn(source)?.date ?? null };
    });
  const [cli] = await getCollection('reference');
  if (cli) {
    const source = 'docs/cli.md';
    docs.push({
      id: cli.id,
      path: pathOf(cli.id),
      title: 'CLI reference',
      nav: 'CLI',
      description: `Look up ${site.cli} commands, their flags and what they can change.`,
      section: 'reference',
      body: (cli.body ?? '').replace(/^# .*\n+/, '').replace(/^<!--[\s\S]*?-->\n+/, ''),
      checked: repo.git('log', '-1', '--format=%cs', '--', source).trim() || null,
      source,
      downloads: false,
      entry: cli,
    });
  }
  return docs;
}

let loaded: Promise<Doc[]> | undefined;
export const allDocs = () => (import.meta.env.DEV ? load() : (loaded ??= load()));

export const absolute = (path: string) => new URL(path, site.url).href;

const pictures = import.meta.glob<{ default: ImageMetadata }>('/src/content/docs/**/*.{avif,webp,png,jpg,svg}', { eager: true });

const downloads = offered.map((d) => `[Download for ${d.name}](${d.to})`).join(' · ') || COMING_SOON;

export function markdown(doc: Doc): string {
  const folder = `/src/content/docs/${doc.id}`.replace(/[^/]*$/, '');
  const body = doc.body
    .replaceAll('](/llms.txt)', `](${absolute('/llms.txt')})`)
    .replaceAll(/(!\[[^\]]*\]\()([^)\s]+)\)/g, (all, start: string, src: string) => {
      const found = src.startsWith('/') ? src : pictures[new URL(src, `file://${folder}`).pathname]?.default.src;
      return found ? `${start}${absolute(found)})` : all;
    })
    .replaceAll(/(?<!!)(\[[^\]]*\]\()\/docs([^)#\s]*)(#[^)\s]*)?\)/g, (_, start: string, path: string, hash = '') => `${start}${absolute(`/docs${path}.md`)}${hash})`);
  return `---\ntitle: ${JSON.stringify(doc.title)}\ndescription: ${JSON.stringify(doc.description)}\nurl: ${absolute(doc.path)}\n---\n\n# ${doc.title}\n\n${doc.downloads ? `${downloads}\n\n` : ''}${body.trim()}\n`;
}

export const bySection = (docs: Doc[]) =>
  (Object.entries(SECTIONS) as [Section, string][])
    .map(([key, title]) => ({ title, docs: docs.filter((d) => d.section === key) }))
    .filter((s) => s.docs.length);
