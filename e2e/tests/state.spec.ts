import type { Page } from '@playwright/test';

import { expect, test } from '../streamer.ts';

const group = (page: Page, name: string) => page.getByRole('region', { name });
/** The line that begins with this. */
const line = (page: Page, of: string, name: string) =>
  group(page, of).getByRole('listitem').filter({ has: page.locator('b', { hasText: new RegExp(`^${name}`) }) });
const link = (page: Page, name: string) => page.getByRole('navigation').getByRole('link', { name });

test('Stav says what comes, what goes out and how the computer is', async ({ page, press, streamer }) => {
  await streamer.command('broadcast', { on: true });
  await press(link(page, 'Stav'));
  await expect(link(page, 'Stav')).toHaveAttribute('aria-current', 'page');
  await expect(page.getByRole('region', { name: 'Program', exact: true })).toHaveCount(0);

  await expect(group(page, 'Prichádza').getByRole('heading')).toHaveText(/^Prichádzaod štartu o \d+:\d\d$/);
  await expect(line(page, 'Prichádza', 'Obraz zo strihu')).toHaveText(/oneskorenie 0,\d sidenič sa nestratilo$/);
  await expect(line(page, 'Prichádza', 'Zvuk')).toHaveText(/idenič sa nestratilo$/);
  await expect(line(page, 'Prichádza', 'Stránka PRE')).toHaveText('Stránka PREide');
  await expect(line(page, 'Prichádza', 'Stránka POST')).toHaveText('Stránka POSTide');

  await expect(line(page, 'Odchádza', 'Vysielanie')).toHaveText(/do restreamera, 3840 × 2160\d+,\d Mbit\/sod \d+:\d\d$/);
  await expect(line(page, 'Odchádza', 'Záznam')).toHaveText('Záznamnenahráva sa');
  await expect(line(page, 'Odchádza', 'NDI')).toHaveText('NDISTREAM-TEST (stream)ideberie si ho 2×');
  await expect(line(page, 'Odchádza', 'Obrazy načas')).toHaveText(/všetky$/);

  await expect(group(page, 'Počítač').getByRole('heading')).toHaveText('Počítačstream-test');
  await expect(line(page, 'Počítač', 'Procesor')).toHaveText('Procesor34 %61 °C');
  await expect(line(page, 'Počítač', 'Grafická karta')).toHaveText('Grafická karta41 %58 °C');
  await expect(line(page, 'Počítač', 'Disk na záznam')).toHaveText(/GB voľnýchešte \d+ hodín$/);
  await expect(group(page, 'Programy').getByRole('listitem')).toHaveText(Array(4).fill(/beží.*od \d+:\d\d$/));
  await expect(page.locator('.fact.bad')).toHaveCount(0);

  await streamer.command('recording', { on: true });
  await expect(line(page, 'Odchádza', 'Záznam')).toHaveText(/\.mkv\d+ MBod \d+:\d\d$/);
});

test('what is wrong is seen there', async ({ page, press, streamer }) => {
  await streamer.command('take', { kind: 'cut' });
  await press(page.getByRole('link', { name: 'Všetko ide' }));
  const picture = line(page, 'Prichádza', 'Obraz zo strihu');
  await expect(picture).toHaveText(/nič sa nestratilo$/);
  await expect(page.locator('.fact.bad')).toHaveCount(0);

  await streamer.signal('post', 'lost');
  await streamer.pretends('outputs', { pictures: { leftOut: 1 }, ndi: null });
  await streamer.pretends('disk/room', { hours: 2 });
  const program = { state: 'runs', restarts: 0 };
  await streamer.pretends('computer', {
    processor: { percent: 97, celsius: 71 },
    card: {},
    programs: [{ id: 'engine', ...program }, { id: 'pages', state: 'fails', restarts: 3 }],
  });
  await expect(line(page, 'Prichádza', 'Stránka POST')).toHaveText('Stránka POSTneprichádza');
  await expect(line(page, 'Odchádza', 'NDI')).toHaveText('NDIneodpovedá');
  await expect(line(page, 'Odchádza', 'Obrazy načas')).toHaveText(/chýbal 1 obraznaposledy o \d+:\d\d$/);
  await expect(line(page, 'Počítač', 'Procesor')).toHaveText('Procesor97 %71 °C');
  await expect(line(page, 'Počítač', 'Grafická karta')).toHaveCount(0);
  await expect(line(page, 'Počítač', 'Disk na záznam')).toHaveText(/ešte 2 hodiny$/);
  await expect(line(page, 'Programy', 'Stránky PRE a POST')).toHaveText(/padá, spúšťa sa znovaspadol 3×$/);
  await expect(page.locator('.fact.bad')).toHaveCount(6);
  await expect(group(page, 'Programy').getByRole('listitem')).toHaveCount(2);

  await streamer.signal('pro', 'lost');
  await expect(picture).toHaveText(/neprichádzauž [1-9] s$/);
  await expect(picture).toHaveClass(/bad/);
  await streamer.signal('pro', 'ok');
  await expect(picture).toHaveText(/idechýbal[io]? \d+ obraz(y|ov)?$/);
});

test('the open page stands in the address, and only Stav asks for more', async ({ page, press, streamer }) => {
  let asked = 0;
  page.on('request', (request) => (asked += Number(request.url().endsWith('/api/v1/outputs'))));
  await expect(link(page, 'Ovládanie')).toHaveAttribute('aria-current', 'page');
  await press(link(page, 'Stav'));
  await expect.poll(() => asked).toBeGreaterThan(1);
  await page.reload();
  await expect(group(page, 'Programy')).toBeVisible();
  await expect(page).toHaveURL(`${streamer.address}/#stav`);

  await page.goBack();
  await expect(page.getByRole('region', { name: 'Program', exact: true })).toBeVisible();
  await expect(group(page, 'Programy')).toHaveCount(0);
  const before = asked;
  // It would have asked twice more.
  await page.waitForTimeout(2200);
  expect(asked).toBeLessThanOrEqual(before + 1);
});

test('the end of Stav can be read whole', async ({ page }) => {
  await link(page, 'Stav').click();
  const last = group(page, 'Programy').getByRole('listitem').last();
  await last.waitFor();
  await page.evaluate(() => scrollTo(0, document.documentElement.scrollHeight));
  const { isFree, wide } = await last.evaluate((it) => {
    const { left, bottom } = it.getBoundingClientRect();
    const isFree = it.contains(document.elementFromPoint(left + 30, bottom - 2));
    return { isFree, wide: document.documentElement.scrollWidth - innerWidth };
  });
  expect(isFree).toBe(true);
  expect(wide).toBeLessThanOrEqual(0);
});
