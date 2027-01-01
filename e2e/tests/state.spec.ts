import { createServer } from 'node:http';
import type { AddressInfo } from 'node:net';
import type { Page } from '@playwright/test';

import { expect, test, Way } from '../streamer.ts';

const group = (page: Page, name: string) => page.getByRole('region', { name });
/** The line that begins with this. */
const line = (page: Page, of: string, name: string) =>
  group(page, of).getByRole('listitem').filter({ has: page.locator('b', { hasText: new RegExp(`^${name}`) }) });
const link = (page: Page, name: string) => page.getByRole('navigation').getByRole('link', { name, exact: true });

test('Stav says what comes, what goes out and how the computer is', async ({ page, press, streamer }) => {
  await streamer.command('broadcast', { on: true });
  await press(link(page, 'Stav'));
  await expect(link(page, 'Stav')).toHaveAttribute('aria-current', 'page');
  await expect(page.getByRole('region', { name: 'Program', exact: true })).toHaveCount(0);

  await expect(group(page, 'Prichádza').getByRole('heading')).toHaveText(/^Prichádzaod štartu o \d+:\d\d$/);
  await expect(line(page, 'Prichádza', 'Obraz zo strihu')).toHaveText(/oneskorenie 0,\d sidenič sa nestratilo$/);
  await expect(line(page, 'Prichádza', 'Zvuk')).toHaveText(/idenič sa nestratilo$/);
  await expect(line(page, 'Prichádza', 'Stránka PRE')).toHaveText('Stránka PREpresenter.lan/stream/preide');
  await expect(line(page, 'Prichádza', 'Stránka POST')).toHaveText('Stránka POSTpresenter.lan/stream/postide');

  await expect(line(page, 'Odchádza', 'Vysielanie')).toHaveText(/do restreamera, 3840 × 2160(1[6-9]|2\d),\d Mbit\/sod \d+:\d\d$/);
  await expect(line(page, 'Odchádza', 'Záznam')).toHaveText('Záznamnenahráva sa');
  await expect(line(page, 'Odchádza', 'NDI')).toHaveText('NDISTREAM-TEST (stream)ideberie si ho 2×');
  await expect(line(page, 'Odchádza', 'Obrazy načas')).toHaveText(/všetky$/);
  await expect(line(page, 'Prichádza', 'Kvalita obrazu zo strihu')).toHaveText(/8 bitov na bod$/);
  await expect(line(page, 'Odchádza', 'Spojenie s restreamerom')).toHaveText(/stíhabez výpadku$/);

  await expect(line(page, 'Odchádza', 'Výstup')).toHaveText('Výstupako ho dostáva divák, späť z restreamerabez chyby');

  await expect(line(page, 'Kódovanie', 'Obraz')).toHaveText('ObrazH.264 High, kóduje streamer-sim3840 × 216030 obrazov za sekundu');
  await expect(line(page, 'Kódovanie', 'Dátový tok obrazu')).toHaveText(/1[89],\d Mbit\/snajviac 19,0 Mbit\/s$/);
  await expect(line(page, 'Kódovanie', 'Kľúčový obraz')).toHaveText(/každé 2 s$/);
  await expect(line(page, 'Kódovanie', 'Zvuk')).toHaveText('ZvukAAC-LC320 kbit/s48 kHz, stereo');

  await expect(group(page, 'Počítač').getByRole('heading')).toHaveText('Počítačstream-test');
  await expect(line(page, 'Počítač', 'Procesor')).toHaveText('Procesor34 %61 °C');
  await expect(line(page, 'Počítač', 'Grafická karta')).toHaveText('Grafická karta41 %58 °C');
  await expect(line(page, 'Počítač', 'Disk na záznam')).toHaveText(/GB voľnýchešte \d+ hodín$/);
  await expect(line(page, 'Počítač', 'Pamäť')).toHaveText('Pamäť36 %');
  await expect(line(page, 'Počítač', 'Hodiny')).toHaveText(/v takte$/);
  await expect(group(page, 'Programy').getByRole('listitem')).toHaveText(Array(5).fill(/beží.*od \d+:\d\d$/));
  await expect(page.locator('.fact.bad')).toHaveCount(0);

  await streamer.command('recording', { on: true });
  await expect(line(page, 'Odchádza', 'Záznam')).toHaveText(/\.mkv\d+ MBod \d+:\d\d$/);
});

