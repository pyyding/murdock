/** The window on the front page: pictures of the app, with a button over each place that leads to another one. */
export function opens(app: HTMLElement) {
  const frame = app.querySelector<HTMLElement>('.frame')!;
  const live = frame.querySelector('iframe')!;
  const said = frame.querySelector<HTMLElement>('.said')!;
  const views = [...frame.querySelectorAll<HTMLElement>('.view')];
  const narrow = matchMedia('(max-width: 900px)');
  const past: string[] = [];
  let now = views[0]!;
  let asked = 0;

  const viewOf = (id: string) => views.find((v) => v.dataset.view === id);
  const menuOf = (view: HTMLElement) => view.querySelector<HTMLElement>('.menu');
  const load = (from?: Element | null) => {
    const picture = from?.querySelector<HTMLImageElement>(':scope > img');
    if (picture && !picture.src) picture.src = picture.dataset.src!;
    return picture?.decode().catch(() => {});
  };
  const leads = (button: HTMLElement) => (button.dataset.to === 'menu' ? menuOf(now) : viewOf(button.dataset.to!));

  function unfold(on: boolean) {
    const menu = menuOf(now);
    if (!menu || menu.hidden !== on) return;
    const pill = now.querySelector<HTMLElement>('[data-to=menu]')!;
    menu.hidden = !on;
    pill.ariaExpanded = String(on);
    if (on) menu.querySelector<HTMLElement>('[aria-current]')?.focus({ preventScroll: true });
    else if (menu.contains(document.activeElement) || document.activeElement === document.body) pill.focus({ preventScroll: true });
  }

  function place() {
    const at = now.dataset.live;
    live.hidden = !at || narrow.matches;
    if (live.hidden) return;
    live.style.cssText = at!;
    if (!live.src) {
      live.addEventListener('load', () => live.classList.add('ready'), { once: true });
      live.src = live.dataset.src!;
    }
  }

  async function show(id: string, from?: HTMLElement, back = false) {
    const next = viewOf(id)!;
    const turn = ++asked;
    await load(next);
    if (turn !== asked) return;
    if (back) past.pop();
    else if (id !== 'card' && now.dataset.view !== 'card') past.push(now.dataset.view!);
    unfold(false);
    const focus = frame.contains(document.activeElement);
    now.hidden = true;
    next.hidden = false;
    now = next;
    for (const button of frame.querySelectorAll<HTMLButtonElement>('[data-to=back]')) button.disabled = !past.length;
    place();
    said.textContent = now.querySelector('img')!.alt;
    if (!focus) return;
    const same = from && [...now.querySelectorAll<HTMLButtonElement>('.spots > button:enabled')].find((b) => b.ariaLabel!.slice(0, 8) === from.ariaLabel!.slice(0, 8));
    (same ?? now.querySelector<HTMLElement>('[data-to=menu]') ?? now.querySelector<HTMLElement>('[data-to]'))?.focus({ preventScroll: true });
  }

  frame.addEventListener('click', async (e) => {
    const button = (e.target as Element).closest<HTMLElement>('[data-to]');
    const to = button?.dataset.to;
    const open = menuOf(now)?.hidden === false;
    if (!button || !to) return unfold(false);
    if (to === 'menu') {
      const view = now;
      await load(menuOf(now));
      if (view === now) unfold(!open);
    } else if (to === 'back') show(past.at(-1)!, button, true);
    else if (to === now.dataset.view || (to === '19' && menuOf(now)?.contains(button) && now.dataset.view === 'page')) unfold(false);
    else show(to, button);
  });
  for (const kind of ['pointerover', 'focusin'] as const) {
    frame.addEventListener(kind, (e) => {
      const button = (e.target as Element).closest<HTMLElement>('[data-to]');
      if (button) load(leads(button));
    });
  }
  document.addEventListener('pointerdown', (e) => {
    if (!frame.contains(e.target as Node)) unfold(false);
  });
  addEventListener('blur', () => {
    if (document.activeElement === live) unfold(false);
  });
  frame.addEventListener('keydown', (e) => {
    if (e.key !== 'Escape') return;
    if (menuOf(now)?.hidden === false) unfold(false);
    else if (now.dataset.view === 'card') show('code');
    else if (past.length) show(past.at(-1)!, undefined, true);
  });

  for (const link of document.querySelectorAll<HTMLAnchorElement>('[data-open]')) {
    const large = link.dataset.open!;
    const dialog = document.querySelector<HTMLDialogElement>('dialog#' + large)!;
    link.addEventListener('click', (e) => {
      if (e.ctrlKey || e.metaKey || e.shiftKey) return;
      e.preventDefault();
      const inside = dialog.querySelector<HTMLImageElement | HTMLIFrameElement>('[data-src]')!;
      inside.src ||= inside.dataset.src!;
      dialog.showModal();
      history.pushState({ large }, '');
    });
    dialog.addEventListener('close', () => {
      if (history.state?.large === large) history.back();
    });
    addEventListener('popstate', () => {
      if (history.state?.large !== large) dialog.close();
    });
  }

  for (const spots of frame.querySelectorAll<HTMLElement>('.spots')) spots.hidden = false;
  for (const button of frame.querySelectorAll<HTMLButtonElement>('[data-to=back]')) button.disabled = true;
  narrow.addEventListener('change', place);
  if (document.readyState === 'complete') place();
  else addEventListener('load', place, { once: true });
}
