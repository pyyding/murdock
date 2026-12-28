import { backoffice } from './backoffice';
import type { Env } from './env';
import { receive, sweep } from './reports';

export default {
  async fetch(request, env) {
    const { pathname } = new URL(request.url);
    if (pathname === '/api/v1/feedback') return receive('feedback', request, env);
    if (pathname === '/api/v1/crash') return receive('crash', request, env);
    if (pathname === '/backoffice' || pathname.startsWith('/backoffice/')) return backoffice(request, env);
    return Response.json({ error: 'There is nothing at this address.' }, { status: 404 });
  },

  async scheduled(controller, env) {
    await sweep(env.DB, controller.scheduledTime);
  },
} satisfies ExportedHandler<Env>;