test('the figures stand under the keys, with the last minute drawn', async ({ page, streamer }) => {
  await streamer.command('broadcast', { on: true });
  const figures = page.getByRole('region', { name: 'Štatistiky' });
  const tile = (name: string) => figures.getByRole('region', { name });
  const says = (of: string, name: string) => tile(of).getByRole('listitem').filter({ hasText: name }).locator('b');
  await expect(tile('Čas výroby obrazu')).toHaveText(/\d+ms.*z 33 ms.*Od \d+:\d\d nechýba ani jeden obraz$/);
  await expect(tile('Kódovanie')).toHaveText(/1[89],\dMbit\/snajviac 19,0 Mbit\/s3840 × 2160, 30 obr\.\/s, H\.264 High$/);
  await expect(says('Zo strihu', 'Kvalita')).toHaveText('8 bitov na bod');
  await expect(says('Zo strihu', 'Stratené obrazy')).toHaveText('0');
  await expect(says('Von zo streamera', 'Vysielanie')).toHaveText(/Mbit\/s$/);
  await expect(says('Počítač', 'Hodiny')).toHaveText('v takte');
  await expect(says('Počítač', 'Procesor')).toHaveText('34 %, 61 °C');
  // Each second has a bar, and it goes on.
  const bars = () => tile('Kódovanie').locator('path.calm').evaluate((it) => it.getAttribute('d')!.split('M').length - 1);
  const before = await bars();
  await expect.poll(bars).toBeGreaterThan(before);

  await streamer.pretends('outputs', { ndi: null });
  await expect(says('Von zo streamera', 'NDI')).toHaveText('neodpovedá');
  await expect(tile('Von zo streamera').locator('.dot.bad')).toHaveCount(1);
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
  await expect(line(page, 'Prichádza', 'Stránka POST')).toHaveText('Stránka POSTpresenter.lan/stream/postneprichádza');
  await expect(line(page, 'Odchádza', 'NDI')).toHaveText('NDIneodpovedá');
  await expect(line(page, 'Odchádza', 'Obrazy načas')).toHaveText(/chýbal 1 obraznaposledy o \d+:\d\d$/);
  await expect(line(page, 'Počítač', 'Procesor')).toHaveText('Procesor97 %71 °C');
  await expect(line(page, 'Počítač', 'Grafická karta')).toHaveText('Grafická kartanedá sa zistiť');
  await expect(line(page, 'Počítač', 'Disk na záznam')).toHaveText(/ešte 2 hodiny$/);
  await expect(line(page, 'Programy', 'Stránky PRE a POST')).toHaveText(/padá, spúšťa sa znova3 pády$/);
  await expect(page.locator('.fact.bad')).toHaveCount(6);
  await expect(group(page, 'Programy').getByRole('listitem')).toHaveCount(2);

  await streamer.signal('pro', 'lost');
  await expect(picture).toHaveText(/neprichádzauž [1-9] s$/);
  await expect(picture).toHaveClass(/bad/);
  await streamer.signal('pro', 'ok');
  await expect(picture).toHaveText(/idechýbal[io]? \d+ obraz(y|ov)?$/);
});

test('a fault in what comes back is seen, and when it was', async ({ page, press, streamer }) => {
  const figure = page.getByRole('region', { name: 'Von zo streamera' }).getByRole('listitem').filter({ hasText: 'Výstup' });
  await expect(figure).toHaveText('Výstupbez chyby');
  await streamer.pretends('outputs', { back: { missing: 2, damaged: 1, silentMs: 40, unseen: 3 } });
  await expect(figure).toHaveText('Výstup3 zlé obrazy');
  await expect(figure.locator('.dot.bad')).toHaveCount(1);
  await press(link(page, 'Stav'));
  const output = line(page, 'Odchádza', 'Výstup');
  const faults = /3 zlé obrazychýbali 2, poškodený bol 1, chýbalo 40 ms zvuku, naposledy o \d+:\d\d/;
  await expect(output).toHaveText(new RegExp(`${faults.source}, PGM vynechalo 3, lebo počítač nestíhal$`));
  await expect(output).toHaveClass(/bad/);
});

