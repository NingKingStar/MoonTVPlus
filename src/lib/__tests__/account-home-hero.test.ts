/** @jest-environment node */

import { NextRequest } from 'next/server';
import { rmdirSync, unlinkSync, writeFileSync } from 'node:fs';
import path from 'node:path';

import { getAuthInfoFromCookie } from '@/lib/auth';
import { getAvailableApiSites, getConfig } from '@/lib/config';
import { db } from '@/lib/db';
import { heroDir, readHero } from '@/lib/home-hero';
import { publicWorkId } from '@/lib/public-work';

import { GET as accountFeed } from '@/app/api/home-hero/account/route';
import { GET as publicFeed } from '@/app/api/home-hero/route';

jest.mock('next/server', () => {
  const { runInThisContext } = jest.requireActual('node:vm');
  Object.assign(
    globalThis,
    runInThisContext(
      '({ AbortController, AbortSignal, fetch, Headers, Request, Response })'
    )
  );
  return jest.requireActual('next/server');
});
jest.mock('@/lib/auth', () => ({ getAuthInfoFromCookie: jest.fn() }));
jest.mock('@/lib/db', () => ({ db: { getUserInfoV2: jest.fn() } }));
jest.mock('@/lib/config', () => ({
  getAvailableApiSites: jest.fn(),
  getConfig: jest.fn(),
}));
jest.mock('@/lib/home-hero', () => {
  const { mkdtempSync } = jest.requireActual('node:fs');
  const { tmpdir } = jest.requireActual('node:os');
  const { join } = jest.requireActual('node:path');
  return {
    ...jest.requireActual('@/lib/home-hero'),
    heroDir: mkdtempSync(join(tmpdir(), 'moontv-account-hero-')),
    local: () => false,
    readHero: jest.fn(),
  };
});

const privateSource = {
  key: 'account-only',
  name: 'Account source',
  api: 'https://cms.example/api',
};
const source = {
  key: 'published',
  name: 'Published source',
  api: 'https://cms.example/public',
};
const legacyPath = path.join(heroDir, 'account-chart.json');
const chartPath = path.join(heroDir, 'chart.json');
const imagePath = '/api/home-hero/image/' + 'a'.repeat(64);
const base = 'http://127.0.0.1:3000';

function item(title: string, id: string, overrides = {}) {
  return {
    title,
    id,
    year: '2026',
    enabled: true,
    source: privateSource.key,
    cover_url: 'https://covers.example/cover.webp',
    ...overrides,
  };
}

function request(privateFeed: boolean, username = '', format = '') {
  return new NextRequest(
    base + '/api/home-hero' + (privateFeed ? '/account' : '') + format,
    {
      headers: username ? { 'x-fixture-account': username } : {},
    }
  );
}

function writeLegacy(preview: unknown[]) {
  writeFileSync(
    legacyPath,
    JSON.stringify([{ day: '2026-12-10', ranks: [], preview }])
  );
}

beforeEach(() => {
  jest.mocked(getAuthInfoFromCookie).mockImplementation((req) => {
    const username = req.headers.get('x-fixture-account');
    return username
      ? ({ username } as ReturnType<typeof getAuthInfoFromCookie>)
      : null;
  });
  jest
    .mocked(db.getUserInfoV2)
    .mockImplementation(async (username) =>
      username === 'missing'
        ? null
        : { role: 'user', banned: username === 'banned', created_at: 0 }
    );
  jest
    .mocked(getAvailableApiSites)
    .mockImplementation(async (username) =>
      username === 'reader' ? [source, privateSource] : [source]
    );
  jest.mocked(getConfig).mockResolvedValue({
    SiteConfig: { DisableYellowFilter: false },
  } as Awaited<ReturnType<typeof getConfig>>);
  jest
    .mocked(readHero)
    .mockResolvedValue({ items: [], autoFill: false, autoPublish: true });
});

afterEach(() => {
  for (const file of [legacyPath, chartPath]) {
    try {
      unlinkSync(file);
    } catch (error) {
      if ((error as NodeJS.ErrnoException).code !== 'ENOENT') throw error;
    }
  }
  jest.clearAllMocks();
});

