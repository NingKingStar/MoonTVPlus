import { lstat, readFile } from 'fs/promises';
import { NextRequest, NextResponse } from 'next/server';
import path from 'path';

import { getAuthInfoFromCookie } from '@/lib/auth';
import { getAvailableApiSites, getConfig } from '@/lib/config';
import { db } from '@/lib/db';
import { cleanItem, heroDir, local, readHero } from '@/lib/home-hero';
import type { HeroItem } from '@/lib/home-hero.types';
import { normalizeHeroTitle, rotateChart } from '@/lib/home-hero-ranking';
import { publicImageUrl, publicWorkId } from '@/lib/public-work';
import { sharedHomeHero } from '@/lib/shared-home-hero';
import { yellowWords } from '@/lib/yellow';

export const dynamic = 'force-dynamic';
const headers = { 'Cache-Control': 'private, no-store' };
const storedCover = /^\/api\/home-hero\/image\/[a-f0-9]{64}$/;

async function legacyAccountItems(request: NextRequest, username: string) {
  // A current chart can be intentionally unpublished or empty.
  try {
    await lstat(path.join(heroDir, 'chart.json'));
    return [];
  } catch (error) {
    if ((error as NodeJS.ErrnoException).code !== 'ENOENT') return [];
  }

  let history: unknown;
  try {
    const file = path.join(heroDir, 'account-chart.json');
    const stats = await lstat(file);
    if (!stats.isFile() || stats.size > 4 * 1024 * 1024) return [];
    history = JSON.parse(await readFile(file, 'utf8'));
  } catch {
    return [];
  }
  if (!Array.isArray(history)) return [];

  const [sites, config, doc] = await Promise.all([
    getAvailableApiSites(username),
    getConfig(),
    readHero(),
  ]);
  const sources = new Set(sites.map((site) => site.key));
  const filterCategories = !config.SiteConfig.DisableYellowFilter;
  const pinned = doc.items.filter(
    (item) => !item.source || sources.has(item.source)
  );
  const excluded = new Set(
    pinned.map((item) => normalizeHeroTitle(item.title))
  );
  const limit = Math.max(0, 6 - pinned.filter((item) => item.enabled).length);
  if (!limit) return [];

  let selection: HeroItem[] = [];
  for (const snapshot of history) {
    const preview = (snapshot as { preview?: unknown } | null)?.preview;
    if (!Array.isArray(preview)) continue;
    const unique = new Map<string, HeroItem>();
    for (const candidate of preview) {
      const row = candidate as { item?: unknown; category?: unknown } | null;
      if (!row?.item || typeof row.item !== 'object') continue;
      if (row.category !== undefined && typeof row.category !== 'string')
        continue;
      const category = row.category || '';
      if (
        filterCategories &&
        yellowWords.some((word) => category.includes(word))
      )
        continue;
      const raw = row.item as Record<string, unknown>;
      try {
        const cover = typeof raw.cover_url === 'string' ? raw.cover_url : '';
        const item = cleanItem({
          ...raw,
          cover_url: storedCover.test(cover) ? cover : publicImageUrl(cover),
        });
        const title = normalizeHeroTitle(item.title);
        if (
          item.enabled &&
          sources.has(item.source) &&
          /^[\w-]{1,80}$/.test(item.id) &&
          !excluded.has(title) &&
          !unique.has(title)
        ) {
          unique.set(title, item);
        }
      } catch {
        // One malformed item must not suppress the usable rows in the snapshot.
      }
    }
    selection = rotateChart(selection, Array.from(unique.values()), limit);
  }
  const origin = process.env.HOME_HERO_PUBLIC_ORIGIN || request.nextUrl.origin;
  return selection.map((item) => ({
    ...item,
    work_id: publicWorkId(item.title, item.year || ''),
    cover_url: storedCover.test(item.cover_url)
      ? new URL(item.cover_url, origin).href
      : item.cover_url,
  }));
}

export async function GET(request: NextRequest) {
  const auth = getAuthInfoFromCookie(request);
  if (!auth?.username) return new Response(null, { status: 401, headers });
  if (!local() && auth.username !== process.env.USERNAME) {
    const account = await db.getUserInfoV2(auth.username);
    if (!account || account.banned)
      return new Response(null, { status: 401, headers });
  }

  const current = await sharedHomeHero(request);
  if ((Array.isArray(current) ? current : current.items).length) {
    return NextResponse.json(current, { headers });
  }
  const items = await legacyAccountItems(request, auth.username);
  return NextResponse.json(
    request.nextUrl.searchParams.get('format') === 'items' ? { items } : items,
    { headers }
  );
}
