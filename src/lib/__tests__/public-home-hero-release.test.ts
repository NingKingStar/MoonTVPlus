/** @jest-environment node */

import { readFile, rm, writeFile } from 'node:fs/promises';
import path from 'node:path';
import { NextRequest } from 'next/server';

import { GET as accountFeed } from '@/app/api/home-hero/account/route';
import { GET as resolvePlay } from '@/app/api/home-hero/play/route';
import { GET as publicFeed } from '@/app/api/home-hero/route';
import { getAuthInfoFromCookie } from '@/lib/auth';
import { ApiSite, getAvailableApiSites, getConfig } from '@/lib/config';
import { db } from '@/lib/db';
import { fetchDoubanData } from '@/lib/douban';
import { heroDir, readHero } from '@/lib/home-hero';
import { refreshHeroChart } from '@/lib/home-hero-ranking';
import { publicWorkId } from '@/lib/public-work';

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
  API_CONFIG: { search: { headers: {} } },
}));
jest.mock('@/lib/douban', () => ({
  doubanRecommendationUrl: (kind: string, params: URLSearchParams) =>
    'https://ranks.invalid/' + kind + '?' + params,
  fetchDoubanData: jest.fn(),
}));
jest.mock('@/lib/home-hero', () => {
  const { mkdtempSync } = jest.requireActual('node:fs');
  const { tmpdir } = jest.requireActual('node:os');
  const { join } = jest.requireActual('node:path');
  return {
    ...jest.requireActual('@/lib/home-hero'),
    heroDir: mkdtempSync(join(tmpdir(), 'moontv-public-hero-')),
    local: () => false,
    readHero: jest.fn(),
  };
});

const year = String(new Date().getUTCFullYear());
const chart = path.join(heroDir, 'chart.json');
const legacy = path.join(heroDir, 'account-chart.json');
const base = 'https://next.fixture.invalid';
const originalFetch = global.fetch;
const movie = ['Movie One', 'Movie Two', 'Movie Three'];
const tv = [
  'Series One',
  'Series Two',
  'Anime One',
  'Anime Two',
  'Series Three',
];
const publishedSite = {
  key: 'approved',
  name: 'Approved',
  api: 'https://cms.invalid/public',
};
const privateSite = {
  key: 'private',
  name: 'Private',
  api: 'https://cms.invalid/private',
};
const rows = [...movie, ...tv].map((title, index) => ({
  vod_id: String(index + 1),
  vod_name: title,
  vod_year: year,
  type_name: title.startsWith('Anime')
    ? 'anime'
    : title.startsWith('Movie')
    ? 'movie'
    : 'series',
  vod_pic: 'https://covers.invalid/' + (index + 1) + '.webp',
  vod_content: 'never expose input CMS fields',
  vod_play_url: 'Demo$https://media.invalid/fixture.m3u8',
}));

function request(path: string, user = '') {
  return new NextRequest(base + path, {
    headers: user ? { 'x-fixture-user': user } : {},
  });
}

function play(title: string, user = '') {
  const query = new URLSearchParams({
    title,
    year,
    work_id: publicWorkId(title, year),
  });
  return resolvePlay(request('/api/home-hero/play?' + query, user));
}

function response(data: unknown) {
  return new Response(JSON.stringify(data), {
    headers: { 'content-type': 'application/json' },
  });
}

