/** The address a page is served at: a build names it after its file. */
export const addressOf = (url: URL) => url.pathname.replace(/(\/index)?\.html$/, '') || '/';
