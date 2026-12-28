# The site

Astro builds every page to a file and Cloudflare serves them. One small Worker (`worker/`) does what
files cannot: it takes feedback and crash reports from the app, and shows them to the owner at
`/backoffice`. Every command here installs the packages when they are missing or older than
the lockfile:

| | |
|---|---|
| `npm run dev` | The pages, reloading as you edit. No API |
| `npm run preview` | The built site, the API and the backoffice in Cloudflare's own runtime, on this machine |
| `npm run check` | Types, lint, tests, the build, every link between pages, and that no docs page is due. Must pass before a commit |

`npm run preview` reads its two secrets from `.dev.vars`, which git ignores:

```sh
printf 'REPORTS_KEY=local\nADMIN_SECRET=local-secret-local-secret\n' > .dev.vars
```

- **`site.config.ts`** holds what is a decision: the name, the addresses, and which home page is
  live. A blank address hides what would link to it.
- The site and app use the documentation address in `app-links.json`. To use another HTTPS origin,
  set `MURDOCK_SITE_URL` in the site build environment and the same variable in GitHub Actions for the release.
  `site.yml` does not read it: that puts the site up at the domain in `wrangler.jsonc`.
- **On launch day** set `home` to `'launch'`, and fill in `github` and `downloads`.
  `SITE_HOME=launch npm run preview` shows that page before then. Its posters are in
  `src/components/launch/`; one links to its docs page once that page exists.
- Logos and icons are copies of `brand/`; fonts are in `src/assets/fonts` with their licence.

## Writing a docs page

Add one file under `src/content/docs/`. Its path is its address: `bitbucket/cli.md` is
`/docs/bitbucket/cli`. The navigation, previous and next, the `.md` beside it, `llms.txt`, the
sitemap, search and the picture a shared link shows all follow from it.

```yaml
---
title: A command line for Bitbucket Cloud pull requests   # the h1 and the search result, at most 60
description: At most 155 characters.
nav: Command line          # only where the title is too long for the navigation
section: bitbucket         # src/lib/sections.ts
order: 9
covers:                    # what it describes, beyond the commands in its text
  - docs/stack-merge.md#what-it-is-not
  - crates/core/src/stack/setup.rs
draft: true                # only `npm run dev` shows it
downloads: true            # the Download buttons above the text
---
```

- The title is the `h1`, so the text starts with a sentence and its headings with `##`.
- Links to other pages are `/docs/…`. The first `murdock NAME` on a page links the command by itself.
- A picture is in `media/`: `![what it shows](./media/list.webp)`. `just docs-shots [NAME…]` makes every
  one again from a made-up team (`scripts/docs-world.sh`), never anyone's real data. A new picture is a
  window size, a crop and the steps to it in `scripts/docs-shots.sh`, not a screenshot by hand. Each is at
  twice the pixels and shows at its size in points, as wide as the text at most; a press shows it whole. With a `list-dark.webp` of the same size beside it,
  the page shows the one of the theme in force; it still names only `list.webp`. A recording goes in `public/docs-media/`:
  `![what it shows](/docs-media/sync.mp4)`.
- Text for a reader's agent is a code block named `prompt`, with its title after it. The button copies
  exactly what is written.

  ````md
  ```prompt Sync after a merge
  Run `murdock sync --dry-run` and show me what it would do.
  ```
  ````

### When the code changes

A page covers the commands in its code (their part of `docs/cli.md`) and what `covers` lists: a
section of a document, a file, or a glob of at most 20. `checked.txt` holds a fingerprint of each of
those per page, as it was when the page was last read. When one no longer matches, the page is
**due** and `just docs-due`, `scripts/check.sh` and `npm run check` fail. Git merges `checked.txt` by
keeping both sides' lines, so two branches that ack one page for different changes do not clash.

| `node site/scripts/covers.ts` | |
|---|---|
| `check` | Every page that is due and why, and every cover that points at nothing |
| `diff [TARGET]` | The pages a change may make wrong. `main...HEAD` when left out |
| `for PATH` or `for cli:sync` | The pages that describe this, before you change it |
| `ack PAGE…` | You read the page and it is right now: shows what changed, writes its lines in `checked.txt` |
| `report [TARGET]` | For a reviewer: pages edited, and pages acked without an edit |

