import type { Locator, Page } from '@playwright/test';

import { expect, test } from '../streamer.ts';

/** Everything that is needed for a cut is on the screen, and nothing beside it. */
async function fits(page: Page) {
  for (const name of [/^Strih$/, /^Prelínačka/, /^PRE/, /^PRO/, /^POST/]) {
    await expect(page.getByRole('button', { name })).toBeInViewport({ ratio: 1 });
  }
  const { wide, window } = await page.evaluate(() => ({ wide: document.documentElement.scrollWidth, window: innerWidth }));
  expect(wide).toBeLessThanOrEqual(window);
}

/** The first notice can be read whole, also with the longest words that streamer has for one. */
async function isRead(page: Page) {
  const text = page.getByRole('alert').first().locator('span').first();
  const long = 'Na disk sa nedá zapisovať, po reštarte by streamer nepokračoval s tým, čo platí teraz';
  for (const words of [undefined, long]) {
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
