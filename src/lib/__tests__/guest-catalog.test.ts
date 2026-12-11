/** @jest-environment node */

import { NextRequest } from 'next/server';
import { rmdirSync, unlinkSync, writeFileSync } from 'node:fs';
import path from 'node:path';

import { getAvailableApiSites, getConfig } from '@/lib/config';
import { heroDir } from '@/lib/home-hero';
import { publicWorkId } from '@/lib/public-work';

import { GET } from '@/app/api/guest-catalog/route';
import { GET as getHeroImage } from '@/app/api/home-hero/image/[id]/route';
import { middleware } from '@/middleware';

jest.mock('next/server', () => {
  // Jest 27's Node sandbox does not expose Node's fetch API to Next.
  const { runInThisContext } = jest.requireActual('node:vm');
  Object.assign(
    globalThis,
    runInThisContext('({ AbortController, AbortSignal, fetch, Headers, Request, Response })')
  );
  return jest.requireActual('next/server');
});
jest.mock('@/lib/config', () => ({
  API_CONFIG: { search: { headers: {} } },
  getAvailableApiSites: jest.fn(),
  getConfig: jest.fn(),
}));
jest.mock('@/lib/home-hero', () => {
  const { mkdtempSync } = jest.requireActual('node:fs');
  const { tmpdir } = jest.requireActual('node:os');
  const { join } = jest.requireActual('node:path');
  return { heroDir: mkdtempSync(join(tmpdir(), 'moontv-guest-cover-')) };
});
jest.mock('@/lib/cc0-catalog', () => ({ cc0CatalogEnabled: () => false }));

const base = 'http://127.0.0.1:3000';
const sources = Array.from({ length: 25 }, (_, index) => ({
  key: `source-${index + 1}`,
  name: `Source ${index + 1}`,
  api: `http://127.0.0.1:4000/source-${index + 1}`,
}));
const previousEnv = process.env;
const publicFilm = {
  vod_id: '1',
  vod_name: 'Late Fixture',
  vod_year: '2026',
  type_name: 'Drama',
  vod_pic: 'https://images.example/late.webp',
  vod_remarks: 'private upstream status',
  vod_play_url: 'Episode 1$https://media.example/test.m3u8',
};

function catalog(query: string) {
  return GET(new NextRequest(base + '/api/guest-catalog?' + query));
}

function configureFilter(disabled: boolean) {
  const config = {
    SiteConfig: { DisableYellowFilter: disabled },
  } as Awaited<ReturnType<typeof getConfig>>;
  jest.mocked(getConfig).mockResolvedValue(config);
}

function upstreamResponse(list: object[], categories: object[] = []) {
  return new Response(
    JSON.stringify({ list, class: categories, pagecount: 1, total: list.length }),
    { headers: { 'Content-Type': 'application/json' } }
  );
}

beforeEach(() => {
  process.env = {
    ...previousEnv,
    PASSWORD: 'fixture-only',
    DESKTOP_GUEST_SOURCE_KEYS: [...sources.map((source) => source.key), 'disabled'].join(','),
  };
  jest.mocked(getAvailableApiSites).mockResolvedValue([
    ...sources,
    { key: 'not-public', name: 'Private source', api: 'http://127.0.0.1:4000/private' },
  ]);
  configureFilter(false);
});

afterEach(() => {
  process.env = previousEnv;
  jest.restoreAllMocks();
});

afterAll(() => rmdirSync(heroDir));

it('searches all enabled guest sources with bounded concurrency and retains work IDs', async () => {
  let inFlight = 0;
  let peak = 0;
  const fetchMock = jest.spyOn(global, 'fetch').mockImplementation(async (input) => {
    const url = new URL(String(input));
    peak = Math.max(peak, ++inFlight);
    await new Promise<void>((resolve) => setImmediate(resolve));
    inFlight--;
    if (url.pathname === '/source-1') throw new Error('Offline source');
    return upstreamResponse(
      ['/source-14', '/source-25'].includes(url.pathname) ? [publicFilm] : []
    );
  });
  const result = await catalog('op=search&q=Late%20Fixture');
  const { results } = await result.json();
  expect(result.status).toBe(200);
  expect(fetchMock.mock.calls.map(([url]) => new URL(String(url)).pathname)).toEqual(
    sources.map((source) => '/' + source.key)
  );
  expect(peak).toBe(8);
  expect(results).toMatchObject([
    { source: 'source-14', work_id: publicWorkId(publicFilm.vod_name, '2026') },
    { source: 'source-25', work_id: publicWorkId(publicFilm.vod_name, '2026') },
  ]);
  expect(results[0]).not.toHaveProperty('vod_remarks');
  expect(JSON.stringify(results)).not.toContain('media.example');

  fetchMock.mockClear();
  const scoped = await catalog('op=search&source=source-25&q=Late%20Fixture');
  expect(scoped.status).toBe(200);
  expect(fetchMock).toHaveBeenCalledTimes(1);
  expect(new URL(String(fetchMock.mock.calls[0][0])).pathname).toBe('/source-25');
  await expect(catalog('op=search&source=not-public&q=Late%20Fixture')).resolves.toMatchObject({ status: 404 });
});

