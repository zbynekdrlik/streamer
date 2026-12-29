import type { Locator } from '@playwright/test';

import { expect, test } from '../streamer.ts';

test('everything that is needed for a cut fits on the screen', async ({ page }) => {
  await expect(page.getByRole('button', { name: 'Strih', exact: true })).toBeInViewport({ ratio: 1 });
  await expect(page.getByRole('button', { name: /^Prelínačka/ })).toBeInViewport({ ratio: 1 });
  await expect(page.getByRole('button', { name: /^POST/ })).toBeInViewport({ ratio: 1 });
  const { wide, window } = await page.evaluate(() => ({ wide: document.documentElement.scrollWidth, window: innerWidth }));
  expect(wide).toBeLessThanOrEqual(window);
});

test('what goes wrong can be read whole, and the keys stay on the screen', async ({ page, streamer }) => {
  await streamer.command('broadcast', { on: true });
  await streamer.command('take', { kind: 'cut' });
  await streamer.command('preview', { source: 'pro' });
  for (const source of ['pro', 'post'] as const) await streamer.signal(source, 'lost');
  const alert = page.getByRole('alert').first();
  await expect(alert).toHaveText('POST nemá obraz (vysiela sa)+1');
  const text = alert.locator('span').first();
  const { needs, has } = await text.evaluate((it) => ({ needs: [it.scrollWidth, it.scrollHeight], has: [it.clientWidth, it.clientHeight] }));
  expect(needs).toEqual(has);
  await expect(page.getByRole('button', { name: 'Strih', exact: true })).toBeInViewport({ ratio: 1 });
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

test('without a live picture the page says so', async ({ page }) => {
  const program = page.getByRole('region', { name: 'Program' });
  await expect(program.getByRole('note')).toHaveText('Tento streamer nedáva živý obraz');
  await expect(program.locator('.stands-for')).toHaveText('PRE');
});
