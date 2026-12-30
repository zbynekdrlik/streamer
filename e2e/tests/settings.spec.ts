import type { Page } from '@playwright/test';

import { expect, test, Way } from '../streamer.ts';

const field = (page: Page, name: string) => page.getByRole('textbox', { name });
const group = (page: Page, name: string) => page.getByRole('region', { name, exact: true });
const link = (page: Page, name: string) => page.getByRole('navigation').getByRole('link', { name, exact: true });

test.beforeEach(async ({ page, press }) => {
  await press(link(page, 'Nastavenia'));
  await expect(link(page, 'Nastavenia')).toHaveAttribute('aria-current', 'page');
});

test('each setting is shown, saves itself and holds', async ({ page, streamer }) => {
  await expect(field(page, 'Adresa PRE')).toHaveValue('http://presenter.lan/stream/pre');
  await expect(field(page, 'Adresa POST')).toHaveValue('http://presenter.lan/stream/post');
  for (const [name, shown, typed, after, changed] of [
    ['Prelínačka trvá', '1,5', '2.5', '2,5', { fadeMs: 2500 }],
    ['Po strihu na POST sa nahráva ešte', '30', '45', '45', { tailMs: 45_000 }],
    ['Na disku ostane voľných', '5', '50', '50', { keepFreeGb: 50 }],
    ['Zvuk čaká na obraz', '65', '147', '147', { soundMs: 147 }],
    ['Adresa PRE', 'http://presenter.lan/stream/pre', 'presenter.lan/x', 'http://presenter.lan/x', { pre: 'http://presenter.lan/x' }],
  ] as const) {
    const it = field(page, name);
    await expect(it).toHaveValue(shown);
    await it.fill(typed);
    expect((await streamer.state()).settings, 'nobody has left it yet').not.toMatchObject(changed);
    await it.press('Enter');
    await expect(it).toHaveValue(after);
    await expect(it).not.toBeFocused();
    await expect.poll(async () => (await streamer.state()).settings).toMatchObject(changed);
  }
  // The key of a fade says it, and it is still there after a new start of the page.
  await link(page, 'Ovládanie').click();
  await expect(page.getByRole('button', { name: /^Prelínačka/ })).toHaveText('Prelínačka2,5 s');
  await link(page, 'Nastavenia').click();
  await page.reload();
  await expect(field(page, 'Zvuk čaká na obraz')).toHaveValue('147');
});

test('what was saved is said beside the name of its group, for a moment', async ({ page }) => {
  const [tape, cut] = ['Záznam', 'Strih'].map((name) => group(page, name).getByRole('status'));
  await expect(tape!).toHaveCSS('opacity', '0');
  await field(page, 'Na disku ostane voľných').fill('20');
  await field(page, 'Prelínačka trvá').focus();
  await expect(tape!).toHaveText('uložené');
  await expect(tape!).toHaveCSS('opacity', '1');
  await expect(cut!).toBeEmpty();
  await expect(tape!).toHaveCSS('opacity', '0');
  // A reader says the same words again only when they were gone.
  await expect(tape!).toBeEmpty();
});

test('what cannot be is refused in words, and the old value is there again', async ({ page, streamer }) => {
  const message = page.locator('.ws-message.ws-seen');
  const fade = field(page, 'Prelínačka trvá');
  await fade.fill('11');
  await fade.press('Enter');
  await expect(message).toHaveText('Zadaj číslo od 0 do 10 s.');
  await expect(fade).toHaveValue('1,5');
  const post = field(page, 'Adresa POST');
  await post.fill('dve slová');
  await post.blur();
  await expect(message).toHaveText('Adresa stránky sa začína http:// alebo https:// a nemá v sebe medzery.');
  await expect(post).toHaveValue('http://presenter.lan/stream/post');
  await post.fill('http:/presenter.lan/y');
  await post.press('Enter');
  await expect(post).toHaveValue('http://presenter.lan/stream/post');
  await post.fill('presenter.lan/y');
  await post.press('Escape');
  await expect(post).toHaveValue('http://presenter.lan/stream/post');
  expect((await streamer.state()).settings).toMatchObject({ fadeMs: 1500, post: 'http://presenter.lan/stream/post' });
});

test('a change from elsewhere is seen, and takes nothing from whoever types', async ({ page, streamer }) => {
  const [fade, sound] = [field(page, 'Prelínačka trvá'), field(page, 'Zvuk čaká na obraz')];
  await fade.fill('3');
  await streamer.command('settings', { fadeMs: 700, soundMs: 200 });
  await expect(sound).toHaveValue('200');
  await expect(fade).toHaveValue('3');
  await fade.press('Escape');
  await expect(fade).toHaveValue('0,7');
});

