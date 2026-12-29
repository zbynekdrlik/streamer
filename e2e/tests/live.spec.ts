import type { Locator } from '@playwright/test';

import { expect, test } from '../streamer.ts';

/** The colour at the edge of a canvas, where no letter is: red, green and blue. */
const colour = (canvas: Locator) =>
  canvas.evaluate((canvas: HTMLCanvasElement) => {
    const small = new OffscreenCanvas(1, 1).getContext('2d')!;
    small.drawImage(canvas, canvas.width * 0.2, canvas.height * 0.2, 1, 1, 0, 0, 1, 1);
    return [...small.getImageData(0, 0, 1, 1).data.slice(0, 3)];
  });

/** Those of live-picture.sh. */
const COLOURS = {
  program: [0x8a, 0x1c, 0x26],
  preview: [0x1d, 0x6b, 0x3c],
  PRE: [0x27, 0x46, 0x90],
  PRO: [0x7a, 0x4b, 0x9a],
  POST: [0x9a, 0x7a, 0x1c],
};

async function shows(canvas: Locator, expected: number[]): Promise<void> {
  // The browsers do not agree on the last few steps of a colour.
  const far = async () => Math.max(...(await colour(canvas)).map((part, n) => Math.abs(part - expected[n]!)));
  await expect.poll(far).toBeLessThan(16);
}

test.use({ givesPicture: true });

test('each part is in its place, and only while somebody watches', async ({ page, streamer }) => {
  const card = await streamer.card();
  const [preview, program] = ['Náhľad', 'Program'].map((name) => page.getByRole('region', { name }));
  await expect(program!.locator('canvas')).toBeVisible();
  await shows(program!.locator('canvas'), COLOURS.program);
  await shows(preview!.locator('canvas'), COLOURS.preview);
  for (const name of ['PRE', 'PRO', 'POST'] as const) {
    const key = page.getByRole('button', { name: new RegExp(`^${name}`) });
    await shows(key.locator('canvas'), COLOURS[name]);
  }
  await expect(program!.getByRole('note')).toHaveCount(0);
  expect(card.takers).toBeGreaterThan(0);

  // Its program ends, and begins again.
  card.close();
  await expect(program!.getByRole('note')).toHaveText('Živý obraz na počítači nie je spustený');
  const again = await streamer.card();
  await expect(program!.getByRole('note')).toHaveCount(0);
  await page.goto('about:blank');
  await expect.poll(() => again.takers).toBe(0);
  again.close();
});

test('the browser sounds with one of the two', async ({ page, press }) => {
  const key = (name: string) => page.getByRole('button', { name: `Počúvať: ${name}` });
  await press(key('Program'));
  await expect(key('Program')).toHaveAttribute('aria-pressed', 'true');
  await press(key('Náhľad'));
  await expect(key('Náhľad')).toHaveAttribute('aria-pressed', 'true');
  await expect(key('Program')).toHaveAttribute('aria-pressed', 'false');
  await press(key('Náhľad'));
  await expect(key('Náhľad')).toHaveAttribute('aria-pressed', 'false');
  await expect(page.locator('.ws-message')).not.toHaveClass(/ws-seen/);
});
