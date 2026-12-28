import { cloudflareTest, readD1Migrations } from '@cloudflare/vitest-plugin';
import { defineConfig } from 'vitest/config';
import { unstable_readConfig } from 'wrangler';

const configPath = './wrangler.jsonc';
const { ratelimits } = unstable_readConfig({ config: configPath });

export default defineConfig({
  plugins: [
    cloudflareTest(async () => ({
      wrangler: { configPath },
      miniflare: {
        bindings: {
          REPORTS_KEY: 'a-key-for-tests',
          ADMIN_SECRET: 'a-secret-for-the-tests-only',
          LIMITS: Object.fromEntries(ratelimits.map(({ name, simple }) => [name, simple])),
          MIGRATIONS: await readD1Migrations(new URL('./migrations', import.meta.url).pathname),
        },
      },
    })),
  ],
  test: {
    include: ['test/*.test.ts'],
    // Each vitest worker starts its own workerd, and several at once miss vitest's 90 s start timeout under load.
    maxWorkers: 1,
  },
});