test('half of an address is not saved while somebody fetches the rest', async ({ page, streamer }) => {
  const pre = field(page, 'Adresa PRE');
  await pre.fill('presenter.lan/');
  // As when the window loses the focus: the field keeps it.
  await pre.evaluate((it) => it.dispatchEvent(new FocusEvent('blur')));
  await page.waitForTimeout(500);
  await expect(pre).toHaveValue('presenter.lan/');
  expect((await streamer.state()).settings.pre).toBe('http://presenter.lan/stream/pre');
  await pre.fill('presenter.lan/whole');
  await pre.press('Enter');
  await expect(pre).toHaveValue('http://presenter.lan/whole');
  expect((await streamer.state()).settings.pre).toBe('http://presenter.lan/whole');
});

test('the last of two quick changes holds, and a late answer takes nothing away', async ({ page, streamer }) => {
  const way = await Way.of(page);
  const fade = field(page, 'Prelínačka trvá');
  await expect(fade).toHaveValue('1,5');
  way.hold();
  await fade.fill('3');
  await fade.press('Enter');
  await expect.poll(async () => (await streamer.state()).settings.fadeMs).toBe(3000);
  // Back to what the page still knows.
  await fade.fill('1,5');
  await fade.press('Enter');
  await expect.poll(async () => (await streamer.state()).settings.fadeMs).toBe(1500);
  await fade.fill('4,25');
  way.release();
  await expect(group(page, 'Strih').getByRole('status')).toHaveText('uložené');
  await expect(fade).toHaveValue('4,25');
  await fade.press('Enter');
  await expect.poll(async () => (await streamer.state()).settings.fadeMs).toBe(4250);
  await expect(fade).toHaveValue('4,25');
});

test('what somebody typed is saved when they go to another page', async ({ page, press, streamer }) => {
  await field(page, 'Zvuk čaká na obraz').fill('300');
  // Safari does not take the focus from a field when a link is pressed.
  await page.evaluate(() => (location.hash = '#stav'));
  await expect(page.getByRole('region', { name: 'Prichádza' })).toBeVisible();
  await expect.poll(async () => (await streamer.state()).settings.soundMs).toBe(300);
  await press(link(page, 'Nastavenia'));
  await expect(field(page, 'Zvuk čaká na obraz')).toHaveValue('300');
});

test('a page is loaded again, and says when it does not come', async ({ page, press, streamer }) => {
  const [pre, post] = ['PRE', 'POST'].map((name) => page.getByRole('group', { name, exact: true }));
  await press(post!.getByRole('button', { name: 'Načítať znova' }));
  await expect(group(page, 'Stránky').getByRole('status')).toHaveText('načítava sa znova');
  const pages = await (await fetch(`${streamer.address}/sim/pages`)).json();
  expect([pages.pre.reloads, pages.post.reloads]).toEqual([0, 1]);

  await streamer.signal('pre', 'lost');
  await expect(pre!.locator('b')).toHaveText('PREneprichádza');
  await field(page, 'Adresa POST').fill('');
  await field(page, 'Adresa POST').press('Enter');
  await expect(post!.locator('b')).toHaveText('POSTbez adresy je obraz čierny');
  await expect(post!.getByRole('button')).toBeDisabled();
  await expect(pre!.getByRole('button')).toBeEnabled();
  await press(link(page, 'Stav'));
  const line = (name: string) => page.getByRole('listitem').filter({ hasText: `Stránka ${name}` });
  await expect(line('PRE')).toHaveText('Stránka PREpresenter.lan/stream/preneprichádza');
  await expect(line('POST')).toHaveText('Stránka POSTbez adresy');
});

test('without a connection nothing is saved', async ({ page, streamer }) => {
  const sound = field(page, 'Zvuk čaká na obraz');
  const way = await Way.of(page);
  await expect(sound).toHaveValue('65');
  way.cut();
  await expect(page.getByRole('alert').first()).toHaveText('Bez spojenia so streamerom');
  await sound.fill('400');
  await sound.press('Enter');
  await expect(page.locator('.ws-message.ws-seen')).toContainText('streamer neodpovedal');
  await expect(sound).toHaveValue('65');
  await expect(group(page, 'Obraz a zvuk').getByRole('status')).toBeEmpty();
  expect((await streamer.state()).settings.soundMs).toBe(65);
});

for (const size of [null, { width: 734, height: 340 }, { width: 568, height: 320 }])
  test(`every field can be read and pressed${size ? ` at ${size.width}x${size.height}` : ''}`, async ({ page }) => {
    if (size) await page.setViewportSize(size);
    for (const it of [...(await page.getByRole('textbox').all()), ...(await page.getByRole('main').getByRole('button').all())]) {
      const { isFree, isWhole } = await it.evaluate((it: HTMLElement) => {
        it.scrollIntoView({ block: 'center' });
        const { left, right, top, bottom } = it.getBoundingClientRect();
        const [x, y] = [(left + right) / 2, (top + bottom) / 2];
        return { isFree: it === document.elementFromPoint(x, y), isWhole: it.scrollWidth <= it.clientWidth };
      });
      expect({ isFree, isWhole }, await it.evaluate((it) => it.outerHTML)).toEqual({ isFree: true, isWhole: true });
    }
    expect(await page.evaluate(() => document.documentElement.scrollWidth - innerWidth)).toBeLessThanOrEqual(0);
  });
