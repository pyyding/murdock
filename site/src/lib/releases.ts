import { getCollection } from 'astro:content';
import { site } from '../../site.config';

export const COMING_SOON = 'Downloads for macOS and Linux are coming soon.';
export const offered = [
  { name: 'macOS', to: site.downloads.macos },
  { name: 'Linux', to: site.downloads.linux },
].filter((d) => d.to);
export const released = offered.length > 0;

export const releases = async () => (await getCollection('changelog')).toSorted((a, b) => b.id.localeCompare(a.id, undefined, { numeric: true }));