beforeEach(async () => {
  await rm(chart, { force: true });
  await rm(legacy, { force: true });
  process.env.DESKTOP_GUEST_SOURCE_KEYS = publishedSite.key;
  process.env.HOME_HERO_CC0_CATALOG = '0';
  jest.mocked(getAuthInfoFromCookie).mockImplementation((req) => {
    const username = req.headers.get('x-fixture-user');
    return username
      ? ({ username } as ReturnType<typeof getAuthInfoFromCookie>)
      : null;
  });
  jest.mocked(db.getUserInfoV2).mockImplementation(
    async (username) =>
      ({
        username,
        created_at: 1,
        banned: username === 'banned',
        role: 'user',
      } as Awaited<ReturnType<typeof db.getUserInfoV2>>)
  );
  jest
    .mocked(getAvailableApiSites)
    .mockImplementation(async (username) =>
      username === 'restricted' ? [privateSite] : [publishedSite, privateSite]
    );
  jest.mocked(getConfig).mockResolvedValue({
    SiteConfig: { DisableYellowFilter: false },
  } as Awaited<ReturnType<typeof getConfig>>);
  jest
    .mocked(readHero)
    .mockResolvedValue({ items: [], autoFill: true, autoPublish: true });
  jest.mocked(fetchDoubanData).mockImplementation(async (href: string) => {
    const url = new URL(href);
    const rank = (titles: string[]) =>
      titles.map((title) => ({
        id: String(rows.findIndex((row) => row.vod_name === title) + 1),
        title,
        year,
        rate: '8.8',
      }));
    if (url.pathname === '/j/search_subjects') {
      return {
        subjects: rank(url.searchParams.get('type') === 'movie' ? movie : tv),
      };
    }
    return {
      items:
        url.pathname === '/tv' && url.searchParams.get('tags')
          ? rank(tv.filter((title) => title.startsWith('Anime'))).map(
              (row) => ({ ...row, type: 'tv', rating: { value: 8.8 } })
            )
          : [],
    };
  });
  global.fetch = jest.fn(async (input) => {
    const url = new URL(String(input));
    if (url.hostname !== 'cms.invalid' || url.pathname !== '/public')
      return response({ list: [] });
    const title = url.searchParams.get('wd');
    const ids = url.searchParams.get('ids')?.split(',');
    const list = ids
      ? rows.filter((row) => ids.includes(row.vod_id))
      : title
      ? rows
          .filter((row) => row.vod_name === title)
          .map((row) => ({ ...row, vod_play_url: '' }))
      : rows;
    return response({ list });
  });
});

afterAll(async () => {
  global.fetch = originalFetch;
  for (const file of [chart, legacy]) await rm(file, { force: true });
  const { rmdir } = await import('node:fs/promises');
  await rmdir(heroDir);
  delete process.env.DESKTOP_GUEST_SOURCE_KEYS;
  delete process.env.HOME_HERO_CC0_CATALOG;
});

it('publishes six balanced shared public works in order and preserves account-only data', async () => {
  const accountHistory = JSON.stringify([
    {
      preview: [
        {
          item: {
            ...rows[0],
            title: 'Historical private title',
            id: '99',
            year,
            source: privateSite.key,
            cover_url: 'https://covers.invalid/private.webp',
            enabled: true,
          },
        },
      ],
    },
  ]);
  await writeFile(legacy, accountHistory);
  expect(await (await publicFeed(request('/api/home-hero'))).json()).toEqual(
    []
  );
  expect(
    await (
      await accountFeed(request('/api/home-hero/account', 'allowed'))
    ).json()
  ).toMatchObject([{ title: 'Historical private title' }]);

  await refreshHeroChart();
  const snapshot = await readFile(chart, 'utf8');
  const publicResponse = await publicFeed(request('/api/home-hero'));
  const items = await publicResponse.json();
  expect(items).toHaveLength(6);
  expect(new Set(items.map((item: { title: string }) => item.title)).size).toBe(
    6
  );
  for (const kind of ['movie', 'tv', 'anime']) {
    expect(
      items.filter((item: { kind: string }) => item.kind === kind)
    ).toHaveLength(2);
  }
  expect(publicResponse.headers.get('cache-control')).toContain(
    'must-revalidate'
  );
  for (const item of items) {
    expect(item).toMatchObject({
      id: publicWorkId(item.title, year),
      work_id: publicWorkId(item.title, year),
      source: '',
      year,
      image_fit: 'poster',
      cover_url: expect.stringMatching(
        /^https:\/\/covers\.invalid\/\d+\.webp$/
      ),
    });
    expect(Object.keys(item).sort()).toEqual([
      'badge',
      'cover_url',
      'enabled',
      'id',
      'image_fit',
      'kind',
      'source',
      'subtitle',
      'title',
      'work_id',
      'year',
    ]);
  }
  for (const user of ['allowed', 'restricted']) {
    const result = await accountFeed(
      request('/api/home-hero/account?format=items', user)
    );
    expect(result.headers.get('cache-control')).toBe('private, no-store');
    expect(await result.json()).toEqual({ items });
  }
  expect((await accountFeed(request('/api/home-hero/account'))).status).toBe(
    401
  );
  expect(await readFile(legacy, 'utf8')).toBe(accountHistory);
  await refreshHeroChart();
  expect(await readFile(chart, 'utf8')).toBe(snapshot);

  const agedSnapshot = JSON.stringify({
    ...JSON.parse(snapshot),
    day: '2000-01-01',
  });
  await writeFile(chart, agedSnapshot);
  jest
    .mocked(fetchDoubanData)
    .mockRejectedValue(new Error('fixture upstream down'));
  await expect(refreshHeroChart()).rejects.toThrow('fixture upstream down');
  expect(await readFile(chart, 'utf8')).toBe(agedSnapshot);
});

