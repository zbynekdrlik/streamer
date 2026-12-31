import type { Page } from '@playwright/test';

import { expect, test, Way } from '../streamer.ts';

const preview = (page: Page) => page.getByRole('region', { name: 'Náhľad' });
const program = (page: Page) => page.getByRole('region', { name: 'Program' });
const key = (page: Page, name: string) =>
  page.getByRole('group', { name: 'Do náhľadu' }).getByRole('button', { name: new RegExp(`^${name}`) });
const fade = (page: Page) => page.getByRole('button', { name: /^Fade/ });
const cut = (page: Page) => page.getByRole('button', { name: 'Cut', exact: true });
/** While a fade runs its key is really off. Before a choice it can be pressed and only says why it does nothing. */
const fades = (page: Page, does = true) =>
  does ? expect(fade(page)).toHaveAttribute('disabled') : expect(fade(page)).not.toHaveAttribute('disabled');
/**
 * Presses Cut as soon as the page shows this of a source, or that a fade is over, as somebody does whose finger is on
 * its way already. It has to be asked for before that: a press from here comes much later on a busy computer. What it
 * gives waits for the press.
 */
async function cutWhen(page: Page, shown: string | null): Promise<() => Promise<void>> {
  const press = await cut(page).evaluateHandle((key: HTMLElement, shown) => {
    const isShown = () =>
      shown === null
        ? !document.querySelector('.runs')
        : [...document.querySelectorAll('.source .foot')].some((it) => it.textContent === shown);
    if (isShown()) throw new Error('it is shown already');
    const isPressed = new Promise<void>((done) => {
      const changes = new MutationObserver(() => {
        if (!isShown()) return;
        changes.disconnect();
        key.click();
        done();
      });
      changes.observe(document.body, { subtree: true, childList: true, characterData: true });
    });
    return { isPressed };
  }, shown);
  return () => press.evaluate(({ isPressed }) => isPressed);
}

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
  await fades(page);
  await expect(program(page).getByRole('heading')).toHaveText('PROGRAMPRO');
  await expect(preview(page).getByRole('heading')).toHaveText('NÁHĽADPRE');
  await fades(page, false);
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
  await press(key(page, 'POST'));
  await press(cut(page));
  await expect(key(page, 'POST')).toHaveAccessibleName('POST v programe');
  await expect(key(page, 'PRE')).toHaveAccessibleName('PRE v náhľade');
  // It would not end by itself in this test.
  await streamer.command('take', { kind: 'fade', durationMs: 10_000 });
  await fades(page);
  await press(cut(page));
  await fades(page, false);
  expect(await streamer.state()).toMatchObject({ program: 'pre', preview: 'post', transition: { active: false } });
});

test('a cut that comes after the end of the fade does not take it back', async ({ page, press, streamer }) => {
  const way = await Way.of(page);
  await press(key(page, 'POST'));
  await press(fade(page));
  await fades(page);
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
  await press(key(page, 'POST'));
  way.hold();
  await press(cut(page));
  await press(cut(page));
  await page.waitForTimeout(300);
  expect(await streamer.state()).toMatchObject({ program: 'post', preview: 'pre' });
  way.release();
});

for (const [name, change] of [['cut', cut], ['fade', fade]] as const) {
  test(`a source that was chosen just before goes out with a ${name}`, async ({ page, press, streamer }) => {
    const way = await Way.of(page);
    await expect(key(page, 'POST')).toHaveAccessibleName('POST v náhľade');
    // The page still shows the source before it in the preview.
    way.hold();
    await press(key(page, 'PRO'));
    await press(change(page));
    await expect.poll(async () => (await streamer.state()).program).toBe('pro');
    way.release();
    await expect(key(page, 'PRO')).toHaveAccessibleName('PRO v programe');
  });
}

test('a double click is one press', async ({ page, press, streamer }) => {
  const second = await cutWhen(page, 'POSTv programe');
  await press(key(page, 'POST'));
  await press(cut(page));
  await second();
  await page.waitForTimeout(300);
  expect(await streamer.state()).toMatchObject({ program: 'post', preview: 'pre' });
  // Whoever chose something meanwhile means it.
  await press(key(page, 'PRO'));
  await press(cut(page));
  await expect(key(page, 'PRO')).toHaveAccessibleName('PRO v programe');
  await page.waitForTimeout(600);
  await press(key(page, 'POST'));
  await press(cut(page));
  await expect(key(page, 'POST')).toHaveAccessibleName('POST v programe');
});

