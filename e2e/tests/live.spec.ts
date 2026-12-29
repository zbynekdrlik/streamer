import type { Locator, Page, WebSocketRoute } from '@playwright/test';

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

/** What wstack's player counts. */
const played = (page: Page): Promise<number> => page.evaluate('window.__listen().played');

test('the browser sounds with one of the two', async ({ page, press }) => {
  // How much came of each, and which of them are open.
  const came = { program: 0, preview: 0 };
  const open = new Set<string>();
  page.on('websocket', (socket) => {
    const side = /\/listen\/(program|preview)$/.exec(socket.url())?.[1] as keyof typeof came | undefined;
    if (!side) return;
    open.add(side);
    socket.on('framereceived', () => (came[side] += 1));
    socket.on('close', () => open.delete(side));
  });
  const key = (name: string) => page.getByRole('button', { name: `Počúvať: ${name}` });
  await press(key('Program'));
  await expect(key('Program')).toHaveAttribute('aria-pressed', 'true');
  await expect.poll(() => played(page)).toBeGreaterThan(20);
  expect(came.program).toBeGreaterThan(20);
  expect(came.preview).toBe(0);
  await press(key('Náhľad'));
  await expect(key('Náhľad')).toHaveAttribute('aria-pressed', 'true');
  await expect(key('Program')).toHaveAttribute('aria-pressed', 'false');
  const before = await played(page);
  await expect.poll(() => played(page)).toBeGreaterThan(before + 20);
  expect(came.preview).toBeGreaterThan(20);
  expect([...open]).toEqual(['preview']);
  await press(key('Náhľad'));
  await expect(key('Náhľad')).toHaveAttribute('aria-pressed', 'false');
  await expect.poll(() => open.size).toBe(0);
  await expect(page.locator('.ws-message')).not.toHaveClass(/ws-seen/);
});

test('that listening broke off is said once, however often it is tried again', async ({ page, press }) => {
  const message = page.locator('.ws-message');
  let isCut = false;
  const open = new Set<WebSocketRoute>();
  await page.routeWebSocket(/\/listen\/program$/, (socket) => {
    if (isCut) return void socket.close();
    socket.connectToServer();
    open.add(socket);
  });
  await press(page.getByRole('button', { name: 'Počúvať: Program' }));
  await expect.poll(() => played(page)).toBeGreaterThan(20);
  isCut = true;
  for (const socket of open) await socket.close();
  await expect(message).toContainText('Počúvanie vypadlo');
  const said = await page.evaluate(async () => {
    const message = document.querySelector('.ws-message')!;
    let times = 0;
    new MutationObserver(() => (times += 1)).observe(message, { childList: true, characterData: true, subtree: true });
    await new Promise((done) => setTimeout(done, 3500));
    return times;
  });
  // At most that it is taken away.
  expect(said).toBeLessThanOrEqual(2);
});

test('why nothing can be heard is said each time somebody asks for it', async ({ page, press }) => {
  await page.addInitScript(() => Reflect.deleteProperty(window, 'AudioDecoder'));
  await page.reload();
  const message = page.locator('.ws-message');
  for (let n = 0; n < 2; n++) {
    await press(page.getByRole('button', { name: 'Počúvať: Program' }));
    await expect(message).toContainText('Tento prehliadač je na počúvanie starý');
    await expect(message).toBeEmpty({ timeout: 10_000 });
  }
});

test('a page that was hidden does not say at once that the picture takes long', async ({ page, streamer }) => {
  const card = await streamer.card();
  const program = page.getByRole('region', { name: 'Program' });
  await expect(program.locator('canvas')).toBeVisible();
  const turn = (state: string) =>
    page.evaluate((state) => {
      Object.defineProperty(document, 'visibilityState', { value: state, configurable: true });
      Object.defineProperty(document, 'hidden', { value: state === 'hidden', configurable: true });
      document.dispatchEvent(new Event('visibilitychange', { bubbles: true }));
    }, state);
  await turn('hidden');
  await expect.poll(() => card.takers, { timeout: 15_000 }).toBe(0);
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
  card.close();
});
