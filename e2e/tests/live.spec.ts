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
  const [card, output] = [await streamer.card(), await streamer.output()];
  const [preview, program] = ['Náhľad', 'Program'].map((name) => page.getByRole('region', { name }));
  await expect(program!.locator('canvas')).toBeVisible();
  await shows(program!.locator('canvas'), COLOURS.program);
  await shows(preview!.locator('canvas'), COLOURS.preview);
  for (const name of ['PRE', 'PRO', 'POST'] as const) {
    const key = page.getByRole('button', { name: new RegExp(`^${name}`) });
    await shows(key.locator('canvas'), COLOURS[name]);
  }
  await expect(program!.getByRole('note')).toHaveCount(0);
  for (const it of [card, output]) expect(it.takers).toBeGreaterThan(0);

  // Its program ends, and begins again.
  card.close();
  await expect(preview!.getByRole('note')).toHaveText('Živý obraz na počítači nie je spustený');
  await expect(program!.getByRole('note')).toHaveCount(0);
  const again = await streamer.card();
  await expect(preview!.getByRole('note')).toHaveCount(0);
  await page.goto('about:blank');
  for (const it of [again, output]) {
    await expect.poll(() => it.takers).toBe(0);
    it.close();
  }
});

test('Program is what comes back, and when nothing does, nothing else is shown there', async ({ page, streamer }) => {
  const [card, output] = [await streamer.card(), await streamer.output()];
  const [preview, program] = ['Náhľad', 'Program'].map((name) => page.getByRole('region', { name, exact: true }));
  await shows(program!.locator('canvas'), COLOURS.program);
  // It has all the points of its own picture, and not those of a part of the other one.
  const size = () => program!.locator('canvas').evaluate((it: HTMLCanvasElement) => [it.width, it.height]);
  await expect.poll(size).toEqual([1920, 1080]);
  output.writes(false);
  await expect(program!.getByRole('note')).toHaveText('Výstup sa nevracia');
  await expect(program!.locator('canvas')).toBeHidden();
  await shows(preview!.locator('canvas'), COLOURS.preview);
  await expect(preview!.getByRole('note')).toHaveCount(0);
  output.writes(true);
  await expect(program!.getByRole('note')).toHaveCount(0);
  await expect(program!.locator('canvas')).toBeVisible();
  output.close();
  await expect(program!.getByRole('note')).toHaveText('Kontrola výstupu na počítači nie je spustená');
  card.close();
});

test('a picture waits for its own sound, and for no other one', async ({ page, press, streamer }) => {
  const output = await streamer.light();
  const canvas = page.getByRole('region', { name: 'Program', exact: true }).locator('canvas');
  await shows(canvas, COLOURS.program);
  // It is always the same way to the page, so each picture could be there long before its slot begins.
  const ahead = 400;
  output.ahead = ahead;
  /** How long after it was sent a picture is seen, in ms. */
  const takes = async (): Promise<number> => {
    await shows(canvas, COLOURS.program);
    const seen = canvas.evaluate((canvas: HTMLCanvasElement) => {
      const small = new OffscreenCanvas(1, 1).getContext('2d', { willReadFrequently: true })!;
      return new Promise<number>((resolve) => {
        const look = () => {
          small.drawImage(canvas, 0, 0, 1, 1, 0, 0, 1, 1);
          if (small.getImageData(0, 0, 1, 1).data[1]! > 200) resolve(Date.now());
          else requestAnimationFrame(look);
        };
        look();
      });
    });
    // The page is looking by then.
    await page.evaluate(() => new Promise(requestAnimationFrame));
    const sent = Date.now();
    output.flash();
    return (await seen) - sent;
  };
  const sound = (what: 'played' | 'dropouts') => page.evaluate(`window.__listen()?.${what} ?? 0`) as Promise<number>;
  const listen = async (name: string) => {
    await press(page.getByRole('button', { name: `Počúvať: ${name}` }));
    const before = await sound('played');
    await expect.poll(() => sound('played')).toBeGreaterThan(before + 50);
  };
  await expect.poll(takes, { timeout: 15_000 }).toBeLessThan(ahead);
  await listen('Program');
  for (let n = 0; n < 3; ) {
    const before = await sound('dropouts');
    const ms = await takes();
    // While there is a hole in the sound no picture waits.
    if ((await sound('dropouts')) > before) continue;
    expect(ms).toBeGreaterThan(ahead);
    n += 1;
  }
  await listen('Náhľad');
  await expect.poll(takes, { timeout: 15_000 }).toBeLessThan(ahead);
  output.close();
});