it('leaves the initially empty feed empty when no approved CMS work matches', async () => {
  global.fetch = jest.fn(async () => response({ list: [] }));
  await refreshHeroChart();
  await expect(readFile(chart)).rejects.toMatchObject({ code: 'ENOENT' });
  expect(
    await (await publicFeed(request('/api/home-hero?format=items'))).json()
  ).toEqual({ items: [] });
});

it('denies guests and banned accounts, resolves only entitled sources, and exposes no media URLs', async () => {
  expect((await play('Movie One')).status).toBe(401);
  expect((await play('Movie One', 'banned')).status).toBe(401);
  expect(global.fetch).not.toHaveBeenCalled();
  expect((await play('Movie One', 'restricted')).status).toBe(403);
  const result = await play('Movie One', 'allowed');
  expect(result.status).toBe(200);
  expect(result.headers.get('cache-control')).toBe('private, no-store');
  expect(await result.json()).toEqual({
    options: [{ source: 'approved', id: '1', title: 'Movie One', year }],
  });
  expect((await play('Unknown title', 'allowed')).status).toBe(403);
  expect(
    (
      await resolvePlay(
        request('/api/home-hero/play?title=Movie+One&work_id=bad', 'allowed')
      )
    ).status
  ).toBe(400);
  const underlying = rows[0];
  global.fetch = jest.fn(async () =>
    response({ list: [{ ...underlying, type_name: '伦理片' }] })
  );
  expect((await play('Movie One', 'allowed')).status).toBe(403);
});

it('bounds upstream concurrency and deadline, including slow bodies', async () => {
  const sites: ApiSite[] = Array.from({ length: 40 }, (_, index) => ({
    key: 'slow-' + index,
    name: 'Slow',
    api: 'https://slow.invalid/' + index,
  }));
  jest.mocked(getAvailableApiSites).mockResolvedValue(sites);
  let active = 0;
  let peak = 0;
  let count = 0;
  global.fetch = jest.fn(async (_, init) => {
    count++;
    peak = Math.max(peak, ++active);
    const signal = init?.signal;
    return {
      ok: true,
      text: () =>
        new Promise<string>((_, reject) => {
          signal?.addEventListener(
            'abort',
            () => {
              active--;
              reject(new Error('fixture body aborted'));
            },
            { once: true }
          );
        }),
    } as Response;
  });
  const started = Date.now();
  expect((await play('Movie One', 'allowed')).status).toBe(403);
  const elapsed = Date.now() - started;
  expect({ active, peak }).toEqual({ active: 0, peak: 8 });
  expect(count).toBeLessThan(40);
  expect(elapsed).toBeLessThan(14500);
  console.info(
    'Slow-body fixture: elapsed=%d ms, upstreams=%d, peak=%d',
    elapsed,
    count,
    peak
  );
}, 16000);