afterAll(() => rmdirSync(heroDir));

it('restores six legacy recommendations only to an authorized account', async () => {
  const fixtures = Array.from({ length: 6 }, (_, index) => ({
    category: 'Drama',
    item: item('Legacy ' + index, String(index + 1), {
      cover_url:
        index === 0
          ? imagePath
          : index === 1
          ? 'https://covers.example/token.webp?secret=fixture'
          : 'https://covers.example/cover.webp',
      vod_play_url: 'https://playback.invalid/private',
      api: 'https://cms.example/login',
    }),
  }));
  writeLegacy([
    { item: item('Disabled', '99', { enabled: false }) },
    { item: item('Removed source', '98', { source: 'revoked' }) },
    { category: '伦理片', item: item('Restricted', '97') },
    { item: item('Bad identifier', '../../') },
    { item: item('Pinned out', '96') },
    ...fixtures,
    { item: item('Legacy 1', '90') },
  ]);
  jest.mocked(readHero).mockResolvedValue({
    items: [
      {
        ...item('Pinned out', '96', { enabled: false }),
        badge: '',
        subtitle: '',
      },
    ],
    autoFill: false,
    autoPublish: true,
  });
  const accountRequest = request(true, 'reader', '?format=items');
  const response = await accountFeed(accountRequest);
  expect(response.headers.get('cache-control')).toBe('private, no-store');
  const { items } = await response.json();
  expect(items.map((row: { title: string }) => row.title)).toEqual(
    fixtures.map((row) => row.item.title)
  );
  expect(items[0]).toMatchObject({
    source: privateSource.key,
    id: '1',
    work_id: publicWorkId('Legacy 0', '2026'),
    cover_url: new URL(imagePath, accountRequest.nextUrl.origin).href,
  });
  expect(items[1].cover_url).toBe('');
  expect(items[2].cover_url).toBe('https://covers.example/cover.webp');
  expect(items[0]).not.toHaveProperty('vod_play_url');
  expect(items[0]).not.toHaveProperty('api');
  expect(getAvailableApiSites).toHaveBeenCalledWith('reader');
  expect(await (await accountFeed(request(true, 'limited'))).json()).toEqual(
    []
  );
  expect(await (await publicFeed(request(false))).json()).toEqual([]);
});

it.each(['', 'banned', 'missing'])(
  'does not expose legacy items to an unauthorized account (%s)',
  async (username) => {
    writeLegacy([{ item: item('Legacy private', '1') }]);
    const response = await accountFeed(request(true, username));
    expect(response.status).toBe(401);
    expect(response.headers.get('cache-control')).toBe('private, no-store');
    expect(getAvailableApiSites).not.toHaveBeenCalled();
    expect(readHero).not.toHaveBeenCalled();
  }
);

it('keeps the current chart authoritative, including an intentionally empty chart', async () => {
  writeLegacy([{ item: item('Legacy private', '1') }]);
  const current = item('Current item', '2', { source: '' });
  writeFileSync(chartPath, JSON.stringify({ published: [current] }));
  const account = await (await accountFeed(request(true, 'reader'))).json();
  const guest = await (await publicFeed(request(false))).json();
  expect(account).toEqual(guest);
  expect(account.map((row: { title: string }) => row.title)).toEqual([
    'Current item',
  ]);
  expect(getAvailableApiSites).not.toHaveBeenCalledWith('reader');
  writeFileSync(chartPath, JSON.stringify({ published: [] }));
  expect(await (await accountFeed(request(true, 'reader'))).json()).toEqual([]);
});

it.each(['{broken', '{}', '[null, {"preview":[null,{"item":9}]}]'])(
  'treats malformed legacy content as unavailable',
  async (stored) => {
    writeFileSync(legacyPath, stored);
    expect(await (await accountFeed(request(true, 'reader'))).json()).toEqual(
      []
    );
    expect(await (await publicFeed(request(false))).json()).toEqual([]);
  }
);
