import { NextRequest, NextResponse } from 'next/server';

import { getAuthInfoFromCookie } from '@/lib/auth';
import { cc0CatalogEnabled, cc0WorkId, readCC0Index } from '@/lib/cc0-catalog';
import {
  API_CONFIG,
  ApiSite,
  getAvailableApiSites,
  getConfig,
} from '@/lib/config';
import { db } from '@/lib/db';
import { local } from '@/lib/home-hero';
import { parseJsonLosslessIntegers } from '@/lib/json';
import { publicWorkId } from '@/lib/public-work';
import { yellowWords } from '@/lib/yellow';

export const runtime = 'nodejs';
export const dynamic = 'force-dynamic';

const headers = { 'Cache-Control': 'private, no-store' };
const concurrency = 8;
const sourceTimeout = 3000;
const requestBudget = 12000;
const nodeAbortSignal = AbortSignal as typeof AbortSignal & {
  any(signals: AbortSignal[]): AbortSignal;
};

const categoryPatterns = {
  movie: /电影|片|film|movie/i,
  tv: /电视剧|国产剧|欧美剧|日韩剧|日剧|韩剧|港剧|台剧|剧集|series|television/i,
  anime: /动漫|动画|番剧|anime/i,
};

type CmsRow = {
  vod_id: string | number;
  vod_name: string;
  vod_year?: string;
  type_name?: string;
  vod_play_url?: string;
};

async function readRows(url: URL, signal: AbortSignal): Promise<CmsRow[]> {
  const response = await fetch(url, {
    cache: 'no-store',
    redirect: 'error',
    headers: API_CONFIG.search.headers,
    signal,
  });
  if (!response.ok) return [];
  const data = parseJsonLosslessIntegers<{ list?: CmsRow[] }>(
    await response.text()
  );
  return Array.isArray(data?.list) ? data.list : [];
}

function episodeCount(row: CmsRow) {
  if (typeof row.vod_play_url !== 'string') return 0;
  return row.vod_play_url.split('$$$').reduce((largest, group) => {
    const count = group.split('#').filter((entry) => {
      const parts = entry.split('$');
      return parts.length === 2 && /^https?:\/\/[^\s]+\.m3u8$/.test(parts[1]);
    }).length;
    return Math.max(largest, count);
  }, 0);
}

async function findOptions(
  site: ApiSite,
  title: string,
  signal: AbortSignal,
  matches: (row: CmsRow) => boolean,
  playable: (row: CmsRow) => boolean
) {
  const url = new URL(site.api);
  url.searchParams.set('ac', 'videolist');
  url.searchParams.set('wd', title);
  const exact = (await readRows(url, signal)).filter(matches).slice(0, 3);
  const found = new Map(
    exact.filter(playable).map((row) => [String(row.vod_id), row])
  );
  const unresolved = new Set(
    exact
      .filter((row) => !found.has(String(row.vod_id)))
      .map((row) => String(row.vod_id))
  );
  if (unresolved.size && !signal.aborted) {
    try {
      url.searchParams.delete('wd');
      url.searchParams.set('ids', Array.from(unresolved).join(','));
      for (const row of await readRows(url, signal)) {
        if (
          matches(row) &&
          unresolved.has(String(row.vod_id)) &&
          playable(row)
        ) {
          found.set(String(row.vod_id), row);
        }
      }
    } catch {
      // Keep already verified options if a detail lookup fails.
    }
  }
  return Array.from(found.values(), (row) => ({
    source: site.key,
    id: String(row.vod_id),
    title: row.vod_name,
    year: String(row.vod_year ?? '').match(/\d{4}/)?.[0] ?? '',
  }));
}

export async function GET(request: NextRequest) {
  const auth = getAuthInfoFromCookie(request);
  if (!auth?.username) return new Response(null, { status: 401, headers });
  if (!local() && auth.username !== process.env.USERNAME) {
    const account = await db.getUserInfoV2(auth.username);
    if (!account || account.banned) {
      return new Response(null, { status: 401, headers });
    }
  }

  const query = request.nextUrl.searchParams;
  const title = query.get('title')?.trim() ?? '';
  const year = query.get('year') ?? '';
  const id = query.get('work_id');
  if (
    !title ||
    title.length > 160 ||
    (year && !/^\d{4}$/.test(year)) ||
    id !== publicWorkId(title, year)
  ) {
    return NextResponse.json(
      { error: 'Invalid work' },
      { status: 400, headers }
    );
  }

  const cc0 = cc0CatalogEnabled();
  const work = cc0
    ? (await readCC0Index()).find((row) => cc0WorkId(row) === id)
    : undefined;
  if (cc0 && !work) {
    return NextResponse.json(
      { error: 'Unknown public work' },
      { status: 404, headers }
    );
  }
  const [sites, config] = await Promise.all([
    getAvailableApiSites(auth.username),
    getConfig(),
  ]);
  const names = work ? [work.title, ...(work.aliases ?? [])] : [title];
  const expectedIds = new Set(names.map((name) => publicWorkId(name, year)));
  const matches = (row: CmsRow) => {
    if (
      !row ||
      typeof row.vod_name !== 'string' ||
      !/^[\w-]{1,80}$/.test(String(row.vod_id ?? ''))
    ) {
      return false;
    }
    const rowYear = year
      ? String(row.vod_year ?? '').match(/\d{4}/)?.[0] ?? ''
      : '';
    const category = typeof row.type_name === 'string' ? row.type_name : '';
    return (
      expectedIds.has(publicWorkId(row.vod_name, rowYear)) &&
      (config.SiteConfig.DisableYellowFilter ||
        !yellowWords.some((word) => category.includes(word))) &&
      (!work ||
        (categoryPatterns[work.kind].test(category) &&
          (work.kind !== 'tv' || !categoryPatterns.anime.test(category))))
    );
  };
  const playable = (row: CmsRow) => {
    const count = episodeCount(row);
    return (
      count > 0 &&
      (work?.kind !== 'anime' ||
        count === work.episode_count ||
        (work.season !== undefined &&
          new RegExp(
            '第' + work.season + '季|season\\s*' + work.season + '(?!\\d)',
            'i'
          ).test(row.vod_name)))
    );
  };
  const signal = nodeAbortSignal.any([
    request.signal,
    AbortSignal.timeout(requestBudget),
  ]);
  const results: Awaited<ReturnType<typeof findOptions>>[] = [];
  let next = 0;
  await Promise.all(
    Array.from({ length: Math.min(concurrency, sites.length) }, async () => {
      while (next < sites.length && !signal.aborted) {
        const index = next++;
        try {
          results[index] = await findOptions(
            sites[index],
            work?.title ?? title,
            nodeAbortSignal.any([signal, AbortSignal.timeout(sourceTimeout)]),
            matches,
            playable
          );
        } catch {
          // An unreachable source does not invalidate the other entitlements.
        }
      }
    })
  );
  const permitted = new Set(
    (await getAvailableApiSites(auth.username)).map((site) => site.key)
  );
  const options = results.flat().filter((row) => permitted.has(row.source));
  return options.length
    ? NextResponse.json({ options }, { headers })
    : NextResponse.json(
        { error: 'No authorized playable source' },
        { status: 403, headers }
      );
}