test('what has no alert is told on every page', async ({ page, press, streamer }) => {
  const well = page.getByRole('link', { name: 'Všetko ide' });
  await well.focus();
  await press(link(page, 'Stav'));
  await expect(line(page, 'Odchádza', 'NDI')).toHaveText(/ide/);
  await expect(well).toBeVisible();
  const lost = { name: 'STREAM-TEST (stream)', signal: 'lost', receivers: 0, error: 'no nstack' };
  await streamer.pretends('outputs', { ndi: lost });
  await expect(line(page, 'Odchádza', 'NDI')).toHaveText('NDISTREAM-TEST (stream)nejde');
  await expect(line(page, 'Odchádza', 'NDI').getByRole('img')).toHaveAccessibleName('Pozor');
  await expect(well).toHaveCount(0);
  await expect(page.locator('.app')).not.toContainText('Všetko ide', { useInnerText: true });
  // At the beginning of a broadcast something is wrong for a moment too, so it is said when it lasts.
  const ill = page.getByRole('alert').getByRole('link', { name: 'Niečo nejde' });
  await expect(ill).toBeVisible({ timeout: 8000 });
  await press(link(page, 'Ovládanie'));
  await expect(ill).toBeVisible();
  await press(ill);
  await expect(line(page, 'Odchádza', 'NDI')).toBeVisible();
  await press(link(page, 'Ovládanie'));
  await streamer.pretends('outputs', { ndi: { ...lost, signal: 'ok', error: null } });
  await expect(well).toBeVisible();
});

test('an alert for something else does not hide it', async ({ page, streamer }) => {
  await streamer.pretends('disk/room', { hours: 5 });
  const notice = page.getByRole('alert').getByRole('link');
  await expect(notice).toHaveText('Na záznam ostáva miesto už len na 5 h');
  // Its line under Stav is bad too, and that is nothing new.
  await page.waitForTimeout(6500);
  await expect(notice).toHaveText('Na záznam ostáva miesto už len na 5 h');
  await streamer.pretends('outputs', { ndi: null });
  await expect(notice).toHaveText('Na záznam ostáva miesto už len na 5 h+1', { timeout: 8000 });
  await expect(notice).toHaveAttribute('title', /\nNiečo nejde$/);
  await streamer.pretends('disk/room', { hours: 50 });
  await expect(notice).toHaveText('Niečo nejde');
});

test('nothing is called well while the engine does not answer', async ({ page, press }) => {
  const well = page.getByRole('link', { name: 'Všetko ide' });
  await expect(well).toBeVisible();
  // As it is while the graphics card hangs: the connection is there, and the state does not change. A 503 would be an
  // error in the console, so it is an answer that says nothing.
  await page.route(/\/api\/v1\/(inputs|outputs)$/, (route) => route.fulfill({ json: {} }));
  await expect(well).toBeHidden();
  await press(link(page, 'Stav'));
  await expect(line(page, 'Odchádza', 'NDI')).toHaveText('NDInedá sa zistiť');
  await expect(page.locator('.app')).not.toContainText('Všetko ide', { useInnerText: true });
  await page.unroute(/\/api\/v1\/(inputs|outputs)$/);
  await expect(well).toBeVisible();
});

test('a login that has run out takes the keys from nobody', async ({ page, streamer }) => {
  // Cloudflare between the page and streamer. Playwright cannot give WebKit a redirect itself.
  let asked = 0;
  const login = createServer((_, answer) => {
    asked += 1;
    answer.writeHead(302, { location: 'https://login.invalid/', 'access-control-allow-origin': '*' }).end();
  });
  await new Promise<void>((resolve) => login.listen(0, '127.0.0.1', resolve));
  const at = `http://127.0.0.1:${(login.address() as AddressInfo).port}/`;
  await page.evaluate((at) => {
    const fetches = window.fetch;
    window.fetch = (request) => fetches(at, { redirect: (request as Request).redirect });
  }, at);
  await expect.poll(() => asked).toBeGreaterThan(6);
  // It is the same page, and it goes on.
  expect(await page.evaluate(() => window.fetch.toString())).toContain('redirect');
  await streamer.command('preview', { source: 'pro' });
  await expect(page.getByRole('button', { name: /^PRO/ })).toContainText('v náhľade');
  await expect(page.getByRole('alert').getByRole('link')).toHaveText('Prihlásenie vypršalo, po vysielaní otvor stránku znova');
  login.close();
});

test('the rate begins anew after a pause', async ({ page, press, streamer }) => {
  await streamer.command('broadcast', { on: true });
  await press(link(page, 'Stav'));
  const broadcast = line(page, 'Odchádza', 'Vysielanie');
  await expect(broadcast).toHaveText(/Mbit\/s/);
  // For a second there is only one answer after it. An assertion could look too late.
  const isAnew = page.waitForFunction(() => /3840 × 2160ide/.test(document.body.textContent ?? ''));
  await page.evaluate(() => document.dispatchEvent(new Event('visibilitychange', { bubbles: true })));
  await isAnew;
  await expect(broadcast).toHaveText(/Mbit\/s/);
});

