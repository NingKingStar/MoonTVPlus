import assert from 'node:assert/strict';
import { createServer } from 'node:http';
import { setTimeout as delay } from 'node:timers/promises';

const sourceKeys = Array.from({ length: 25 }, (_, index) => 'fixture-' + (index + 1));
const base = 'http://app:3000';
const syntheticWebP = Buffer.from(
  'UklGRjQAAABXRUJQVlA4ICgAAACQAQCdASoEAAQAAUAmJZgCdLoAA5gA/vIiX7U2Kqed3/gN18Wy+AAA',
  'base64'
);

function serveFixtures() {
  createServer((request, response) => {
    const url = new URL(request.url, 'http://fixtures:4100');
    const key = url.pathname.slice(5);
    if (!url.pathname.startsWith('/cms/') || !sourceKeys.includes(key)) {
      response.writeHead(404).end();
      return;
    }
    const media = {
      vod_id: 1,
      vod_name: key === 'fixture-25' ? 'Last Source Fixture' : 'Candidate Fixture',
      vod_year: '2026',
      type_name: 'Drama',
      type_id: 1,
      vod_remarks: 'Private fixture remark',
      vod_play_url: 'Episode 1$https://media.invalid/fixture.m3u8',
    };
    const list = [
      media,
      { ...media, vod_id: 2, vod_name: 'Restricted Fixture', type_name: '\u4f26\u7406\u7247', type_id: 2 },
      { ...media, vod_id: 3, vod_name: 'Uncategorized Fixture', type_name: '', type_id: 3 },
    ].filter((row) =>
      (!url.searchParams.has('ids') || String(row.vod_id) === url.searchParams.get('ids')) &&
      (!url.searchParams.has('wd') || row.vod_name.includes(url.searchParams.get('wd')))
    );
    response.writeHead(200, { 'Content-Type': 'application/json' }).end(JSON.stringify({
      list,
      class: [{ type_id: 1, type_name: 'Drama' }, { type_id: 2, type_name: '\u4f26\u7406\u7247' }],
      pagecount: 1,
      total: list.length,
    }));
  }).listen(4100, '0.0.0.0');
}

function request(path, options) {
  return fetch(base + path, { redirect: 'manual', signal: AbortSignal.timeout(20000), ...options });
}

async function waitForApp() {
  for (let attempt = 0; attempt < 60; attempt++) {
    try {
      const result = await request('/api/server-config', { signal: AbortSignal.timeout(1500) });
      if (result.ok) return await result.json();
    } catch {
      // The loaded container may still be starting.
    }
    await delay(1000);
  }
  throw new Error('Candidate server did not become ready');
}

async function check() {
  assert.equal((await waitForApp()).StorageType, 'redis');
  const loginPage = await request('/login');
  assert.equal(loginPage.status, 200);
  await loginPage.body.cancel();

  const guest = '/api/guest-catalog?';
  const sources = await request(guest + 'op=sources');
  assert.equal(sources.status, 200);
  assert.deepEqual((await sources.json()).sources.map(({ key }) => key).sort(), [...sourceKeys].sort());
  const search = await request(guest + 'op=search&q=Last%20Source%20Fixture');
  assert.equal(search.status, 200);
  const { results } = await search.json();
  assert.equal(results.length, 1);
  assert.equal(results[0].source, 'fixture-25');
  assert.match(results[0].work_id, /^[a-f0-9]{64}$/);
  assert.equal(Object.hasOwn(results[0], 'vod_remarks'), false);
  assert.equal(JSON.stringify(results).includes('media.invalid'), false);
  for (const id of [2, 3]) {
    assert.equal((await request(guest + 'op=detail&source=fixture-25&id=' + id)).status, 404);
  }
  for (const path of ['/api/favorites', '/api/playrecords', '/api/home-hero/account', '/api/image-proxy', '/api/proxy-m3u8', '/api/cms-proxy']) {
    assert.equal((await request(path)).status, 401, 'Anonymous access to ' + path);
  }
  console.log('Guest projection, late source, category filtering and protected endpoints passed');

  const login = await request('/api/login', {
    method: 'POST',
    headers: { 'Content-Type': 'application/json' },
    body: JSON.stringify({ username: process.env.USERNAME, password: process.env.PASSWORD }),
  });
  assert.equal(login.status, 200);
  const cookie = login.headers.getSetCookie().map((value) => value.split(';')[0])
    .find((value) => value.startsWith('auth='));
  assert.ok(cookie, 'Synthetic login cookie missing');
  const jsonHeaders = { Cookie: cookie, 'Content-Type': 'application/json' };
  const favorite = await request('/api/favorites', { headers: { Cookie: cookie } });
  assert.equal(favorite.status, 200);
  const keyword = 'ci-candidate-redis-search';
  const history = await request('/api/searchhistory', {
    method: 'POST', headers: jsonHeaders, body: JSON.stringify({ keyword }),
  });
  assert.equal(history.status, 200);
  const persisted = await request('/api/searchhistory', { headers: { Cookie: cookie } });
  assert.ok((await persisted.json()).includes(keyword), 'Synthetic search history missing');
  const socket = await request('/socket.io/?EIO=4&transport=polling');
  assert.equal(socket.status, 200);
  assert.match(await socket.text(), /^0\{.*"sid"/);
  console.log('Synthetic login, search history and Socket.IO passed');

  const upload = await request('/api/admin/home-hero/upload', {
    method: 'POST',
    headers: { Cookie: cookie, 'Content-Type': 'image/webp', 'Content-Length': String(syntheticWebP.length) },
    body: syntheticWebP,
  });
  assert.equal(upload.status, 200, 'Synthetic recommendation image upload');
  const { url } = await upload.json();
  assert.match(url, /^\/api\/home-hero\/image\/[a-f0-9]{64}$/);
  const settings = await request('/api/admin/home-hero', { headers: { Cookie: cookie } });
  assert.equal(settings.status, 200);
  const { revision } = await settings.json();
  const title = 'Synthetic Linux candidate recommendation';
  const save = await request('/api/admin/home-hero', {
    method: 'POST', headers: jsonHeaders,
    body: JSON.stringify({ items: [{ title, enabled: true, cover_url: url }], autoFill: false, revision }),
  });
  assert.equal(save.status, 200);
  const publicFeed = await request('/api/home-hero');
  assert.equal(publicFeed.status, 200);
  assert.deepEqual((await publicFeed.json()).map((item) => [item.title, new URL(item.cover_url).pathname]), [[title, url]]);
  const cover = await request(url);
  assert.equal(cover.status, 200);
  assert.equal(cover.headers.get('content-type'), 'image/webp');
  assert.equal(Buffer.from(await cover.arrayBuffer()).toString('ascii', 8, 12), 'WEBP');
  console.log('Published synthetic recommendations and content-addressed cover passed');
}

switch (process.argv[2]) {
  case 'fixtures':
    serveFixtures();
    break;
  case 'config':
    console.log(JSON.stringify({
      keys: sourceKeys.join(','),
      config: { api_site: Object.fromEntries(sourceKeys.map((key) => [
        key, { api: 'http://fixtures:4100/cms/' + key, name: key },
      ])) },
    }));
    break;
  case 'probe':
    await check();
    break;
  default:
    throw new Error('Expected fixtures, config or probe');
}
