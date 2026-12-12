/* eslint-disable no-console, @typescript-eslint/no-var-requires */
'use strict';

// Run from a clean checkout. Only upstream inputs are simulated. The server
// child runs Next's real Redis, admin, cron, shared feed and playback routes.
const assert = require('node:assert/strict');
const { spawn } = require('node:child_process');
const { createHash, randomBytes } = require('node:crypto');
const fs = require('node:fs');
const http = require('node:http');
const net = require('node:net');
const path = require('node:path');
const { setTimeout: delay } = require('node:timers/promises');
const sharp = require('sharp');

const host = '127.0.0.1';
const base = 'http://127.0.0.1:18474';
const hash = (bytes) => createHash('sha256').update(bytes).digest('hex');
const works = ['Movie A', 'Movie B', 'Series A', 'Series B', 'Anime A', 'Anime B'].map((title, i) => ({
  title,
  id: String(i + 1),
  year: '2026',
  rate: '8.8',
  type: i < 2 ? 'movie' : 'tv',
}));

function startNext() {
  const mockAddress = [93, 184, 216, 34].join('.');
  const upstream = process.env.FIXTURE_ORIGIN;
  assert.match(upstream, /^http:\/\/127\.0\.0\.1:\d+$/);
  // This child never connects to external hosts. Map the two chart APIs and
  // the pinned TLS transport to the loopback input server only in this test.
  const connect = net.Socket.prototype.connect;
  net.Socket.prototype.connect = function (...args) {
    const opts = Array.isArray(args[0]) ? args[0][0] : args[0];
    if (opts.port && opts.host !== host) throw Error('Non-loopback socket');
    return connect.apply(this, args);
  };
  const fetchLocal = global.fetch;
  global.fetch = (input, init) => {
    const url = new URL(input.url || input);
    if (['movie.douban.com', 'm.douban.com'].includes(url.hostname))
      return fetchLocal(upstream + url.pathname + url.search, init);
    assert.equal(url.hostname, host);
    return fetchLocal(input, init);
  };
  require('node:dns/promises').Resolver.prototype.resolve4 = async (name) => {
    assert.ok(name.endsWith('.invalid'));
    return [mockAddress];
  };
  const https = require('node:https');
  https.get = (options, receive) => {
    assert.equal(options.hostname, mockAddress);
    assert.equal(options.headers.Host, options.servername);
    assert.equal(options.rejectUnauthorized, true);
    return http.get(
      upstream + '/art/' + options.servername + options.path,
      { signal: options.signal },
      receive
    );
  };
  return require('next/dist/server/lib/start-server').startServer({
    dir: process.cwd(),
    isDev: true,
    hostname: host,
    port: 18474,
    allowRetry: false,
  });
}

function listen(server, port = 0) {
  return new Promise((resolve, reject) => {
    server.once('error', reject);
    server.listen(port, host, () => resolve(server.address().port));
  });
}

async function freePort(port) {
  const probe = net.createServer();
  const number = await listen(probe, port);
  await new Promise((resolve) => probe.close(resolve));
  return number;
}

