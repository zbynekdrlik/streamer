import type { Page } from '@playwright/test';

import { expect, test, Way } from '../streamer.ts';

const preview = (page: Page) => page.getByRole('region', { name: 'Náhľad' });
const program = (page: Page) => page.getByRole('region', { name: 'Program' });
const key = (page: Page, name: string) =>
  page.getByRole('group', { name: 'Do náhľadu' }).getByRole('button', { name: new RegExp(`^${name}`) });
const fade = (page: Page) => page.getByRole('button', { name: /^Prelínačka/ });
const cut = (page: Page) => page.getByRole('button', { name: 'Strih', exact: true });

test('a service: broadcast, preview, fade, recording, end', async ({ page, press, streamer }) => {
  const onAir = page.locator('.on-air');
  await expect(onAir).toHaveText('NEVYSIELA SA');
  await expect(program(page).getByRole('heading')).toHaveText('PROGRAMPRE');
  await expect(page.getByRole('alert').filter({ hasText: 'Všetko ide' })).toBeVisible();

  const broadcast = page.getByRole('group', { name: 'Vysielanie' });
  await press(broadcast.getByRole('button', { name: 'Začať' }));
  await expect(onAir).toHaveText('NAŽIVO');
  await expect(broadcast.locator('time')).toHaveText(/^0:00:\d\d$/);
  await expect(broadcast.getByRole('button')).toHaveText('Ukončiť');

  // A key of a source is only for the preview.
  await press(key(page, 'PRO'));
  await expect(key(page, 'PRO')).toHaveAccessibleName('PRO v náhľade');
  await expect(preview(page).getByRole('heading')).toHaveText('NÁHĽADPRO');
  expect(await streamer.state()).toMatchObject({ program: 'pre', preview: 'pro', broadcast: { on: true, by: 'page' } });

  await press(fade(page));
  await expect(fade(page)).toBeDisabled();
  await expect(program(page).getByRole('heading')).toHaveText('PROGRAMPRO');
  await expect(preview(page).getByRole('heading')).toHaveText('NÁHĽADPRE');
  await expect(fade(page)).toBeEnabled();
  expect((await streamer.state()).transition.active).toBe(false);

  // PRO on the air begins the recording by itself.
  const recording = page.getByRole('group', { name: 'Záznam' });
  await expect(recording.locator('time')).toHaveText(/^0:00:\d\d$/);
  await expect(recording.getByRole('button')).toHaveText('Zastaviť');
  await press(recording.getByRole('button'));
  await expect(recording.getByRole('button')).toHaveText('Nahrávať');
  await expect(recording.locator('time')).toBeEmpty();
  await press(recording.getByRole('button'));
  await expect.poll(async () => (await streamer.state()).recording).toMatchObject({ on: true, by: 'page' });

  // Nobody ends the broadcast with one press.
  await press(broadcast.getByRole('button'));
  const question = page.getByRole('dialog', { name: 'Ukončiť vysielanie?' });
  await press(question.getByRole('button', { name: 'Vysielať ďalej' }));
  await expect(question).toBeHidden();
  expect((await streamer.state()).broadcast.on).toBe(true);
  await press(broadcast.getByRole('button'));
  await press(question.getByRole('button', { name: 'Ukončiť' }));
  await expect(onAir).toHaveText('NEVYSIELA SA');
  await expect(question).toBeHidden();
  expect((await streamer.state()).broadcast.on).toBe(false);
});

test('a cut changes both at once, also during a fade', async ({ page, press, streamer }) => {
  await press(cut(page));
  await expect(key(page, 'POST')).toHaveAccessibleName('POST v programe');
  await expect(key(page, 'PRE')).toHaveAccessibleName('PRE v náhľade');
  // It would not end by itself in this test.
  await streamer.command('take', { kind: 'fade', durationMs: 10_000 });
  await expect(fade(page)).toBeDisabled();
  await press(cut(page));
  await expect(fade(page)).toBeEnabled();
  expect(await streamer.state()).toMatchObject({ program: 'pre', preview: 'post', transition: { active: false } });
});

test('a cut that comes after the end of the fade does not take it back', async ({ page, press, streamer }) => {
  const way = await Way.of(page);
  await press(fade(page));
  await expect(fade(page)).toBeDisabled();
  // The page still shows the fade when it is over.
  way.hold();
  await expect.poll(async () => (await streamer.state()).transition.active).toBe(false);
  await press(cut(page));
  await page.waitForTimeout(300);
  expect(await streamer.state()).toMatchObject({ program: 'post', preview: 'pre' });
  way.release();
  await expect(key(page, 'POST')).toHaveAccessibleName('POST v programe');
});

test('a second press before the page shows the first one does not take it back', async ({ page, press, streamer }) => {
  const way = await Way.of(page);
  await expect(key(page, 'POST')).toHaveAccessibleName('POST v náhľade');
  way.hold();
  await press(cut(page));
  await press(cut(page));
  await page.waitForTimeout(300);
  expect(await streamer.state()).toMatchObject({ program: 'post', preview: 'pre' });
  way.release();
});

