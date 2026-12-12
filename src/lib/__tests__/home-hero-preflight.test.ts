/** @jest-environment node */

import { Resolver } from 'dns/promises';
import { EventEmitter } from 'events';
import { get } from 'https';
import { PassThrough } from 'stream';
import { runInThisContext } from 'vm';

import { heroPreflight } from '../home-hero-preflight';

jest.mock('https', () => ({ ...jest.requireActual('https'), get: jest.fn() }));
jest.mock('../home-hero-image', () => ({
  maxHeroBytes: 8388608,
  encodeHeroImage: async (bytes: Buffer) => {
    if (bytes.toString() !== 'image') throw Error();
    return bytes;
  },
  storeHeroImage: jest.fn(async () => 'stored'),
}));

const first = 'https://first.invalid/a';
const other = 'https://other.invalid/b';
const third = 'https://third.invalid/c';
const choices = (...urls: string[]) =>
  urls.map((href) => ({ href, poster: true }));
const lookup = jest.spyOn(Resolver.prototype, 'resolve4');
const request = get as jest.Mock;
const image = Buffer.from('image');
const mockAddress = [93, 184, 216, 34].join('.');
function configured() {
  const select = heroPreflight();
  if (!select) throw Error('Missing preflight');
  return select;
}
beforeAll(() => {
  Object.assign(globalThis, runInThisContext('({ AbortSignal })'));
});
beforeEach(() => {
  process.env.HOME_HERO_IMAGE_HOSTS =
    'first.invalid,other.invalid,third.invalid,localhost,127.0.0.1';
  lookup.mockReset().mockResolvedValue([mockAddress]);
  request.mockReset();
});
afterAll(() => {
  delete process.env.HOME_HERO_IMAGE_HOSTS;
  lookup.mockRestore();
});

function reply(statusCode: number, bytes = image, size = bytes.length) {
  request.mockImplementationOnce((_, receive) => {
    const res = Object.assign(new PassThrough(), {
      statusCode,
      headers: { 'content-length': size },
    });
    receive(res);
    res.end(bytes);
    return new EventEmitter();
  });
}

it('does no DNS or download without explicit host approval', async () => {
  const select = configured();
  await select(
    choices(
      'http://first.invalid/a',
      first + '?',
      first + '#x',
      'https://first.invalid:8443/a',
      'https://u:p@first.invalid/a',
      'https://localhost/a',
      'https://127.0.0.1/a',
      'https://sub.first.invalid/a'
    )
  );
  expect(lookup).not.toHaveBeenCalled();
  delete process.env.HOME_HERO_IMAGE_HOSTS;
  expect(heroPreflight()).toBeUndefined();
});

it('fails closed on mixed, local and special answers', async () => {
  const select = configured();
  for (const ip of [
    '10.0.0.1',
    '169.254.169.254',
    '127.0.0.1',
    '192.168.0.1',
    '172.16.0.1',
    '100.64.0.1',
    '192.0.2.1',
    '198.18.0.1',
    '224.0.0.1',
    '255.255.255.255',
    '::1',
  ]) {
    lookup.mockResolvedValueOnce([mockAddress, ip]);
    await expect(select(choices(first))).resolves.toBeUndefined();
  }
  expect(request).not.toHaveBeenCalled();
});

it.each([401, 403, 418, 429])(
  'stops a host after %i and pins the other address with TLS identity',
  async (status) => {
    const select = configured();
    reply(status);
    reply(200);
    expect(await select(choices(first, first + '2', other))).toMatchObject({
      choice: { href: other },
      cover: 'stored',
    });
    await expect(select(choices(first + '3'))).resolves.toBeUndefined();
    expect(request).toHaveBeenCalledTimes(2);
    expect(lookup).toHaveBeenCalledTimes(2);
    expect(request.mock.calls[1][0]).toEqual({
      hostname: mockAddress,
      servername: 'other.invalid',
      headers: { Host: 'other.invalid' },
      path: '/b',
      rejectUnauthorized: true,
      agent: false,
      signal: expect.anything(),
    });
  }
);

it('bounds attempts, rejects redirects, broken bytes and oversized bodies', async () => {
  const select = configured();
  reply(302);
  reply(200, Buffer.from('bad'));
  await expect(select(choices(first, other, third))).resolves.toBeUndefined();
  expect(request).toHaveBeenCalledTimes(2);
  reply(200, image, 9000000);
  reply(200, Buffer.alloc(8388609), 0);
  await expect(select(choices(first, other))).resolves.toBeUndefined();
});

it('shares per-work and refresh budgets with old chart migration', async () => {
  const select = configured();
  for (let i = 0; i < 24; i++) reply(302);
  await select(choices(first, other), 6, 'work');
  await select(choices(third), 0, 'work');
  expect(request).toHaveBeenCalledTimes(2);
  for (let i = 0; i < 24; i++) await select(choices(first), 6);
  expect(request).toHaveBeenCalledTimes(18);
  for (let i = 0; i < 12; i++) await select(choices(other));
  expect(request).toHaveBeenCalledTimes(24);
});

it('aborts a stalled request and continues with a different host', async () => {
  request.mockImplementationOnce(({ signal }) => {
    const req = new EventEmitter();
    signal.addEventListener('abort', () => req.emit('error', Error()));
    return req;
  });
  reply(200);
  expect(await configured()(choices(first, other))).toMatchObject({
    choice: { href: other },
  });
}, 7000);
