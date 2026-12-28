import { ipcMain } from 'electron';

export function registerGitServiceAPI() {
  ipcMainHandle('git.continueMerge', (_, options) => continueMerge(options));
  ipcMainOn('openDeepLink', (_event, url) => open(url));
  ipcMain.handle('show-context-menu', async (event, options) => menu(options));
  ipcMain.on('restart', () => app.relaunch());
}
