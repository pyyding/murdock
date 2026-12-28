/** The colours of the docs in each theme. A variable that is only in one falls back where it is used. */
export const theme = {
  light: { bg: '#f3f1ec', ink: '#121412', soft: '#62605a', line: '#12141221', thumb: '#12141240', code: '#eae7df', red: '#bf3418', 'if-light': 'block', 'if-dark': 'none' },
  dark: { bg: '#121412', ink: '#f3f1ec', logo: '#fcfcfc', soft: '#a7a49b', line: '#f3f1ec24', thumb: '#f3f1ec40', code: '#1c1e1c', red: '#ff7657', 'if-light': 'none', 'if-dark': 'block' },
};

const vars = (of: Record<string, string>) => Object.entries(of).map(([name, value]) => `--${name}:${value}`).join(';');

export const themeStyles = [
  `:root{color-scheme:light dark;${vars(theme.light)}}`,
  `@media (prefers-color-scheme:dark){:root:not([data-theme=light]){${vars(theme.dark)}}}`,
  `:root[data-theme=dark]{color-scheme:dark;${vars(theme.dark)}}`,
  ':root[data-theme=light]{color-scheme:light}',
].join('');
