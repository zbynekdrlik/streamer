import type { Locator, Page } from '@playwright/test';

import { expect, test } from '../streamer.ts';

/** Everything that is needed for a cut is on the screen, and nothing beside it. */
async function fits(page: Page) {
  for (const name of [/^Cut$/, /^Fade/, /^PRE/, /^PRO/, /^POST/]) {
    const key = page.getByRole('button', { name });
    await expect(key).toBeInViewport({ ratio: 1 });
    // The bar with the pages lies over the end of the screen on a phone.
    const isFree = await key.evaluate((it) => {
      const { left, right, top, bottom } = it.getBoundingClientRect();
      const middle = (left + right) / 2;
      return [top + 1, bottom - 1].every((y) => it.contains(document.elementFromPoint(middle, y)));
    });
    expect(isFree, `nothing lies over ${name}`).toBe(true);
  }
  const { wide, window } = await page.evaluate(() => ({ wide: document.documentElement.scrollWidth, window: innerWidth }));
  expect(wide).toBeLessThanOrEqual(window);
}

/** The longest words that streamer has for a notice. */
const LONGEST = 'Na disk sa nedá zapisovať, po reštarte by streamer nepokračoval s tým, čo platí teraz';

/** The first notice can be read whole, also with the longest words. */
async function isRead(page: Page) {
  const text = page.getByRole('alert').first().locator('span').first();
  for (const words of [undefined, LONGEST]) {
    const { isWhole, isSeen } = await text.evaluate((it: HTMLElement, words) => {
      if (words) it.textContent = words;
      const ends = [...it.getClientRects()].flatMap(({ left, right, top, bottom }) => [
        [left + 1, top + 1],
        [right - 1, bottom - 1],
      ]);
      return {
        isWhole: it.scrollWidth <= it.clientWidth && it.scrollHeight <= it.clientHeight,
        isSeen: ends.every(([x, y]) => document.elementFromPoint(x!, y!) === it),
      };
    }, words);
    expect({ isWhole, isSeen }, words).toEqual({ isWhole: true, isSeen: true });
  }
  // What is on the air is read beside it.
  const tag = (await page.getByRole('region', { name: 'Program' }).getByRole('heading').boundingBox())!;
  const alert = (await page.locator('.alert').boundingBox())!;
  const isApart = alert.x >= tag.x + tag.width || alert.y + alert.height <= tag.y;
  expect(isApart, JSON.stringify({ alert, tag })).toBe(true);
}

for (const [how, screen] of [
  ['as it is held', undefined],
  ['held sideways', { width: 734, height: 340 }],
  ['on a low phone held sideways', { width: 756, height: 308 }],
  ['on a small phone held sideways', { width: 568, height: 320 }],
  ['on a small tablet', { width: 768, height: 1024 }],
  ['in half of a window', { width: 960, height: 900 }],
] as const) {
  test(`the keys fit on the screen and a notice can be read, ${how}`, async ({ page, streamer }) => {
    if (screen) await page.setViewportSize(screen);
    await fits(page);
    await streamer.command('broadcast', { on: true });
    await streamer.command('take', { kind: 'cut' });
    await streamer.command('preview', { source: 'pro' });
    for (const source of ['pro', 'post'] as const) await streamer.signal(source, 'lost');
    await expect(page.getByRole('alert').first()).toHaveText('POST nemá obraz (vysiela sa)+1');
    await isRead(page);
    await fits(page);
  });
}

const SIDEWAYS = [
  { width: 568, height: 320 },
  { width: 734, height: 340 },
  { width: 756, height: 308 },
  { width: 852, height: 393 },
];

for (const size of [null, ...SIDEWAYS])
test(`what came of a press lies over no key${size ? ` at ${size.width}x${size.height}` : ''}`, async ({ page, press, streamer }) => {
  if (size) await page.setViewportSize(size);
  await streamer.signal('post', 'lost');
  await expect(page.getByRole('alert').first()).toHaveText('POST nemá obraz (je v náhľade)');
  await press(page.getByRole('button', { name: /^POST/ }));
  await press(page.getByRole('button', { name: /^Cut$/ }));
  const message = page.locator('.ws-message.ws-seen');
  await expect(message).toHaveText('Do programu išlo niečo bez obrazu');
  await page.waitForTimeout(300);
  const over = (await message.boundingBox())!;
  const keys = [page.getByRole('navigation'), ...[/^Cut$/, /^Fade/, /^POST/, /^Začať/].map((name) => page.getByRole('button', { name }).first())];
  for (const key of keys) {
    const { x, y, width, height } = (await key.boundingBox())!;
    const isApart = x >= over.x + over.width || over.x >= x + width || y >= over.y + over.height || over.y >= y + height;
    expect(isApart, JSON.stringify({ over, key: { x, y, width, height } })).toBe(true);
  }
});

