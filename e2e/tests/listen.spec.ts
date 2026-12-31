import type { Page, WebSocketRoute } from '@playwright/test';

import { expect, test } from '../streamer.ts';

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
  // Only one says that it is heard.
  await expect(key('Program')).toHaveText('Počúvaš program');
  await expect(key('Náhľad')).toHaveText('Počúvať');
  await expect.poll(() => played(page)).toBeGreaterThan(20);
  expect(came.program).toBeGreaterThan(20);
  expect(came.preview).toBe(0);
  await press(key('Náhľad'));
  await expect(key('Náhľad')).toHaveAttribute('aria-pressed', 'true');
  await expect(key('Program')).toHaveAttribute('aria-pressed', 'false');
  await expect(key('Náhľad')).toHaveText('Počúvaš náhľad');
  await expect(key('Program')).toHaveText('Počúvať');
  const before = await played(page);
  await expect.poll(() => played(page)).toBeGreaterThan(before + 20);
  expect(came.preview).toBeGreaterThan(20);
  expect([...open]).toEqual(['preview']);
  await press(key('Náhľad'));
  await expect(key('Náhľad')).toHaveAttribute('aria-pressed', 'false');
  await expect.poll(() => open.size).toBe(0);
  await expect(page.locator('.ws-message')).not.toHaveClass(/ws-seen/);
});

test('what is heard is said on the other pages too, and can be ended there', async ({ page, press }) => {
  const link = (name: string) => page.getByRole('navigation').getByRole('link', { name, exact: true });
  const heard = page.getByRole('button', { name: 'Prestať počúvať: Program' });
  await press(page.getByRole('button', { name: 'Počúvať: Program' }));
  await expect(heard).toHaveCount(0);
  await press(link('Stav'));
  await expect(heard).toHaveText('Počúvaš program');
  await expect(heard.getByText('program')).toBeVisible();
  await press(heard);
  await expect(heard).toHaveCount(0);
  await press(link('Ovládanie'));
  await expect(page.getByRole('button', { name: 'Počúvať: Program' })).toHaveAttribute('aria-pressed', 'false');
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
  const key = page.getByRole('button', { name: 'Počúvať: Program' });
  await expect(key).toHaveText('Počúvaš program');
  isCut = true;
  for (const socket of open) await socket.close();
  await expect(message).toContainText('Počúvanie vypadlo');
  // The key does not say that something is heard.
  await expect(key).toHaveText('Nepočuť program');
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