it('stops starting upstream requests at the shared search deadline and returns completed results', async () => {
  const deadline = new AbortController();
  const timeout = AbortSignal.timeout.bind(AbortSignal);
  const timeoutMock = jest.spyOn(AbortSignal, 'timeout').mockImplementation((ms) =>
    ms === 12000 ? deadline.signal : timeout(ms)
  );
  let reachedFirstWave!: () => void;
  const firstWave = new Promise<void>((resolve) => { reachedFirstWave = resolve; });
  const fetchMock = jest.spyOn(global, 'fetch').mockImplementation((input, init) => {
    if (new URL(String(input)).pathname === '/source-1') {
      return Promise.resolve(upstreamResponse([publicFilm]));
    }
    if (fetchMock.mock.calls.length === 9) reachedFirstWave();
    return new Promise<Response>((_resolve, reject) => {
      init?.signal?.addEventListener('abort', () => reject(init.signal?.reason), { once: true });
    });
  });
  const result = catalog('op=search&q=Late%20Fixture');
  await firstWave;
  deadline.abort();
  const limited = await result;
  expect(limited.status).toBe(200);
  expect((await limited.json()).results).toHaveLength(1);
  expect(fetchMock).toHaveBeenCalledTimes(9);
  expect(timeoutMock).toHaveBeenCalledWith(12000);
  expect(timeoutMock).toHaveBeenCalledWith(3000);
});

it('applies the same category rules to categories, videos, detail and work lookup', async () => {
  const hiddenFilm = { ...publicFilm, vod_id: '2', vod_name: 'Hidden Fixture', type_name: '伦理片' };
  const uncategorized = { ...publicFilm, vod_id: '3', vod_name: 'Uncategorized Fixture', type_name: '' };
  const categories = [
    { type_id: '1', type_name: 'Drama' },
    { type_id: '2', type_name: '伦理片' },
    { type_id: '3', type_name: '' },
  ];
  jest.spyOn(global, 'fetch').mockImplementation(async () =>
    upstreamResponse([publicFilm, hiddenFilm, uncategorized], categories)
  );
  const list = await catalog('op=categories&source=source-25');
  expect((await list.json()).categories.map((row: { id: string }) => row.id)).toEqual(['1']);
  const videos = await catalog('op=videos&source=source-25&categoryId=1');
  expect((await videos.json()).results.map((row: { id: string }) => row.id)).toEqual(['1']);
  await expect(catalog('op=detail&source=source-25&id=2')).resolves.toMatchObject({ status: 404 });
  await expect(catalog('op=detail&source=source-25&id=3')).resolves.toMatchObject({ status: 404 });
  const workId = publicWorkId(publicFilm.vod_name, '2026');
  const details = await catalog(`op=work&source=source-25&q=Late%20Fixture&year=2026&work_id=${workId}`);
  const work = await details.json();
  expect(work).toMatchObject({ work_id: workId, title: publicFilm.vod_name });
  expect(work).not.toHaveProperty('vod_remarks');
  configureFilter(true);
  await expect(catalog('op=detail&source=source-25&id=2')).resolves.toMatchObject({ status: 200 });
});

it('serves the public content-hash cover without opening the generic image proxy or playback', async () => {
  const id = 'a'.repeat(64);
  const image = new NextRequest(base + '/api/home-hero/image/' + id);
  expect((await middleware(image)).headers.get('x-middleware-next')).toBe('1');
  const fixturePath = path.join(heroDir, id);
  writeFileSync(fixturePath, 'RIFF fixture');
  try {
    const cover = await getHeroImage(image, { params: { id } });
    expect(cover.status).toBe(200);
    expect(cover.headers.get('content-type')).toBe('image/webp');
    expect(await cover.text()).toBe('RIFF fixture');
  } finally {
    unlinkSync(fixturePath);
  }
  for (const pathname of [
    '/api/image-proxy?url=https://images.example/late.webp',
    '/api/playrecords',
  ]) {
    expect((await middleware(new NextRequest(base + pathname))).status).toBe(401);
  }
});
