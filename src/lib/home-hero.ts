import { createHash, timingSafeEqual, randomUUID } from 'crypto';
import { mkdir, readFile, rename, writeFile } from 'fs/promises';
import path from 'path';
import type { NextRequest } from 'next/server';
import { getAuthInfoFromCookie } from './auth';
import { getConfig } from './config';
import { db } from './db';
import type { HeroDocument, HeroItem } from './home-hero.types';

export const heroDir =
  process.env.HOME_HERO_DIR || path.join(process.cwd(), 'data', 'home-hero');
export const local = () =>
  (process.env.NEXT_PUBLIC_STORAGE_TYPE || 'localstorage') === 'localstorage';
export const digest = (s: string | Buffer) =>
  createHash('sha256').update(s).digest('hex');
export async function authorized(req: NextRequest) {
  const auth = getAuthInfoFromCookie(req);
  if (local()) {
    const secret = process.env.HOME_HERO_ADMIN_TOKEN;
    return (
      !!secret &&
      !!process.env.PASSWORD &&
      auth?.password === process.env.PASSWORD &&
      timingSafeEqual(
        Buffer.from(digest(secret)),
        Buffer.from(digest(req.headers.get('x-hero-token') || ''))
      )
    );
  }
  if (!auth?.username) return false;
  if (auth.username === process.env.USERNAME) return true;
  const user = await db.getUserInfoV2(auth.username);
  return user?.role === 'admin' && !user.banned;
}
export async function readHero(): Promise<HeroDocument> {
  if (local()) {
    try {
      return JSON.parse(
        await readFile(path.join(heroDir, 'config.json'), 'utf8')
      );
    } catch (e) {
      if ((e as NodeJS.ErrnoException).code !== 'ENOENT') throw e;
    }
    return { items: [], autoFill: false };
  }
  const config = await db.getAdminConfig();
  return {
    items: config?.HomeHeroBanners || [],
    autoFill: !!config?.HomeHeroAutoFill,
    autoPublish: !!config?.HomeHeroAutoPublish,
  };
}
let queue = Promise.resolve();
export function saveHero(doc: HeroDocument, revision: string) {
  const operation = queue.then(async () => {
    if (digest(JSON.stringify(await readHero())) !== revision) return false;
    if (local()) {
      await mkdir(heroDir, { recursive: true });
      const tmp = path.join(heroDir, randomUUID());
      await writeFile(tmp, JSON.stringify(doc));
      await rename(tmp, path.join(heroDir, 'config.json'));
    } else {
      const config = (await db.getAdminConfig()) || (await getConfig());
      await db.saveAdminConfig({
        ...config,
        HomeHeroBanners: doc.items,
        HomeHeroAutoFill: doc.autoFill,
        HomeHeroAutoPublish: doc.autoPublish,
      });
      Object.assign(await getConfig(), {
        HomeHeroBanners: doc.items,
        HomeHeroAutoFill: doc.autoFill,
        HomeHeroAutoPublish: doc.autoPublish,
      });
    }
    return true;
  });
  queue = operation.then(
    () => undefined,
    () => undefined
  );
  return operation;
}
export function cleanItem(raw: unknown): HeroItem {
  if (!raw || typeof raw !== 'object') throw Error();
  const row = raw as Record<string, unknown>;
  function field(key: string, max: number) {
    const v = row[key] ?? '';
    if (typeof v !== 'string' || v.length > max) throw Error();
    return v.trim();
  }
  const title = field('title', 200),
    cover_url = field('cover_url', 2048);
  if (!title || typeof row.enabled !== 'boolean') throw Error();
  if (cover_url && !/^\/api\/home-hero\/image\/[a-f0-9]{64}$/.test(cover_url)) {
    const url = new URL(cover_url);
    if (
      !['http:', 'https:'].includes(url.protocol) ||
      url.username ||
      url.password
    )
      throw Error();
  }
  return {
    title,
    cover_url,
    subtitle: field('subtitle', 500),
    badge: field('badge', 40),
    source: field('source', 200),
    id: field('id', 200),
    year: field('year', 16),
    kind: row.kind === 'movie' || row.kind === 'tv' || row.kind === 'anime' ? row.kind : undefined,
    image_fit: row.image_fit === 'backdrop' || row.image_fit === 'poster' ? row.image_fit : undefined,
    enabled: row.enabled,
  };
}