for (const chosen of [undefined, 'PRO']) {
  test(`a cut that is meant for the fade does not come after it, ${chosen ?? 'nothing'} chosen`, async ({ page, press, streamer }) => {
    await streamer.command('take', { kind: 'fade', durationMs: 5000 });
    await fades(page);
    const pressed = await cutWhen(page, null);
    if (chosen) await press(key(page, chosen));
    await pressed();
    await page.waitForTimeout(300);
    expect(await streamer.state()).toMatchObject({ program: 'post', preview: chosen?.toLowerCase() ?? 'pre' });
  });
}

test('of two people who cut to the same source the second one does not take it back', async ({ page, press, streamer }) => {
  await press(key(page, 'PRO'));
  await expect(key(page, 'PRO')).toHaveAccessibleName('PRO v náhľade');
  await page.waitForTimeout(600);
  const pressed = await cutWhen(page, 'PROv programe');
  await streamer.command('program', { source: 'pro', kind: 'cut' });
  await pressed();
  await page.waitForTimeout(300);
  expect(await streamer.state()).toMatchObject({ program: 'pro', preview: 'pre' });
});

test('what another person puts into the preview does not go out before it can be seen', async ({ page, press, streamer }) => {
  await expect(key(page, 'POST')).toHaveAccessibleName('POST v náhľade');
  await press(key(page, 'POST'));
  const pressed = await cutWhen(page, 'PROv náhľade');
  await streamer.command('preview', { source: 'pro' });
  await pressed();
  await expect(key(page, 'POST')).toHaveAccessibleName('POST v programe');
});

