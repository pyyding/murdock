import links from './app-links.json' with { type: 'json' };
import { cli } from './src/lib/cli.ts';

const address = typeof process === 'undefined' ? undefined : process.env.MURDOCK_SITE_URL?.trim();

// On release day write the published version here, '0.1.0'. The links to the source and the downloads follow from it.
const version: Version | '' = '';

type Version = `${number}.${number}.${number}`;
const source = 'https://github.com/pyyding/murdock';
export const filesOf = (v: Version) => ({
  macos: `${source}/releases/download/v${v}/Murdock-${v}.dmg`,
  linux: `${source}/releases/download/v${v}/murdock-${v}-linux-x86_64.tar.gz`,
});

export const site = {
  home: 'launch' as 'holding' | 'launch',

  name: 'Murdock',
  cli,
  tagline: 'PR workbench',
  description: 'Stack and review pull requests on Bitbucket Cloud, GitHub and GitLab. From a desktop app or the command line.',

  url: (address || links.url).replace(/\/+$/, ''),

  version,
  source,
  /** The pages and files there that only make sense once a version is out. */
  github: version && source,

  downloads: version ? filesOf(version) : { macos: '', linux: '' },
};
