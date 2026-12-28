import links from './app-links.json' with { type: 'json' };

const address = typeof process === 'undefined' ? undefined : process.env.MURDOCK_SITE_URL?.trim();

export const site = {
  home: 'holding' as 'holding' | 'launch',

  name: 'Murdock',
  cli: 'murdock',
  tagline: 'PR workbench',
  description: 'Stack and review pull requests on Bitbucket Cloud, GitHub and GitLab. From a desktop app or the command line.',

  url: (address || links.url).replace(/\/+$/, ''),

  github: '',

  downloads: { macos: '', linux: '' },
};