test('Nastavenia show what PRE and POST look like', async ({ page, streamer }) => {
  const [card, output] = [await streamer.card(), await streamer.output()];
  await page.getByRole('navigation').getByRole('link', { name: 'Nastavenia' }).click();
  for (const name of ['PRE', 'POST'] as const) {
    await shows(page.getByRole('group', { name, exact: true }).locator('canvas'), COLOURS[name]);
  }
  // Nobody sees what goes out there.
  await expect.poll(() => output.takers).toBe(0);
  const pages = page.getByRole('navigation');
  await pages.getByRole('link', { name: 'Stav', exact: true }).click();
  await expect.poll(() => card.takers).toBe(0);
  await pages.getByRole('link', { name: 'Nastavenia' }).click();
  await shows(page.getByRole('group', { name: 'POST', exact: true }).locator('canvas'), COLOURS.POST);
  await pages.getByRole('link', { name: 'Ovládanie' }).click();
  for (const name of ['Program', 'Náhľad'] as const) {
    await expect(page.getByRole('region', { name, exact: true }).getByRole('note')).toHaveCount(0);
  }
  await shows(page.getByRole('region', { name: 'Program', exact: true }).locator('canvas'), COLOURS.program);

  // Black says nothing about PRE itself.
  await pages.getByRole('link', { name: 'Nastavenia' }).click();
  await shows(page.getByRole('group', { name: 'POST', exact: true }).locator('canvas'), COLOURS.POST);
  card.close();
  await expect(page.getByRole('group', { name: 'PRE', exact: true }).locator('b')).toHaveText('PREŽivý obraz na počítači nie je spustený');
  output.close();
});

test('nothing is encoded for a page on which Stav is open', async ({ page, streamer }) => {
  const both = [await streamer.card(), await streamer.output()];
  const canvas = page.getByRole('region', { name: 'Program', exact: true }).locator('canvas');
  await shows(canvas, COLOURS.program);
  const pages = page.getByRole('navigation');
  await pages.getByRole('link', { name: 'Stav', exact: true }).click();
  await expect(page.getByRole('region', { name: 'Programy' })).toBeVisible();
  for (const it of both) await expect.poll(() => it.takers).toBe(0);
  await pages.getByRole('link', { name: 'Ovládanie' }).click();
  await shows(canvas, COLOURS.program);
  for (const it of both) it.close();
});

test('a page that was hidden does not say at once that the picture takes long', async ({ page, streamer }) => {
  const both = [await streamer.card(), await streamer.output()];
  const program = page.getByRole('region', { name: 'Program' });
  await expect(program.locator('canvas')).toBeVisible();
  const turn = (state: string) =>
    page.evaluate((state) => {
      Object.defineProperty(document, 'visibilityState', { value: state, configurable: true });
      Object.defineProperty(document, 'hidden', { value: state === 'hidden', configurable: true });
      document.dispatchEvent(new Event('visibilitychange', { bubbles: true }));
    }, state);
  await turn('hidden');
  for (const it of both) await expect.poll(() => it.takers, { timeout: 15_000 }).toBe(0);
  await page.waitForTimeout(7000);
  const said = page.evaluate(async () => {
    const all = new Set<string>();
    const end = performance.now() + 1500;
    while (performance.now() < end) {
      for (const it of document.querySelectorAll('.gone')) all.add(it.textContent!);
      await new Promise(requestAnimationFrame);
    }
    return [...all];
  });
  await turn('visible');
  expect(await said).toEqual([]);
  await expect(program.locator('canvas')).toBeVisible();
  for (const it of both) it.close();
});