test('the longest notice hides nothing of Stav', async ({ page, streamer }) => {
  await page.goto(`${streamer.address}/#stav`);
  const since = page.getByRole('region', { name: 'Prichádza' }).getByRole('heading').locator('small');
  await expect(since).not.toBeEmpty();
  await streamer.signal('post', 'lost');
  const notice = page.getByRole('alert').first().locator('span').first();
  await expect(notice).toHaveText('POST nemá obraz (je v náhľade)');
  await notice.evaluate((it, words) => (it.textContent = words), LONGEST);
  const isFree = await since.evaluate((it) => {
    const { left, right, top } = it.getBoundingClientRect();
    return it === document.elementFromPoint((left + right) / 2, top + 1);
  });
  expect(isFree).toBe(true);
  // The bar stays when somebody reads on, so the way back is always there.
  await page.evaluate(() => scrollTo(0, document.documentElement.scrollHeight));
  await expect(page.getByRole('navigation')).toBeInViewport({ ratio: 1 });
});

test.describe('on the screen of a computer', () => {
  // With the three times finer picture of a phone these sizes are slow to draw.
  test.use({ deviceScaleFactor: 1 });

  for (const size of [{ width: 1920, height: 1080 }, { width: 1920, height: 940 }, { width: 1600, height: 900 }]) {
    test(`the figures are beside the keys at ${size.width}x${size.height}`, async ({ page }) => {
      await page.setViewportSize(size);
      await fits(page);
      await expect(page.getByRole('region', { name: 'Štatistiky' })).toBeInViewport({ ratio: 1 });
    });
  }
});

/** Nothing lies over the middle of it. */
const isFree = (what: Locator) =>
  what.evaluate((it) => {
    const { left, right, top, bottom } = it.getBoundingClientRect();
    return it.contains(document.elementFromPoint((left + right) / 2, (top + bottom) / 2));
  });

test('each picture can be as large as the screen, and small again', async ({ page, press, streamer }) => {
  const grow = (name: string) => page.getByRole('button', { name: `Zväčšiť: ${name}` });
  const shrink = (name: string) => page.getByRole('button', { name: `Zmenšiť: ${name}` });
  const cut = page.locator('.take', { hasText: 'Cut' });
  for (const name of ['Program', 'Náhľad']) {
    const film = page.getByRole('region', { name });
    const before = (await film.boundingBox())!;
    expect(await isFree(grow(name))).toBe(true);
    await press(grow(name));
    await expect(shrink(name)).toBeVisible();
    // The other one and all keys of a change are away.
    await expect(cut).toBeHidden();
    await expect(page.getByRole('button', { name: /^Zväčšiť/ })).toBeHidden();
    const fills = async () => {
      const window = await page.evaluate(() => ({ width: innerWidth, height: innerHeight }));
      const { width, height } = (await film.boundingBox())!;
      const isWhole = Math.abs(width - window.width) < 2 || Math.abs(height - window.height) < 2;
      return isWhole && width <= window.width + 1 && height <= window.height + 1 && Math.abs(width / height - 16 / 9) < 0.02;
    };
    await expect.poll(fills).toBe(true);
    await press(shrink(name));
    await expect(cut).toBeVisible();
    await expect.poll(() => film.boundingBox()).toEqual(before);
    await expect.poll(() => page.evaluate(() => document.fullscreenElement === null)).toBe(true);
  }

  // Whoever looks at one picture sees too that something is wrong.
  await press(grow('Program'));
  await streamer.signal('post', 'lost');
  const notice = page.getByRole('alert').getByRole('link');
  await expect(notice).toHaveText('POST nemá obraz (je v náhľade)');
  expect(await isFree(notice)).toBe(true);
  expect(await isFree(shrink('Program'))).toBe(true);
  await page.keyboard.press('Escape');
  await expect(grow('Program')).toBeVisible();
  await expect(cut).toBeVisible();
  // It leads to Stav, and that is no page as large as the screen.
  await press(grow('Program'));
  await expect(shrink('Program')).toBeVisible();
  await press(notice);
  await expect(page.getByRole('region', { name: 'Prichádza' })).toBeVisible();
  await expect.poll(() => page.evaluate(() => document.fullscreenElement === null)).toBe(true);
});