Never write `checked.txt` by hand. An ack with no edit needs a reason in the commit's description.

## Publishing it

`.github/workflows/site.yml` does it: a push to `main` that changes `site/`, `docs/cli.md` or
`release/notes/` runs `npm run check`, applies new database migrations and deploys. To run it by hand:
Actions › site › Run workflow.

### The first time

Only the owner can do these, and nothing here has been run against a real account.

1. The domain is in the Cloudflare account and says Active under Domains. In this directory:

   ```sh
   npm ci && npx wrangler login && npx wrangler d1 create murdock-site --update-config=false
   ```

   The last one prints a `database_id`. It is no secret. Put it in `wrangler.jsonc`, in the entry that
   is there. Without it Wrangler finds the database by its name.

2. Publish from here once: the token in step 4 may only change a Worker that is there. This makes the
   Worker, the DNS record and the certificate, and the site is public at once. If it asks to replace a
   DNS record for the domain, look at that record first: a push replaces it without asking.

   ```sh
   npm run deploy
   ```

3. The two secrets. `REPORTS_KEY` is the same text as the release build's `MURDOCK_REPORTS_KEY`;
   `ADMIN_SECRET` is your password for `/backoffice`. Make each one, keep it in your password
   manager, and paste it when asked:

   ```sh
   openssl rand -base64 32
   npx wrangler secret put REPORTS_KEY
   npx wrangler secret put ADMIN_SECRET
   ```

4. The token for GitHub: Cloudflare › Manage account › Account API tokens › Create Token, with only this:

   | On | Permission | For |
   |---|---|---|
   | this account | Workers Scripts: Edit (newer name: Workers, `Editor`) | the deploy |
   | this account | D1: Edit | the migrations |
   | the zone `getmurdock.com` | Workers Routes: Edit | the domain |

   Give both to the public repository. The first asks for the token, the second for the account ID,
   which `npx wrangler whoami` shows:

   ```sh
   gh secret set CLOUDFLARE_API_TOKEN --repo OWNER/REPO
   gh secret set CLOUDFLARE_ACCOUNT_ID --repo OWNER/REPO
   gh workflow run site.yml --repo OWNER/REPO
   ```

   Until both are there, the workflow says so and stays green.

## Reports

- `POST /api/v1/feedback` and `/api/v1/crash`, as `worker/validate.ts` reads them. The key is in every
  copy of the app, so it only keeps passers-by out: everything is checked, capped and limited.
- Ten a minute from one address, by Cloudflare's rate limiter: nothing is stored about the address,
  and it is rough, which is enough. A thousand a day from everyone together, counted exactly in the
  database, since that is what protects it. Past either, the app is told when to try again.
- Reports are deleted after 180 days.
- A new `ADMIN_SECRET` logs everyone out.

## Where things are

| | |
|---|---|
| `src/pages`, `src/layouts`, `src/components` | The pages |
| `src/lib/theme.ts`, `src/components/Theme.astro` | The docs' colours in light and dark, and the reader's choice, kept in their browser |
| `src/lib/docs.ts` | What is derived from the docs: order, dates, Markdown |
| `src/lib/markdown.ts` | What the docs' Markdown does beyond Markdown |
| `/docs/reference/cli`, `/changelog` | Made from `docs/cli.md` and `release/notes/` at build time |
| `worker/`, `migrations/`, `test/` | The API, the backoffice, their database and tests |
| `scripts/covers.ts`, `checked.txt` | Docs and the code they describe, and what each page was read against |
| `scripts/built.ts` | What is checked on the built site |

### Share previews

The build makes a 1200 × 630 PNG for the home page, the changelog and each published guide.
A new guide gets its title, section and description from its front matter. Check the output in
`dist/og.png` and `dist/og/` after `npm run check`. The check also verifies each page’s image,
description and alternative text. When the design changes, bump the image version in
`src/layouts/Base.astro` so clients can fetch the new card.

Run `./scripts/holding-fonts.sh` after changing the holding page copy or source fonts. It uses
`uv` to regenerate the two small web fonts and the full title face used for share images.
