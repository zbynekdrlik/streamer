import { spawn } from 'node:child_process';
import { mkdtemp, readFile, rm } from 'node:fs/promises';
import { createServer, type Server, type Socket } from 'node:net';
import { tmpdir } from 'node:os';
import path from 'node:path';
import { createInterface } from 'node:readline';
import { test as base, expect, type Locator, type Page } from '@playwright/test';

export { expect };

type Source = 'pre' | 'pro' | 'post' | 'test';

/** What the page hears of the server, which can be held back for a moment, as on a slow way, or cut off. */
export class Way {
  private readonly held: (() => void)[] = [];
  private isHeld = false;
  private isCut = false;
  private end = () => {};

  static async of(page: Page): Promise<Way> {
    const way = new Way();
    await page.routeWebSocket(/\/api\/v1\/ws$/, (socket) => {
      if (way.isCut) return void socket.close();
      const server = socket.connectToServer();
      way.end = () => {
        void socket.close();
        void server.close();
      };
      server.onMessage((message) => {
        const pass = () => socket.send(message);
        // Without a sign of life the page gives the connection up after a few seconds.
        if (way.isHeld && !String(message).includes('"alive"')) way.held.push(pass);
        else pass();
      });
    });
    await page.reload();
    return way;
  }

  hold(): void {
    this.isHeld = true;
  }

  release(): void {
    this.isHeld = false;
    for (const pass of this.held.splice(0)) pass();
  }

  cut(): void {
    this.isCut = true;
    this.end();
  }

  mend(): void {
    this.isCut = false;
  }
}

/** The simulator: the real server and the real rules, without pictures. */
export class Streamer {
  constructor(readonly address: string, private readonly folder: string) {}

  async state() {
    const answer = await fetch(`${this.address}/api/v1/state`);
    return await answer.json();
  }

  /** What another client does meanwhile. */
  async command(name: string, body: object): Promise<void> {
    await this.ask('POST', `/api/v1/${name}`, body);
  }

  async signal(source: Source, signal: 'ok' | 'late' | 'lost' | 'off'): Promise<void> {
    await this.ask('PUT', `/sim/sources/${source}/signal`, { signal });
  }

  /** What is not in the state: `outputs`, `computer`, or `disk/room`. */
  async pretends(what: 'outputs' | 'computer' | 'disk/room', body: object): Promise<void> {
    await this.ask('PUT', `/sim/${what}`, body);
  }

  /** Whether restreamer takes the broadcast, or the disk the recording. */
  async works(what: 'restreamer' | 'disk', works: boolean): Promise<void> {
    await this.ask('PUT', `/sim/${what}`, { works });
  }

  /** Begins to give the live picture of the preview and the sources. */
  async card(): Promise<Card> {
    return Card.at(path.join(this.folder, 'view.sock'), 'live-picture.h264', [1280, 900]);
  }

  /** Begins to give what goes out. */
  async output(): Promise<Card> {
    return Card.at(path.join(this.folder, 'output.sock'), 'live-program.h264', [1920, 1080]);
  }

  /** The same with so few points that a browser has them at once, also where no card decodes them. It can flash. */
  async light(): Promise<Card> {
    return Card.at(path.join(this.folder, 'output.sock'), 'live-small.h264', [320, 180]);
  }

  private async ask(method: string, where: string, body: object): Promise<void> {
    const answer = await fetch(this.address + where, {
      method,
      headers: { 'content-type': 'application/json', 'x-client': 'companion' },
      body: JSON.stringify(body),
    });
    expect(answer.ok, `${method} ${where}: ${await answer.text()}`).toBe(true);
  }
}

/** What `streamer-view` and `streamer-final` do: give a picture that they have encoded, always the same one here. */
export class Card {
  private readonly open = new Set<Socket>();
  /** One for the whole picture and one for that in fewer bits, which a page gets when its line or its computer is slow. */
  private readonly servers: Server[];

  /** With `false` it has no picture to give: nobody writes one. */
  private isWritten = true;

  /** The next pictures belong to a slot that begins so many ms from now. */
  ahead = 0;
  /** So many of the next ones are another one. */
  private flashes = 0;

  private constructor(
    private readonly picture: Buffer,
    private readonly flashed: Buffer,
    private readonly size: readonly [number, number],
  ) {
    const serve = (socket: Socket) => {
      this.open.add(socket);
      let number = 0n;
      const again = setInterval(() => {
        if (this.isWritten) socket.write(this.message((number += 1n)));
      }, 1000 / 30);
      // It has nothing to answer.
      socket.on('data', () => {});
      socket.on('error', () => {});
      socket.on('close', () => {
        clearInterval(again);
        this.open.delete(socket);
      });
      socket.write(says(this.isWritten ? LIVE : NO_WRITER));
    };
    this.servers = [createServer(serve), createServer(serve)];
  }