test('of two quick presses the last one is in the preview', async ({ page, press, streamer }) => {
  const way = await Way.of(page);
  await expect(key(page, 'POST')).toHaveAccessibleName('POST v náhľade');
  way.hold();
  await press(key(page, 'PRO'));
  await press(key(page, 'POST'));
  await page.waitForTimeout(300);
  expect((await streamer.state()).preview).toBe('post');
  way.release();
});

test('a key that is held down is one press', async ({ page, streamer }) => {
  await cut(page).focus();
  for (let n = 0; n < 6; n++) await page.keyboard.down('Enter');
  await page.keyboard.up('Enter');
  // It cuts once, and not there and back again.
  await expect(key(page, 'POST')).toHaveAccessibleName('POST v programe');
  expect(await streamer.state()).toMatchObject({ program: 'post', preview: 'pre' });
});

test('what another client does is seen here', async ({ page, streamer }) => {
  await streamer.command('preview', { source: 'pro' });
  await expect(preview(page).getByRole('heading')).toHaveText('NÁHĽADPRO');
  await expect(key(page, 'POST')).toHaveAccessibleName('POST po skončení');
});

test('TEST has a key only while it is somewhere', async ({ page, streamer }) => {
  await expect(key(page, 'TEST')).toBeHidden();
  await streamer.command('preview', { source: 'test' });
  await expect(key(page, 'TEST')).toHaveAccessibleName('TEST v náhľade');
  await streamer.command('preview', { source: 'post' });
  await expect(key(page, 'TEST')).toBeHidden();
});

test('what goes wrong is told where it happens', async ({ page, streamer }) => {
  await streamer.command('broadcast', { on: true });
  await expect(page.locator('.on-air')).toHaveText('NAŽIVO');
  await streamer.command('preview', { source: 'pro' });
  await streamer.command('take', { kind: 'cut' });
  const alert = page.getByRole('alert').first();
  await streamer.signal('pro', 'lost');
  await expect(alert).toContainText('PRO nemá obraz');
  await expect(program(page).getByRole('note')).toHaveText('Obraz neprichádza, stojí posledný');
  await expect(preview(page).getByRole('note')).not.toHaveText('Obraz neprichádza, stojí posledný');
  await streamer.signal('pro', 'ok');
  await expect(alert).toHaveText('Všetko ide');

  await streamer.works('disk', false);
  await expect(page.getByRole('group', { name: 'Záznam' }).locator('.dot')).toHaveClass('dot bad');
  await streamer.works('restreamer', false);
  await expect(page.locator('.on-air')).toHaveText('VÝPADOK');
  await expect(alert).toContainText('+1');
  await streamer.works('disk', true);
  await streamer.works('restreamer', true);
  await expect(page.locator('.on-air')).toHaveText('NAŽIVO');
});

test('without a connection the page says so, and it comes back by itself', async ({ page, press, streamer }) => {
  let cutOff = () => {};
  let isCut = false;
  await page.routeWebSocket(/\/api\/v1\/ws$/, (socket) => {
    if (isCut) {
      void socket.close();
      return;
    }
    const server = socket.connectToServer();
    cutOff = () => {
      isCut = true;
      void socket.close();
      void server.close();
    };
  });
  await streamer.command('broadcast', { on: true });
  await page.reload();
  await expect(page.locator('.on-air')).toHaveText('NAŽIVO');
  cutOff();
  await expect(page.getByRole('alert').first()).toHaveText('Bez spojenia so streamerom');
  // Nobody knows whether the viewers still see it.
  await expect(page.locator('.on-air')).toHaveCount(0);
  await expect(page.getByRole('group', { name: 'Vysielanie' }).locator('time')).toBeEmpty();
  await press(cut(page));
  await expect(page.locator('.ws-message')).toContainText('Pozri, čo je v programe');
  isCut = false;
  await expect(page.getByRole('alert').first()).toHaveText('Všetko ide');
  await expect(page.locator('.on-air')).toHaveText('NAŽIVO');
  // What was pressed meanwhile is not done later.
  await expect(key(page, 'PRE')).toHaveAccessibleName('PRE v programe');
});

test('the bar of a fade begins at its beginning', async ({ page, press }) => {
  // How far the clocks are apart is known only to about half a second.
  await page.addInitScript(() => {
    const now = Date.now.bind(Date);
    let behind = 0;
    Date.now = () => now() + behind;
    Object.assign(window, { goesWrong: () => (behind = 500) });
  });
  await page.reload();
  await expect(key(page, 'PRE')).toHaveAccessibleName('PRE v programe');
  await page.evaluate('goesWrong()');
  await page.waitForTimeout(300);
  await press(fade(page));
  const delay = page.locator('.runs').evaluate((bar) => getComputedStyle(bar).animationDelay);
  expect(parseFloat(await delay)).toBeCloseTo(0, 1);
});
