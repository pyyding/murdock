import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import { existsSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { dirname, join } from 'node:path';
import { after, beforeEach, test } from 'node:test';
import { ack, check, commandsIn, due, pageOf, pagesFor, parsePage, report, repository, section, githubAnchorOf, STORE } from './covers.ts';

const made = [];
let root = '';
let repo = repository(process.cwd());
const PAGE = 'site/src/content/docs/stacks.md';
const ATTRIBUTES = readFileSync(new URL('../.gitattributes', import.meta.url), 'utf8');

const write = (path, text) => {
  mkdirSync(dirname(join(root, path)), { recursive: true });
  writeFileSync(join(root, path), text);
};
const git = (...args) => execFileSync('git', ['-c', 'user.name=t', '-c', 'user.email=t@example.com', '-c', 'commit.gpgsign=false', ...args], { cwd: root, encoding: 'utf8' });
const commit = (message) => {
  git('add', '-A');
  git('commit', '-qm', message);
};
const page = (covers, body = 'Run `murdock sync`.') => `---\ntitle: Stacks\ncovers:\n${covers.map((c) => `  - ${c}\n`).join('')}---\n\n${body}\n`;
const thePage = () => parsePage(PAGE, readFileSync(join(root, PAGE), 'utf8'));
const cli = (sync = 'Syncs.', push = 'Pushes.') => `# CLI\n\n### murdock sync\n\n${sync}\n\n### murdock push\n\n${push}\n`;

beforeEach(() => {
  root = mkdtempSync(join(tmpdir(), 'covers-test-'));
  made.push(root);
  git('init', '-qb', 'main');
  write('site/.gitattributes', ATTRIBUTES);
  write('docs/cli.md', cli());
  write('docs/model.md', '# Model\n\n## Parents\n\nOne parent.\n\n### Why\n\nOne fact.\n\n## Undo\n\nA log.\n');
  write('src/plan.rs', 'fn plan() {}\n');
  write(PAGE, page(['docs/model.md#parents', 'src/plan.rs']));
  repo = repository(root);
  ack(repo, thePage());
  commit('first');
});
after(() => made.forEach((dir) => rmSync(dir, { recursive: true })));

test('a page is due when a command, a section or a file it covers changes, and it says which', () => {
  assert.deepEqual(check(repo), []);
  for (const [path, text, unit] of [
    ['docs/cli.md', cli('Syncs, and retargets.'), 'cli:sync'],
    ['docs/model.md', '# Model\n\n## Parents\n\nTwo parents.\n', 'docs/model.md#parents'],
    ['src/plan.rs', 'fn plan() { todo!() }\n', 'src/plan.rs'],
  ]) {
    const was = readFileSync(join(root, path), 'utf8');
    write(path, text);
    assert.deepEqual(check(repo), [`${PAGE}: due, changed since: ${unit}`]);
    write(path, was);
  }
});

test('a page is not due when something beside what it covers changes', () => {
  write('docs/cli.md', cli(undefined, 'Pushes with a lease.'));
  write('docs/model.md', readFileSync(join(root, 'docs/model.md'), 'utf8').replace('A log.', 'Another log.'));
  write('src/other.rs', 'fn other() {}\n');
  assert.deepEqual(check(repo), []);
});

test('naming one more command makes a page due, and editing its words does not', () => {
  const source = readFileSync(join(root, PAGE), 'utf8');
  write(PAGE, source.replace('Run', 'Now run'));
  assert.deepEqual(check(repo), []);
  write(PAGE, `${source}\nThen \`murdock push\`.\n`);
  assert.match(check(repo).join(), /due/);
});

test('a fingerprint made up by hand does not pass', () => {
  write(STORE, readFileSync(join(root, STORE), 'utf8').replace(/ \w{12}$/m, ' 0123456789ab'));
  assert.match(check(repo).join(), /due, changed since: /);
});

test('two branches that ack one page for different changes neither clash nor leave it due', () => {
  write(PAGE, page(['docs/model.md#parents', 'src/plan.rs'], 'Run `murdock sync` and `murdock push`.'));
  ack(repo, thePage());
  commit('both commands');
  git('switch', '-qc', 'a');
  write('docs/cli.md', cli('Syncs, and retargets.'));
  ack(repo, thePage());
  commit('a');
  git('switch', '-q', 'main');
  git('switch', '-qc', 'b');
  write('docs/cli.md', `${cli()}\nMore.\n`);
  const model = readFileSync(join(root, 'docs/model.md'), 'utf8');
  write('docs/model.md', model.replace('One parent.', 'One parent, or none.'));
  ack(repo, thePage());
  commit('b');
  git('rebase', '-q', 'a');
  assert.deepEqual(check(repo), []);
  git('switch', '-qc', 'c', 'a');
  write('docs/model.md', model.replace('One fact.', 'Two facts.'));
  ack(repo, thePage());
  commit('c');
  git('switch', '-q', 'b');
  git('rebase', '-q', 'c');
  assert.deepEqual(check(repo), [`${PAGE}: due, changed since: docs/model.md#parents`]);
});

test('a cover that points at nothing is a problem, and cannot be acked', () => {
  for (const [cover, words] of [
    ['src/gone.rs', /no file matches/],
    ['docs/model.md#gone', /no such heading/],
    ['docs/gone.md#parents', /no such file/],
    ['src', /the folder src/],
    ['src/', /the folder src/],
    ['nothing/*.rs', /no file matches/],
  ]) {
    write(PAGE, page([cover]));
    assert.match(check(repo).join('\n'), words);
    assert.throws(() => ack(repo, thePage()), words);
  }
});

test('a command that does not exist is a problem', () => {
  write(PAGE, page([], 'Run `murdock fly`.'));
  assert.match(check(repo).join('\n'), /no command `murdock fly`/);
});

test('a glob over many files, and a long list of covers, are refused', () => {
  for (let i = 0; i < 21; i += 1) write(`many/${i}.rs`, '');
  repo = repository(root);
  write(PAGE, page(['many/*.rs']));
  assert.match(check(repo).join('\n'), /21 files/);
  write(PAGE, page(Array.from({ length: 7 }, (_, i) => `many/${i}.rs`)));
  assert.match(check(repo).join('\n'), /7 covers/);
});

test('a glob covers the files it matches, the ones not yet added too', () => {
  write(PAGE, page(['src/*.rs']));
  ack(repo, thePage());
  commit('glob');
  write('src/new.rs', '');
  assert.match(check(repository(root)).join(), /due, changed since: src\/\*\.rs/);
});

test('ack shows what changed since the page was last checked, and changes one line, not the page', () => {
  write('docs/cli.md', cli('Syncs, and retargets.'));
  commit('change');
  const [text, store] = [PAGE, STORE].map((path) => readFileSync(join(root, path), 'utf8'));
  const said = ack(repo, thePage());
  assert.match(said, /-Syncs\.\n\+Syncs, and retargets\./);
  assert.equal(readFileSync(join(root, PAGE), 'utf8'), text);
  const [was, now] = [store, readFileSync(join(root, STORE), 'utf8')].map((file) => file.split('\n'));
  assert.equal(now.length, was.length);
  assert.deepEqual(now.filter((line, i) => line !== was[i]).map((l) => l.split(' ').slice(0, 2).join(' ')), ['stacks.md cli:sync']);
  assert.deepEqual(check(repo), []);
  assert.match(ack(repo, thePage()), /was not due/);
});

test('diff says which pages a change may make wrong, and why', () => {
  write('docs/cli.md', cli('Syncs, and retargets.'));
  assert.deepEqual(due(repo, 'HEAD'), [{ path: PAGE, units: ['cli:sync'] }]);
  git('switch', '-qc', 'task');
  commit('change');
  assert.deepEqual(due(repo, 'main...HEAD'), [{ path: PAGE, units: ['cli:sync'] }]);
  assert.deepEqual(due(repo, 'HEAD~1..HEAD'), [{ path: PAGE, units: ['cli:sync'] }]);
  write('src/unrelated.rs', '');
  commit('unrelated');
  assert.deepEqual(due(repo, 'HEAD~1..HEAD'), []);
});

test('for names the pages that cover a path or a command', () => {
  for (const what of ['cli:sync', 'src/plan.rs', 'docs/model.md']) assert.deepEqual(pagesFor(repo, what).map((p) => p.path), [PAGE]);
  for (const what of ['cli:push', 'src/other.rs']) assert.deepEqual(pagesFor(repo, what), []);
});

test('ack takes a page by every name it goes by, and a document of the repository is none', () => {
  for (const name of [PAGE, join(root, PAGE), 'stacks', '/docs/stacks', 'stacks.md']) assert.equal(pageOf(repo, name).path, PAGE);
  for (const name of ['docs/stacks.md', 'docs/model.md', 'nope']) assert.throws(() => pageOf(repo, name), /there is no page/);
});

test('report sets an ack without an edit beside the size of what changed', () => {
  git('switch', '-qc', 'task');
  write('docs/cli.md', cli('Syncs, and retargets.'));
  ack(repo, thePage());
  commit('ack');
  assert.match(report(repo, 'main...HEAD'), /No page was edited\.[\s\S]*still right[\s\S]*stacks\.md: cli:sync \+1 -1/);
  write(PAGE, `${readFileSync(join(root, PAGE), 'utf8')}\nMore.\n`);
  commit('edit');
  assert.match(report(repo, 'main...HEAD'), /Edited[\s\S]*stacks\.md\n[\s\S]*No page was marked/);
});

test('commands are read from code, not from prose', () => {
  const body = [
    'murdock sync in prose, `murdock diff 12`, and `cargo murdock nope`.',
    '```sh\n$ murdock push --dry-run\ncd x && murdock restack # then murdock undo\nthe output of murdock merge\n```',
    '```prompt Title\nUse murdock here. Run `murdock status`.\nmurdock and others\n```',
  ].join('\n\n');
  assert.deepEqual(commandsIn(body), ['diff', 'push', 'restack', 'status']);
});

test('a section ends at the next heading as high, and a # in code is not one', () => {
  const text = '## A\n\none\n\n```sh\n# not a heading\n```\n\n### Deeper\n\ntwo\n\n## A\n\nthree\n';
  assert.equal(section(text, 'a'), '## A\n\none\n\n```sh\n# not a heading\n```\n\n### Deeper\n\ntwo');
  assert.equal(section(text, 'a-1'), '## A\n\nthree');
  assert.equal(section(text, 'b'), null);
});

test('anchors are the ones GitHub makes', () => {
  assert.equal(githubAnchorOf('Setting it up (2026-12-06)'), 'setting-it-up-2026-12-06');
  assert.equal(githubAnchorOf('One state per branch, one action — in the row’s menu'), 'one-state-per-branch-one-action--in-the-rows-menu');
  assert.equal(githubAnchorOf('2. Murdock’s `model`'), '2-murdocks-model');
});

test('every command, script and file the README names is there', () => {
  const at = (path) => new URL(`../../${path}`, import.meta.url);
  const readme = readFileSync(at('README.md'), 'utf8');
  const commandPage = readFileSync(at('docs/cli.md'), 'utf8');
  const commands = commandsIn(readme);
  const files = [...readme.matchAll(/\]\((?!https?:)([^)#]+)|(?:\.\/|python3 )(scripts\/[\w.-]+)/g)].map(([, link, script]) => link ?? script);
  assert.ok(commands.length > 5 && files.length > 5, `${commands.length} commands, ${files.length} files`);
  assert.deepEqual(commands.filter((name) => section(commandPage, `murdock-${name}`) === null), []);
  assert.deepEqual(files.filter((path) => !existsSync(at(path))), []);
});
