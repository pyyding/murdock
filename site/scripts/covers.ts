#!/usr/bin/env node
import { execFileSync } from 'node:child_process';
import { createHash } from 'node:crypto';
import { existsSync, globSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join, matchesGlob, relative, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';

const CLI = 'murdock';
export const COMMAND = `${CLI} ([a-z][a-z0-9-]*)`;
const CLI_PAGE = 'docs/cli.md';
const MOST_COVERS = 6;
const MOST_FILES = 20;
export const STORE = 'site/checked.txt';

type Unit = { name: string; text: string };
type Tree = { read: (path: string) => string | null; files: () => string[] };
type Page = { path: string; covers: string[]; body: string; source: string };

export function parsePage(path: string, source: string): Page {
  const [, front = '', body = source] = /^---\n([\s\S]*?\n)---\n([\s\S]*)$/.exec(source) ?? [];
  const list = /^covers:[ \t]*\n((?:[ \t]+-.*\n)*)/m.exec(front)?.[1] ?? '';
  const covers = [...list.matchAll(/-[ \t]+(.+)/g)].map(([, c]) => (c as string).trim().replace(/^(['"])(.*)\1$/, '$2'));
  return { path, covers, body, source };
}

export function commandsIn(body: string) {
  const found = new Set<string>();
  const spans = (text: string) => {
    for (const [, name] of text.matchAll(new RegExp(`\`${COMMAND}`, 'g'))) found.add(name as string);
  };
  const prose = body.replace(/^(```+|~~~+)(.*)\n([\s\S]*?)^\1[ \t]*$/gm, (_, _fence, info, code) => {
    if (/^\s*prompt\b/.test(info)) spans(code);
    else for (const [, name] of code.matchAll(new RegExp(`(?:^|[|&;(])[ \\t]*(?:\\$ )?${COMMAND}`, 'gm'))) found.add(name);
    return '';
  });
  spans(prose);
  return [...found].toSorted();
}

export const githubAnchorOf = (heading: string) =>
  heading
    .toLowerCase()
    .replace(/\[([^\]]*)\]\([^)]*\)/g, '$1')
    .replace(/[^\p{L}\p{N}\p{M}_\- ]/gu, '')
    .replaceAll(' ', '-');

export function section(markdown: string, anchor: string) {
  const seen = new Map<string, number>();
  let fence = '';
  let depth = 0;
  const out: string[] = [];
  for (const line of markdown.split('\n')) {
    const mark = /^\s*(```+|~~~+)/.exec(line)?.[1];
    if (mark && (!fence || mark.startsWith(fence))) fence = fence ? '' : mark;
    const heading = fence || mark ? null : /^(#{1,6})\s+(.*?)\s*#*$/.exec(line);
    if (heading) {
      const [, hashes = '', title = ''] = heading;
      if (depth && hashes.length <= depth) break;
      const plain = githubAnchorOf(title);
      const times = seen.get(plain) ?? 0;
      seen.set(plain, times + 1);
      if (!depth && (times ? `${plain}-${times}` : plain) === anchor) depth = hashes.length;
    }
    if (depth) out.push(line);
  }
  return depth ? out.join('\n').trimEnd() : null;
}

const isGlob = (path: string) => /[*?[{]/.test(path);

export function unitsOf(page: Page, tree: Tree): { units: Unit[]; problems: string[] } {
  const units: Unit[] = [];
  const problems: string[] = [];
  const commands = commandsIn(page.body);
  const cli = commands.length ? (tree.read(CLI_PAGE) ?? '') : '';
  for (const name of commands) {
    const text = section(cli, `${CLI}-${name}`);
    if (text === null) problems.push(`there is no command \`${CLI} ${name}\` in ${CLI_PAGE}`);
    else units.push({ name: `cli:${name}`, text });
  }

  if (page.covers.length > MOST_COVERS) problems.push(`${page.covers.length} covers, and ${MOST_COVERS} is the most: cover what a reader would notice`);
  for (const cover of page.covers) {
    const [path = '', anchor] = cover.split('#');
    if (anchor !== undefined) {
      const text = section(tree.read(path) ?? '', anchor);
      if (text === null) problems.push(`covers ${cover}, and there is no such ${tree.read(path) === null ? 'file' : 'heading'}`);
      else units.push({ name: cover, text });
      continue;
    }
    const files = tree.files();
    const matched = isGlob(path) ? files.filter((f) => matchesGlob(f, path)) : files.filter((f) => f === path);
    if (!matched.length) {
      const folder = files.some((f) => f.startsWith(`${path.replace(/\/$/, '')}/`));
      problems.push(folder ? `covers the folder ${path}: name the files, or use a glob` : `covers ${cover}, and no file matches`);
    } else if (matched.length > MOST_FILES) problems.push(`covers ${cover}, which is ${matched.length} files, and ${MOST_FILES} is the most`);
    else units.push({ name: cover, text: matched.map((f) => `=== ${f}\n${tree.read(f)}`).join('\n') });
  }
  return { units, problems };
}

export const fingerprint = (unit: Unit) => createHash('sha256').update(JSON.stringify([unit.name, unit.text])).digest('hex').slice(0, 12);

const key = (path: string) => path.replace(/^site\/src\/content\/docs\//, '');

export const line = (path: string, unit: Unit) => `${key(path)} ${unit.name} ${fingerprint(unit)}`;

export const storeOf = (tree: Tree) => new Set((tree.read(STORE) ?? '').split('\n').filter((l) => l && !l.startsWith('#')));

const linesOf = (store: Set<string>, path: string) => [...store].filter((l) => l.startsWith(`${key(path)} `)).toSorted();

const HEADER = '# What each docs page was read against: written by `node site/scripts/covers.ts ack PAGE`, never by hand.\n';

export function repository(root: string) {
  const pagesAt = 'site/src/content/docs';
  const git = (...args: string[]) => execFileSync('git', args, { cwd: root, encoding: 'utf8', maxBuffer: 1 << 28, stdio: ['ignore', 'pipe', 'pipe'] });
  const lines = (...args: string[]) => git(...args).split('\n').filter(Boolean);

  let listed: string[] | null = null;
  const now: Tree = {
    read: (path) => (existsSync(join(root, path)) ? readFileSync(join(root, path), 'utf8') : null),
    files: () => (listed ??= lines('ls-files', '--cached', '--others', '--exclude-standard').filter((f) => existsSync(join(root, f)))),
  };
  const at = (rev: string): Tree => {
    let all: string[] | null = null;
    return {
      read: (path) => {
        try {
          return git('show', `${rev}:${path}`);
        } catch {
          return null;
        }
      },
      files: () => (all ??= lines('ls-tree', '-r', '--name-only', rev)),
    };
  };

  const pages = () =>
    globSync(`${pagesAt}/**/*.md`, { cwd: root })
      .toSorted()
      .map((path) => parsePage(path, now.read(path) as string));

  const checkedIn = (path: string) => {
    const pattern = `^${key(path).replace(/[.*+?^${}()|[\]\\]/g, '\\$&')} `;
    const [rev, date] = git('log', '-1', `-G${pattern}`, '--format=%H %cs', '--', STORE).trim().split(' ');
    return rev && date ? { rev, date } : null;
  };

  const sides = (target: string): [Tree, Tree] => {
    const [, from = '', dots, to = ''] = /^(.*?)(\.{2,3})(.*)$/.exec(target) ?? [null, target];
    if (!dots) return [at(git('rev-parse', '--verify', `${from}^{commit}`).trim()), now];
    const [a, b] = [from || 'HEAD', to || 'HEAD'];
    return [at(dots === '...' ? git('merge-base', a, b).trim() : git('rev-parse', a).trim()), at(git('rev-parse', b).trim())];
  };

  return { root, pagesAt, git, now, at, pages, checkedIn, sides };
}

type Repository = ReturnType<typeof repository>;

export function changed(page: Page, before: Tree, after: Tree): { name: string; before: string; after: string }[] {
  const old = new Map(unitsOf(page, before).units.map((u) => [u.name, u.text]));
  const fresh = new Map(unitsOf(page, after).units.map((u) => [u.name, u.text]));
  return [...new Set([...old.keys(), ...fresh.keys()])]
    .map((name) => ({ name, before: old.get(name) ?? '', after: fresh.get(name) ?? '' }))
    .filter((u) => u.before !== u.after);
}

export function check(repo: Repository) {
  const out: string[] = [];
  const store = storeOf(repo.now);
  for (const page of repo.pages()) {
    const { units, problems } = unitsOf(page, repo.now);
    out.push(...problems.map((p) => `${page.path}: ${p}`));
    const unread = units.filter((u) => !store.has(line(page.path, u)));
    if (!unread.length) continue;
    const why = linesOf(store, page.path).length ? `changed since: ${unread.map((u) => u.name).join(', ')}` : 'never checked against the code';
    out.push(`${page.path}: due, ${why}`);
  }
  return out;
}

export function due(repo: Repository, target: string) {
  const [before, after] = repo.sides(target);
  return repo
    .pages()
    .map((page) => ({ path: page.path, units: changed(page, before, after).map((u) => u.name) }))
    .filter((p) => p.units.length);
}

export function pagesFor(repo: Repository, pathOrCliName: string) {
  return repo.pages().filter((page) =>
    pathOrCliName.startsWith('cli:')
      ? commandsIn(page.body).includes(pathOrCliName.slice(4))
      : page.covers.some((c) => {
          const path = c.split('#')[0] ?? '';
          return path === pathOrCliName || (isGlob(path) && matchesGlob(pathOrCliName, path));
        }),
  );
}

/** By its path, its address on the site, or the name `checked.txt` has for it. */
export function pageOf(repo: Repository, name: string) {
  const path = relative(repo.root, resolve(name));
  const id = name.replace(/^\/?docs\//, '');
  const page = repo.pages().find((p) => [path, name].includes(p.path) || key(p.path) === name || p.path === `${repo.pagesAt}/${id}.md`);
  if (!page) throw new Error(`there is no page ${name} under ${repo.pagesAt}`);
  return page;
}

function showDiff(unit: { before: string; after: string }) {
  const dir = mkdtempSync(join(tmpdir(), 'covers-'));
  try {
    writeFileSync(join(dir, 'before'), `${unit.before}\n`);
    writeFileSync(join(dir, 'after'), `${unit.after}\n`);
    execFileSync('git', ['diff', '--no-index', '--no-ext-diff', '-U2', 'before', 'after'], { cwd: dir, encoding: 'utf8' });
    return '';
  } catch (theyDiffer) {
    const linesNamingTheTwoFiles = 4;
    return String((theyDiffer as { stdout: string }).stdout).split('\n').slice(linesNamingTheTwoFiles).join('\n');
  } finally {
    rmSync(dir, { recursive: true });
  }
}

export function ack(repo: Repository, page: Page) {
  const { units, problems } = unitsOf(page, repo.now);
  if (problems.length) throw new Error(problems.map((p) => `${page.path}: ${p}`).join('\n'));
  const store = storeOf(repo.now);
  const was = linesOf(store, page.path);
  const fresh = units.map((u) => line(page.path, u));
  for (const l of was) store.delete(l);
  for (const l of fresh) store.add(l);
  writeFileSync(join(repo.root, STORE), HEADER + [...store].toSorted().map((l) => `${l}\n`).join(''));
  if (fresh.every((l) => was.includes(l))) return `${page.path}: was not due`;
  const since = was.length ? repo.checkedIn(page.path) : null;
  const what = since ? changed(page, repo.at(since.rev), repo.now) : [];
  return [`${page.path}: checked against ${units.map((u) => u.name).join(', ') || 'nothing: it covers no code'}`, ...what.map((u) => `\n--- ${u.name}\n${showDiff(u)}`)].join('\n');
}

export function report(repo: Repository, target: string) {
  const [before, after] = repo.sides(target);
  const [storeWas, storeIs] = [storeOf(before), storeOf(after)];
  const edited: string[] = [];
  const acked: string[] = [];
  for (const path of after.files().filter((f) => f.startsWith(`${repo.pagesAt}/`) && f.endsWith('.md'))) {
    const [was, is] = [before.read(path), after.read(path)];
    if (is === null) continue;
    if (was !== is) {
      edited.push(`  ${path}${was === null ? ' (new)' : ''}`);
      continue;
    }
    if (linesOf(storeWas, path).join() === linesOf(storeIs, path).join()) continue;
    const sizes = changed(parsePage(path, is), before, after).map((u) => {
      const marks = showDiff(u).split('\n');
      return `${u.name} +${marks.filter((l) => l[0] === '+').length} -${marks.filter((l) => l[0] === '-').length}`;
    });
    acked.push(`  ${path}: ${sizes.join(', ') || 'nothing it covers changed here'}`);
  }
  return [
    edited.length ? `Edited, so read each against the change:\n${edited.join('\n')}` : 'No page was edited.',
    acked.length ? `Marked as still right without an edit, so ask whether that is believable:\n${acked.join('\n')}` : 'No page was marked as still right.',
  ].join('\n');
}

function main() {
  const [call, ...args] = process.argv.slice(2);
  const repo = repository(fileURLToPath(new URL('../..', import.meta.url)));
  const target = args[0] ?? 'main...HEAD';
  if (call === 'check') {
    const problems = check(repo);
    if (problems.length) {
      throw new Error(`${problems.join('\n')}\n\nRead each page that is due against what changed. Edit it if it is wrong, then in either case:\n  node site/scripts/covers.ts ack PAGE`);
    }
    console.log('docs: every page was checked against the code it describes');
  } else if (call === 'diff') {
    const pages = due(repo, target);
    console.log(pages.map((p) => `${p.path}: ${p.units.join(', ')}`).join('\n') || 'No page describes what this changes.');
  } else if (call === 'for' && args[0]) {
    console.log(pagesFor(repo, args[0]).map((p) => p.path).join('\n') || 'No page covers it.');
  } else if (call === 'ack' && args.length) {
    for (const page of args.map((name) => pageOf(repo, name))) console.log(ack(repo, page));
  } else if (call === 'report') {
    console.log(report(repo, target));
  } else {
    throw new Error('covers.ts check | diff [TARGET] | for PATH|cli:NAME | ack PAGE… | report [TARGET]');
  }
}

if (process.argv[1] === fileURLToPath(import.meta.url)) {
  try {
    main();
  } catch (error) {
    console.error(error instanceof Error ? error.message : error);
    process.exit(1);
  }
}