test('the keys do not depend on the clock', async ({ page, press }) => {
  await page.addInitScript(() => {
    const now = Date.now.bind(Date);
    addEventListener('set-back', () => (Date.now = () => now() - 60_000));
  });
  await page.reload();
  await press(key(page, 'POST'));
  await press(cut(page));
  await expect(key(page, 'POST')).toHaveAccessibleName('POST v programe');
  await page.evaluate(() => dispatchEvent(new Event('set-back')));
  await page.waitForTimeout(600);
  await press(key(page, 'PRE'));
  await press(cut(page));
  await expect(key(page, 'PRE')).toHaveAccessibleName('PRE v programe');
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

test('a key that is held down is one press', async ({ page, press, streamer }) => {
  await press(key(page, 'POST'));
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
  await streamer.command('broadcast', { on: true });
  // The recording of PRO ends by itself half a minute after POST.
  for (const source of ['pro', 'post']) await streamer.command('program', { source, kind: 'cut' });
  const way = await Way.of(page);
  await expect(page.locator('.on-air')).toHaveText('NAŽIVO');
  const lines = ['Vysielanie', 'Záznam'].map((name) => page.getByRole('group', { name }));
  for (const line of lines) await expect(line.locator('time')).not.toBeEmpty();
  way.cut();
  await expect(page.getByRole('alert').first()).toHaveText('Bez spojenia so streamerom');
  // Nobody knows whether the viewers still see it.
  await expect(page.locator('.on-air')).toHaveCount(0);
  for (const line of lines) {
    await expect(line.locator('time')).toBeEmpty();
    await expect(line.locator('span')).toBeEmpty();
    await expect(line.locator('i')).toHaveClass('dot none');
  }
  await press(key(page, 'PRO'));
  await press(cut(page));
  await expect(page.locator('.ws-message')).toContainText('Najprv sa pozri');
  way.mend();
  await expect(page.getByRole('alert').first()).toHaveText('Všetko ide');
  await expect(page.locator('.on-air')).toHaveText('NAŽIVO');
  // What was pressed meanwhile is not done later.
  await expect(key(page, 'POST')).toHaveAccessibleName('POST v programe');
});

/** Beside the keys stands what they would do. */
const next = (page: Page) => page.locator('.next');
const FIRST = 'Najprv vyber, čo má ísť do programu';

test('a stray press changes nothing and says why', async ({ page, press, streamer }) => {
  const message = page.locator('.ws-message');
  await expect(next(page)).toHaveText(FIRST);
  for (const change of [cut, fade]) {
    await expect(change(page)).toHaveAttribute('aria-disabled', 'true');
    await change(page).dispatchEvent('click');
    await expect(message).toContainText(FIRST);
  }
  expect(await streamer.state()).toMatchObject({ program: 'pre', preview: 'post', transition: { active: false } });

  // Whoever chooses means it, and that is for one change.
  await press(key(page, 'POST'));
  await expect(next(page)).toHaveText('Do programu pôjde POST');
  await expect(cut(page)).not.toHaveAttribute('aria-disabled');
  await press(cut(page));
  await expect(key(page, 'POST')).toHaveAccessibleName('POST v programe');
  await expect(next(page)).toHaveText(FIRST);
  await page.waitForTimeout(600);
  await cut(page).dispatchEvent('click');
  await page.waitForTimeout(300);
  expect((await streamer.state()).program).toBe('post');
});

test('a choice on the Stream Deck opens the keys too', async ({ page, press, streamer }) => {
  await expect(next(page)).toHaveText(FIRST);
  await streamer.command('preview', { source: 'pro' });
  await expect(next(page)).toHaveText('Do programu pôjde PRO');
  await page.waitForTimeout(600);
  await press(cut(page));
  await expect(key(page, 'PRO')).toHaveAccessibleName('PRO v programe');
  await streamer.command('take', { kind: 'fade', durationMs: 10_000 });
  await expect(next(page)).toHaveText('Fade ide, Cut ho ukončí');
  await press(cut(page));
  await fades(page, false);
  await expect(next(page)).toHaveText(FIRST);
});

test('a key of which nothing comes opens nothing', async ({ page, press, streamer }) => {
  // PRE is on the air already.
  await press(key(page, 'PRE'));
  await page.waitForTimeout(300);
  await expect(next(page)).toHaveText(FIRST);
  await cut(page).dispatchEvent('click');
  await page.waitForTimeout(300);
  expect(await streamer.state()).toMatchObject({ program: 'pre', preview: 'post' });
});

test('what was chosen long ago is chosen once more', async ({ page, press }) => {
  await press(key(page, 'POST'));
  await expect(next(page)).toHaveText('Do programu pôjde POST');
  // What the page measures with. Its connection has nothing to do with it.
  const passes = (minutes: number) =>
    page.evaluate((ms) => {
      const now = performance.now.bind(performance);
      performance.now = () => now() + ms;
    }, minutes * 60_000);
  await passes(4.5);
  await page.waitForTimeout(600);
  await expect(next(page)).toHaveText('Do programu pôjde POST');
  await passes(1);
  await expect(next(page)).toHaveText(FIRST);
  await press(key(page, 'POST'));
  await press(cut(page));
  await expect(key(page, 'POST')).toHaveAccessibleName('POST v programe');
});

test('the keys of a change are no larger than a finger needs, and nothing lies close to them', async ({ page }) => {
  const [first, second] = [(await fade(page).boundingBox())!, (await cut(page).boundingBox())!];
  for (const { width, height } of [first, second]) {
    expect(width).toBeLessThanOrEqual(120);
    expect(height).toBeGreaterThanOrEqual(40);
    expect(height).toBeLessThanOrEqual(48);
  }
  expect(second.x - (first.x + first.width)).toBeGreaterThanOrEqual(10);
  expect(second.y).toBe(first.y);
});

/** How much of the bar is there already, in seconds. */
const gone = (page: Page) => page.locator('.runs').evaluate((bar) => -parseFloat(getComputedStyle(bar).animationDelay));

test('the bar of a fade begins at its beginning', async ({ page, press }) => {
  // The page learns the time of the server in whole seconds, so it can be wrong by half of one. Here it is just that.
  await page.route('**/api/status', async (route) => {
    const response = await route.fetch();
    await new Promise((done) => setTimeout(done, 1000 - (Date.now() % 1000)));
    const date = new Date().toUTCString();
    await route.fulfill({ response, headers: { ...response.headers(), date } });
  });
  await page.reload();
  await page.waitForResponse('**/api/status');
  await expect(key(page, 'PRE')).toHaveAccessibleName('PRE v programe');
  await press(key(page, 'POST'));
  await page.waitForTimeout(300);
  await press(fade(page));
  expect(await gone(page)).toBeCloseTo(0, 1);
});

test('a page that comes during a fade shows the rest of it, also on a phone whose clock is wrong', async ({ page, streamer }) => {
  await page.addInitScript(() => {
    const now = Date.now.bind(Date);
    Date.now = () => now() + 60_000;
  });
  await streamer.command('take', { kind: 'fade', durationMs: 10_000 });
  await page.waitForTimeout(3000);
  await page.reload();
  await fades(page);
  await expect.poll(() => gone(page)).toBeLessThan(6);
  expect(await gone(page)).toBeGreaterThan(2);
});