test('whoever is at the notice stays there when it changes', async ({ page, streamer }) => {
  const notice = page.getByRole('alert').getByRole('link');
  await expect(notice).toHaveText('Všetko ide');
  await notice.focus();
  await streamer.signal('post', 'lost');
  await expect(notice).toHaveText('POST nemá obraz (je v náhľade)');
  await expect(notice).toBeFocused();
});

test('without a connection Stav calls nothing well but what the computer says itself', async ({ page, press, streamer }) => {
  await streamer.command('broadcast', { on: true });
  await streamer.command('program', { source: 'pro', kind: 'cut' });
  const way = await Way.of(page);
  await press(link(page, 'Stav'));
  const picture = line(page, 'Prichádza', 'Obraz zo strihu');
  await expect(picture.locator('i')).toHaveClass('dot');
  way.cut();
  await expect(page.getByRole('alert').first()).toHaveText('Bez spojenia so streamerom');
  for (const [name, old, sure] of [['Prichádza', 6, 0], ['Odchádza', 6, 0], ['Kódovanie', 4, 0], ['Počítač', 2, 4], ['Programy', 0, 5]] as const) {
    await expect(group(page, name).locator('.fact.old > i.none')).toHaveCount(old);
    await expect(group(page, name).locator('.fact:not(.old) > i:not(.none)')).toHaveCount(sure);
  }
  await expect(picture).toHaveCSS('opacity', '0.45');
  await expect(line(page, 'Počítač', 'Procesor')).toHaveCSS('opacity', '1');

  // Meanwhile the picture is lost. Nobody told the page when.
  await streamer.signal('pro', 'lost');
  way.mend();
  await expect(picture).toHaveText(/v programe stojí posledný obraz, zvuk ide ďalejneprichádza$/, { timeout: 15_000 });
  await expect(picture.locator('i')).toHaveClass('dot bad');
  await page.waitForTimeout(1100);
  await expect(picture).toHaveText(/neprichádza$/);
});

test('one goes on listening under Stav', async ({ page, press }) => {
  const played = () => page.evaluate('window.__listen().played') as Promise<number>;
  const key = page.getByRole('button', { name: 'Počúvať: Program' });
  await press(key);
  await expect.poll(played).toBeGreaterThan(20);
  await press(link(page, 'Stav'));
  await expect(group(page, 'Programy')).toBeVisible();
  const before = await played();
  await expect.poll(played).toBeGreaterThan(before + 20);
  await press(link(page, 'Ovládanie'));
  await expect(key).toHaveAttribute('aria-pressed', 'true');
  await press(key);
  await expect(key).toHaveAttribute('aria-pressed', 'false');
});

test('the open page stands in the address', async ({ page, press, streamer }) => {
  await expect(link(page, 'Ovládanie')).toHaveAttribute('aria-current', 'page');
  // Each begins at its top.
  await page.evaluate(() => (document.body.style.minHeight = '3000px') && scrollTo(0, 200));
  await press(link(page, 'Stav'));
  await expect.poll(() => page.evaluate(() => scrollY)).toBe(0);
  await page.reload();
  await expect(group(page, 'Programy')).toBeVisible();
  await expect(page).toHaveURL(`${streamer.address}/#stav`);

  await page.goBack();
  await expect(page.getByRole('region', { name: 'Program', exact: true })).toBeVisible();
  await expect(group(page, 'Programy')).toHaveCount(0);
});

test('what an answer said before the device slept is not called well after it', async ({ page, press }) => {
  await press(link(page, 'Stav'));
  const programs = group(page, 'Programy').locator('.fact');
  await expect(programs.locator('i:not(.none)')).toHaveCount(5);
  // It wakes a minute later, and there is no network yet.
  let answer = () => {};
  const isBack = new Promise<void>((resolve) => (answer = resolve));
  await page.route(/\/api\/v1\/computer$/, async (route) => {
    await isBack;
    await route.continue();
  });
  await page.waitForTimeout(1200);
  await page.evaluate(() => {
    const now = Date.now;
    Date.now = () => now() + 60_000;
  });
  // As it was, and not as if the answer had come and said nothing.
  await expect(page.getByRole('region', { name: 'Programy' }).locator('.fact.old > i.none')).toHaveCount(5, { timeout: 2000 });
  answer();
  await expect(programs.locator('i:not(.none)')).toHaveCount(5);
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
