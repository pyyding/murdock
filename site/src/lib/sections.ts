import { site } from '../../site.config';

export const SECTIONS = {
  start: 'Start',
  setup: 'Setup',
  bitbucket: 'On Bitbucket',
  using: `Using ${site.name}`,
  agents: 'Agents',
  reference: 'Reference',
};

export type Section = keyof typeof SECTIONS;