async function run() {
  const [, , redis, media, mode] = process.argv;
  assert.ok(
    redis && media,
    'node scripts/check-home-hero.cjs <redis-server> <synthetic HLS directory> [--serve]'
  );
  assert.ok(fs.existsSync(path.join(media, 'index.m3u8')));
  assert.equal(process.cwd(), path.resolve(__dirname, '..'));
  for (const file of ['.env', '.env.local', '.env.development', '.env.development.local'])
    assert.ok(!fs.existsSync(file), 'Use a clean worktree without .env files');
  await freePort(18474);
  const redisPort = await freePort();
  const work = fs.mkdtempSync(path.resolve('node_modules/hero-check-'));
  const hero = path.join(work, 'hero');
  const children = [];
  const username = 'fixture_owner';
  const password = randomBytes(18).toString('hex');
  const redisPass = randomBytes(20).toString('hex');
  const cron = randomBytes(20).toString('hex');
  const env = {};
  for (const key of ['PATH', 'SystemRoot', 'ComSpec', 'PATHEXT', 'USERPROFILE', 'APPDATA', 'LOCALAPPDATA'])
    if (process.env[key]) env[key] = process.env[key];
  Object.assign(env, { TEMP: work, TMP: work, TMPDIR: work, NEXT_TELEMETRY_DISABLED: '1' });

  function start(exe, args, options) {
    const child = spawn(exe, args, { windowsHide: true, env, ...options });
    children.push(child);
    child.on('error', (err) => console.error(err.message));
    return child;
  }
  async function ready(child, check) {
    for (let attempt = 0; attempt < 120; attempt++) {
      assert.equal(child.exitCode, null, 'Fixture exited');
      try {
        if (await check()) return;
      } catch {
        /* still starting */
      }
      await delay(250);
    }
    throw Error('Readiness timeout');
  }
  const requests = [];
  let state = 'normal';
  let origin;
  const inputs = http.createServer(async (req, res) => {
    const url = new URL(req.url, origin);
    const route = url.pathname;
    requests.push(route);
    const json = (data) =>
      res.writeHead(200, { 'Content-Type': 'application/json' }).end(JSON.stringify(data));
    if (route === '/j/search_subjects')
      return json({ subjects: works.filter((row) => row.type === url.searchParams.get('type')) });
    if (route.endsWith('/recommend'))
      return json({
        items:
          route.includes('/tv/') && url.searchParams.get('tags')
            ? works.slice(4).map((row) => ({ ...row, rating: { value: 8.8 } }))
            : [],
      });
    if (route.startsWith('/cms/')) {
      const key = route.split('/')[2];
      const ids = url.searchParams.get('ids')?.split(',');
      const title = url.searchParams.get('wd');
      const list = works
        .filter((row) => (!ids || ids.includes(row.id)) && (!title || title === row.title))
        .map(({ id, title, year, type }) => ({
          vod_id: id,
          vod_name: title,
          vod_year: key === 'wrong' ? '2015' : year,
          vod_pic:
            'https://' +
            (key === 'first' ? (id === '2' ? 'bad.invalid' : 'deny.invalid') : key + '.invalid') +
            '/' +
            id,
          type_id: '1',
          type_name: title.startsWith('Anime') ? '动漫' : type,
          vod_content: 'Local test',
          vod_play_url: 'Episode 1$' + origin + '/index.m3u8',
        }));
      return json({ list, total: list.length, pagecount: 1, class: [] });
    }
    if (route.startsWith('/art/')) {
      const [, , domain, id] = route.split('/');
      if (domain === 'deny.invalid') return res.writeHead(418).end();
      if (domain === 'bad.invalid' || state === 'failed' || (state === 'partial' && id !== '1'))
        return res.end('invalid image');
      const image = await sharp({
        create: { width: 90, height: 135, channels: 3, background: { r: Number(id) * 35, g: 95, b: 150 } },
      })
        .png()
        .toBuffer();
      return res.writeHead(200, { 'Content-Type': 'image/png' }).end(image);
    }
    if (/^\/index(?:\.m3u8|\d+\.ts)$/.test(route)) {
      const file = path.join(media, route.slice(1));
      if (fs.existsSync(file))
        return res
          .writeHead(200, {
            'Content-Type': route.endsWith('ts') ? 'video/mp2t' : 'application/vnd.apple.mpegurl',
          })
          .end(fs.readFileSync(file));
    }
    res.writeHead(404).end();
  });
  try {
    origin = 'http://' + host + ':' + (await listen(inputs));
    fs.writeFileSync(
      path.join(work, 'redis.conf'),
      ['bind ' + host, 'port ' + redisPort, 'save ""', 'appendonly no', 'requirepass ' + redisPass, ''].join(
        '\n'
      )
    );
    const db = start(path.resolve(redis), ['redis.conf'], { cwd: work, stdio: 'ignore' });
    await ready(
      db,
      () =>
        new Promise((resolve) => {
          const socket = net.connect(redisPort, host);
          socket.on('connect', () => {
            socket.destroy();
            resolve(true);
          });
          socket.on('error', () => resolve(false));
        })
    );

    const sources = ['disabled', 'private', 'wrong', 'first', 'backup'];
    Object.assign(env, {
      FIXTURE_ORIGIN: origin,
      USERNAME: username,
      PASSWORD: password,
      CRON_PASSWORD: cron,
      NEXT_PUBLIC_STORAGE_TYPE: 'redis',
      REDIS_URL: 'redis://:' + redisPass + '@' + host + ':' + redisPort + '/0',
      CONFIG_SUBSCRIPTION_URL: '',
      TELEGRAM_BOT_ENABLED: 'false',
      WATCH_ROOM_ENABLED: 'false',
      DESKTOP_GUEST_SOURCE_KEYS: 'disabled,wrong,first,backup',
      HOME_HERO_DIR: hero,
      HOME_HERO_PUBLIC_ORIGIN: base,
      HOME_HERO_CC0_CATALOG: '0',
      HOME_HERO_IMAGE_HOSTS:
        'deny.invalid,bad.invalid,backup.invalid,wrong.invalid,disabled.invalid,private.invalid,old.invalid',
      INIT_CONFIG: JSON.stringify({
        api_site: Object.fromEntries(sources.map((key) => [key, { name: key, api: origin + '/cms/' + key }])),
      }),
    });
    const next = start(process.execPath, [__filename, '--next'], { stdio: ['ignore', 'pipe', 'pipe'] });
    for (const stream of [next.stdout, next.stderr])
      stream.on('data', (chunk) =>
        process.stdout.write(
          chunk
            .toString()
            .replaceAll(cron, '[cron]')
            .replaceAll(password, '[local]')
            .replaceAll(redisPass, '[redis]')
        )
      );
    const native = { 'User-Agent': 'MoonTVPlus App/0.8 NSH (Windows)', Accept: 'application/json' };
    const req = async (route, init = {}, expected = 200) => {
      const response = await fetch(base + route, {
        headers: native,
        ...init,
        redirect: 'manual',
        signal: AbortSignal.timeout(60000),
      });
      assert.equal(response.status, expected, route.replace(cron, '[cron]') + ' HTTP ' + response.status);
      return response;
    };
    const feed = '/api/home-hero';
    await ready(next, () => req(feed));
    const headers = { ...native, 'content-type': 'application/json' };
    const post = (route, body) => req(route, { method: 'POST', headers, body: JSON.stringify(body) });
    const login = await post('/api/login', { username, password });
    headers.cookie = login.headers
      .getSetCookie()
      .map((v) => v.split(';')[0])
      .join('; ');
    assert.ok(headers.cookie.includes('auth='));
    await post('/api/admin/source', { action: 'disable', key: 'disabled' });
    const admin = '/api/admin/home-hero';
    const config = await (await req(admin, { headers })).json();
    assert.equal(config.tmdb, false);
    await post(admin, { revision: config.revision, items: [], autoFill: true, autoPublish: true });
    assert.deepEqual(await (await req(feed)).json(), []);
    const refresh = (status = 200) => req('/api/cron/' + cron + '?scope=hero', {}, status);
    requests.length = 0;
    const result = await (await refresh()).json();
    assert.equal(result.candidates, 6);
    assert.equal(requests.filter((p) => p.startsWith('/art/deny.invalid/')).length, 1);
    assert.ok(requests.includes('/art/bad.invalid/2'));
    assert.equal(requests.filter((p) => p.startsWith('/art/backup.invalid/')).length, 6);
    assert.ok(!requests.some((p) => /disabled|private|wrong\.invalid/.test(p)));
    const chart = path.join(hero, 'chart.json');
    const original = fs.readFileSync(chart, 'utf8');
    const snapshot = JSON.parse(original);
    assert.ok(snapshot.published.every((row) => row.source === 'backup'));
    requests.length = 0;
    await refresh();
    const items = await (await req(feed)).json();
    assert.equal(items.length, 6);
    assert.equal(new Set(items.map((row) => row.work_id)).size, 6);
    assert.deepEqual(await (await req(feed + '/account', { headers })).json(), items);
    assert.deepEqual(await (await req(feed, { headers })).json(), items);
    assert.deepEqual(await (await req(feed + '?format=items')).json(), { items });
    for (const kind of ['movie', 'tv', 'anime'])
      assert.equal(items.filter((row) => row.kind === kind).length, 2);
    assert.equal(new Set(items.map((row) => row.cover_url)).size, 6);
    for (const item of items) {
      const url = new URL(item.cover_url);
      assert.equal(url.origin, base);
      assert.match(url.pathname, /^\/api\/home-hero\/image\/[0-9a-f]{64}$/);
      assert.equal(item.id, item.work_id);
      assert.equal(item.source, '');
      assert.equal(item.image_fit, 'poster');
      assert.equal(item.year, '2026');
      const image = await req(url.pathname);
      assert.equal(image.headers.get('content-type'), 'image/webp');
      const bytes = Buffer.from(await image.arrayBuffer());
      assert.ok(url.pathname.endsWith(hash(bytes)));
      const { info, data } = await sharp(bytes).raw().toBuffer({ resolveWithObject: true });
      assert.equal(info.width * 3, info.height * 2);
      const source = works.find((row) => row.title === item.title);
      assert.ok(Math.abs(data[0] - Number(source.id) * 35) < 6);
    }
    assert.deepEqual(requests, []);
    assert.equal(fs.readFileSync(chart, 'utf8'), original);
    console.log(
      'Generated 6 from CMS fallback, 2 per kind. Public/account order, hashes, decoded WebP pixels and no upstream GET traffic passed.'
    );

    for (const item of items) {
      const { title, year, work_id } = item;
      const play = feed + '/play?' + new URLSearchParams({ title, year, work_id });
      await req(play, {}, 401);
      const { options } = await (await req(play, { headers })).json();
      const option = options.find((row) => row.source === 'backup');
      assert.deepEqual(option, {
        source: 'backup',
        id: works.find((row) => row.title === title).id,
        title,
        year,
      });
      const detail = '/api/source-detail?source=backup&id=' + option.id;
      await req(detail, {}, 401);
      const { episodes } = await (await req(detail, { headers })).json();
      assert.deepEqual(episodes, [origin + '/index.m3u8']);
      const manifest = await (await fetch(episodes[0])).text();
      assert.match(manifest, /^#EXTM3U/);
      const segment = manifest.split(/\r?\n/).find((line) => /^index\d+\.ts$/.test(line));
      assert.ok(segment);
      const bytes = Buffer.from(await (await fetch(origin + '/' + segment)).arrayBuffer());
      assert.ok(bytes.length > 188 && bytes.length % 188 === 0 && bytes[0] === 0x47);
    }
    console.log('6 guest resolver and detail denials, signed-in options, episodes, HLS and TS reads passed.');

    // Only after real first publication, simulate a prior day with remote URLs.
    const old = snapshot.published.map((item, i) => ({
      ...item,
      title: 'Former ' + i,
      cover_url: 'https://old.invalid/' + (i + 1),
    }));
    const aged = JSON.stringify({
      ...snapshot,
      day: '2000-01-01',
      publishedDay: '2000-01-01',
      published: old,
    });
    fs.writeFileSync(chart, aged);
    for (state of ['failed', 'partial']) {
      await refresh(503);
      assert.equal(fs.readFileSync(chart, 'utf8'), aged);
    }
    state = 'normal';
    await refresh();
    const migrated = JSON.parse(fs.readFileSync(chart, 'utf8')).published;
    assert.equal(migrated.length, 6);
    assert.equal(migrated.filter((row) => row.title.startsWith('Former')).length, 4);
    assert.ok(migrated.every((row) => row.cover_url.startsWith(feed + '/image/')));
    console.log(
      'Partial and full failures preserved previous chart. Disjoint refresh rotated two and migrated four.'
    );
    const prior = { ...snapshot, day: '2000-01-01', publishedDay: '2000-01-01' };
    const remakes = old.map((row, i) => ({ ...row, title: snapshot.published[i].title, year: '2015' }));
    fs.writeFileSync(chart, JSON.stringify({ ...prior, published: remakes }));
    await refresh();
    const rotated = await (await req(feed)).json();
    assert.equal(rotated.length, 6);
    assert.equal(rotated.filter((item) => item.year === '2026').length, 2);
    const manual = async (items) => {
      const { revision } = await (await req(admin, { headers })).json();
      await post(admin, { revision, items, autoFill: true, autoPublish: true });
    };
    const pin = { ...snapshot.published[5], badge: 'Pinned' };
    const hidden = { ...snapshot.published[0], enabled: false };
    await manual([pin, hidden]);
    fs.writeFileSync(chart, JSON.stringify(prior));
    await refresh();
    const pinned = await (await req(feed)).json();
    assert.equal(pinned[0].badge, 'Pinned');
    assert.equal(pinned[0].title, pin.title);
    assert.ok(!pinned.some((item) => item.title === hidden.title));
    assert.equal(pinned.length, 5);
    await manual([]);
    console.log('Remakes consume rotation slots. Manual pin and exclusion passed.');
    fs.writeFileSync(chart, JSON.stringify(prior));
    await refresh();
    assert.deepEqual(await (await req(feed)).json(), items);
    if (mode === '--serve') {
      const profile = path.join(work, 'profile');
      fs.mkdirSync(profile);
      fs.writeFileSync(
        path.join(profile, 'storage.json'),
        JSON.stringify({
          'moontv.nsh.settings.v1': JSON.stringify({ instance: base, demo_active: false }),
          'moontv.nsh.official-tunnel-migration.v1': '1',
        })
      );
      console.log('Disposable nTV profile:', profile);
      fs.writeFileSync(path.join(work, 'login.json'), JSON.stringify({ username, password }), {
        mode: 0o600,
      });
      console.log(
        'Ready ' +
          base +
          feed +
          ' | disposable login in ' +
          path.join(work, 'login.json') +
          ' | Enter to stop'
      );
      await new Promise((resolve) => {
        process.stdin.once('data', resolve);
        process.once('SIGINT', resolve);
      });
      process.stdin.pause();
    }
  } finally {
    for (const child of children.reverse()) {
      if (!child.pid || child.exitCode !== null) continue;
      const done = new Promise((resolve) => child.once('exit', resolve));
      child.kill();
      await done;
    }
    inputs.close();
    inputs.closeAllConnections();
    fs.rmSync(work, { recursive: true, force: true, maxRetries: 4 });
    console.log('Closed isolated fixture.');
  }
}

(process.argv[2] === '--next' ? startNext() : run()).catch((error) => {
  console.error(error);
  process.exitCode = 1;
});
