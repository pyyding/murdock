import { getCollection } from 'astro:content';
import { site } from '../../site.config';

export const COMING_SOON = 'Downloads for macOS and Linux are coming soon.';
export const offered = [
  { name: 'macOS', to: site.downloads.macos },
  { name: 'Linux (x86-64)', to: site.downloads.linux },
].filter((d) => d.to);
export const released = offered.length > 0;

const newestFirst = (a: string, b: string) => b.localeCompare(a, undefined, { numeric: true });
/** A release's notes are on main before it is published: those newer than `version` wait. */
export const releases = async () =>
  (await getCollection('changelog', ({ id }) => newestFirst(id, site.version) >= 0)).toSorted((a, b) => newestFirst(a.id, b.id));