  static async at(socket: string, picture: string, size: readonly [number, number]): Promise<Card> {
    const read = (name: string) => readFile(path.join(import.meta.dirname, name));
    const card = new Card(await read(picture), await read('live-flash.h264'), size);
    for (const [n, at] of [socket, socket.replace('.sock', '-small.sock')].entries()) {
      await new Promise<void>((resolve) => card.servers[n]!.listen(at, resolve));
    }
    return card;
  }

  /** How many connections take it: some while a page watches. */
  get takers(): number {
    return this.open.size;
  }

  /** Whether there is a picture. */
  writes(isWritten: boolean): void {
    this.isWritten = isWritten;
    for (const socket of this.open) socket.write(says(isWritten ? LIVE : NO_WRITER));
  }

  /** Is white for a third of a second. Only of a light one. */
  flash(): void {
    this.flashes = 10 * this.takers;
  }

  close(): void {
    for (const server of this.servers) server.close();
    for (const socket of this.open) socket.destroy();
  }

  /** As in `message.rs` of wstack-view. */
  private message(number: bigint): Buffer {
    const head = Buffer.alloc(32);
    const now = BigInt(Date.now() + this.ahead) * 1_000_000n;
    head.set([1, 1, 1, 1]);
    head.writeUInt16LE(this.size[0], 4);
    head.writeUInt16LE(this.size[1], 6);
    head.writeBigUInt64LE(number, 8);
    head.writeBigInt64LE(now, 16);
    head.writeBigInt64LE(now, 24);
    const isFlash = this.flashes > 0;
    this.flashes -= Number(isFlash);
    const whole = Buffer.concat([head, isFlash ? this.flashed : this.picture]);
    return Buffer.concat([length(whole), whole]);
  }
}

/** The states of wstack-view. */
const NO_WRITER = 2;
const LIVE = 5;

function says(state: number): Buffer {
  const message = Buffer.from([2, 1, state]);
  return Buffer.concat([length(message), message]);
}

function length(message: Buffer): Buffer {
  const length = Buffer.alloc(4);
  length.writeUInt32LE(message.length);
  return length;
}

const program = path.resolve(import.meta.dirname, process.env.STREAMER_SIM ?? '../target/debug/streamer-sim');

type Press = (what: Locator) => Promise<void>;

export const test = base.extend<{ givesPicture: boolean; streamer: Streamer; press: Press }>({
  /** With a finger where the device has a touch screen, else with the mouse. */
  press: async ({ hasTouch }, use) => use((what) => (hasTouch ? what.tap() : what.click())),

  /** Whether there are programs for the live pictures. They are `streamer.card` and `streamer.output`, and do not run yet. */
  givesPicture: [false, { option: true }],

  streamer: async ({ givesPicture }, use) => {
    // The way to a socket has to be short.
    const folder = await mkdtemp(path.join(tmpdir(), 'st-e2e-'));
    const args = ['--listen', '127.0.0.1:0', '--box', 'stream-test', '--fade-ms', '1500'];
    const at = (socket: string) => path.join(folder, socket);
    if (givesPicture) args.push('--view', at('view.sock'), '--program-view', at('output.sock'));
    const child = spawn(program, args, { env: { ...process.env, RUST_LOG: 'info' }, stdio: ['ignore', 'pipe', 'inherit'] });
    const address = await new Promise<string>((resolve, reject) => {
      child.on('error', reject);
      child.on('exit', (code) => reject(new Error(`the simulator ended with ${code}`)));
      createInterface(child.stdout).on('line', (line) => {
        const found = /listening at (http:\S+)/.exec(line);
        if (found?.[1]) resolve(found[1]);
      });
    });
    await use(new Streamer(address, folder));
    child.removeAllListeners('exit');
    const ended = new Promise((resolve) => child.on('exit', resolve));
    child.kill();
    await ended;
    await rm(folder, { recursive: true });
  },

  /** The page is open, and at the end of the test its console has to be empty. */
  page: async ({ page, streamer }, use) => {
    const said: string[] = [];
    page.on('console', (message) => {
      // Chromium says it when somebody goes to another page before the live picture has a connection. Nothing is wrong.
      if (message.text().endsWith('WebSocket is closed before the connection is established.')) return;
      if (['error', 'warning'].includes(message.type())) said.push(`${message.type()}: ${message.text()}`);
    });
    page.on('pageerror', (error) => said.push(`broken: ${error.message}`));
    await page.goto(streamer.address);
    await expect(page.locator('#version')).toHaveText(/^v\d+\.\d+\.\d+$/);
    await expect(page.getByRole('region', { name: 'Program' })).toBeVisible();
    await use(page);
    expect(said).toEqual([]);
  },
});