test('a picture made small at once leaves no whole screen behind', async ({ page, press }) => {
  // The browser takes its time, as it may on a busy computer.
  await page.evaluate(() => {
    const ask = Element.prototype.requestFullscreen;
    Element.prototype.requestFullscreen = async function () {
      await new Promise((goes) => setTimeout(goes, 500));
      // An iPhone has none.
      await ask?.call(this);
      document.body.dataset.came = 'yes';
    };
  });
  await press(page.getByRole('button', { name: 'Zväčšiť: Program' }));
  await press(page.getByRole('button', { name: 'Zmenšiť: Program' }));
  await expect(page.locator('body[data-came=yes]')).toBeVisible();
  await expect.poll(() => page.evaluate(() => document.fullscreenElement === null)).toBe(true);
  await expect(page.getByRole('button', { name: 'Zväčšiť: Program' })).toBeVisible();
});

test('a long notice does not move the keys of a tablet', async ({ page, streamer }) => {
  await page.setViewportSize({ width: 1024, height: 698 });
  await fits(page);
  const cut = page.getByRole('button', { name: /^Cut$/ });
  const before = await cut.boundingBox();
  await streamer.signal('post', 'lost');
  await page.getByRole('alert').first().locator('span').first().evaluate((it, words) => (it.textContent = words), LONGEST);
  await fits(page);
  expect(await cut.boundingBox()).toEqual(before);
});

test('both levels are seen, and they fall when it is silent', async ({ page, streamer }) => {
  const [preview, program] = ['Náhľad', 'Program'].map((name) => page.getByRole('region', { name }));
  const high = (side: Locator) =>
    side.locator('.ws-level').first().evaluate((bar) => parseFloat(bar.style.getPropertyValue('--ws-l')));
  for (const side of [preview!, program!]) {
    await expect(side.locator('.lufs span')).toHaveText(/^−\d+,\d$/);
    await expect.poll(() => high(side)).toBeGreaterThan(20);
  }
  // POST is in the preview.
  await streamer.signal('post', 'off');
  await expect.poll(() => high(preview!)).toBeLessThan(1);
  await expect(preview!.locator('.lufs span')).toHaveText('–');
  expect(await high(program!)).toBeGreaterThan(20);
});

test('a page whose program does not come says so and tries it again', async ({ browser, streamer }) => {
  const page = await browser.newPage();
  let isCut = true;
  await page.route('**/*.wasm', (route) => (isCut ? route.abort() : route.continue()));
  await page.goto(streamer.address);
  const failed = page.getByText('Stránka sa nenačítala');
  await expect(failed).toBeVisible();
  await expect(page.getByText('Načítavam')).toBeHidden();
  isCut = false;
  await page.getByRole('button', { name: 'Skúsiť znova' }).click();
  await expect(page.getByRole('region', { name: 'Program' })).toBeVisible();
  await expect(failed).toHaveCount(0);
  await page.close();
});

test('without a live picture the page says so', async ({ page }) => {
  const program = page.getByRole('region', { name: 'Program' });
  await expect(program.getByRole('note')).toHaveText('Tento streamer nedáva živý obraz');
  await expect(program.locator('.stands-for')).toHaveText('PRE');
});

test('it can be installed on a phone', async ({ page, streamer }) => {
  // Behind Cloudflare's login the manifest is given only to somebody who is signed in.
  const link = page.locator('link[rel=manifest]');
  await expect(link).toHaveAttribute('crossorigin', 'use-credentials');
  const answer = await page.request.get(streamer.address + (await link.getAttribute('href')));
  const manifest = await answer.json();
  // That Chrome installs it like this was tried by hand: in the browser of a test it has nothing against any manifest.
  expect(manifest).toMatchObject({ name: 'streamer', start_url: '/', display: 'standalone' });
  expect(manifest.icons.length).toBeGreaterThan(1);
  for (const { src, sizes } of manifest.icons) {
    const size = await page.evaluate(async (src) => {
      const image = new Image();
      image.src = src;
      await image.decode();
      return `${image.naturalWidth}x${image.naturalHeight}`;
    }, src);
    expect(size, src).toBe(sizes);
  }
});
