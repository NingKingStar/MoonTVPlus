import { NextRequest, NextResponse } from 'next/server';

import {
  catalogKinds,
  cc0CatalogEnabled,
  cc0Dto,
  cc0WorkId,
  readCC0Index,
} from '@/lib/cc0-catalog';
import { API_CONFIG, getAvailableApiSites, getConfig } from '@/lib/config';
import { parseJsonLosslessIntegers } from '@/lib/json';
import { publicWorkId } from '@/lib/public-work';
import { yellowWords } from '@/lib/yellow';

export const runtime = 'nodejs';
export const dynamic = 'force-dynamic';

function catalogJson(body: unknown, init?: { status: number }) {
  return NextResponse.json(body, {
    ...init,
    headers: { 'Cache-Control': 'private, no-store' },
  });
}

type CmsRow = Record<string, unknown>;

const SEARCH_CONCURRENCY = 8;
const SEARCH_SOURCE_TIMEOUT_MS = 3000;
const SEARCH_BUDGET_MS = 12000;
// The Node runtime implements any() but TypeScript 4.9's DOM types omit it.
const nodeAbortSignal = AbortSignal as typeof AbortSignal & {
  any(signals: AbortSignal[]): AbortSignal;
};

function text(value: unknown, length = 160): string {
  if (typeof value !== 'string' && typeof value !== 'number') return '';
  return String(value)
    .replace(/<[^>]*>/g, ' ')
    .replace(/(?:https?:)?\/\/[^\s<>"']+/gi, '')
    .trim()
    .slice(0, length);
}

function poster(value: unknown): string {
  if (typeof value !== 'string') return '';
  try {
    const url = new URL(value);
    if (
      url.protocol !== 'https:' ||
      url.username ||
      url.password ||
      url.search ||
      url.hash ||
      !/\.(?:jpe?g|png|webp|avif)$/i.test(url.pathname)
    )
      return '';
    return url.href;
  } catch {
    return '';
  }
}

function metadata(row: CmsRow, source: string, sourceName: string) {
  let episodeNames: string[] = [];
  if (typeof row.vod_play_url === 'string') {
    // Follow the authenticated CMS detail route's longest playable track.
    for (const group of row.vod_play_url.split('$$$')) {
      const names = group
        .split('#')
        .slice(0, 1000)
        .flatMap((entry) => {
          const [label, address, extra] = entry.split('$');
          return !extra && /^https?:\/\//i.test(address || '')
            ? [text(label)]
            : [];
        });
      if (names.length > episodeNames.length) episodeNames = names;
    }
    episodeNames = episodeNames.map(
      (label, index) => label || String(index + 1)
    );
  }
  const title = text(row.vod_name);
  const year = text(row.vod_year, 16);
  return {
    id: text(row.vod_id, 80),
    title,
    poster: poster(row.vod_pic),
    year,
    work_id: publicWorkId(title, year),
    source,
    source_name: sourceName,
    type_name: text(row.type_name),
    desc: text(row.vod_content, 1200),
    episodes_titles: episodeNames,
  };
}

async function cc0Response(request: NextRequest) {
  const query = request.nextUrl.searchParams;
  const op = query.get('op');
  const source = query.get('source');
  const origin = process.env.HOME_HERO_PUBLIC_ORIGIN || request.nextUrl.origin;
  if (op === 'sources')
    return catalogJson({ sources: [{ key: 'wikidata', name: 'Wikidata' }] });
  if (source && source !== 'wikidata')
    return catalogJson({ error: 'Unknown public source' }, { status: 404 });
  if (op === 'categories')
    return catalogJson({
      categories: Object.entries(catalogKinds).map(([id, name]) => ({
        id,
        name,
        pid: '0',
      })),
    });
  const works = await readCC0Index();
  if (op === 'work' || op === 'detail') {
    const work =
      op === 'work'
        ? works.find(
            (row) =>
              cc0WorkId(row) === query.get('work_id') &&
              publicWorkId(query.get('q') || '', query.get('year') || '') ===
                cc0WorkId(row)
          )
        : works.find((row) => row.qid === query.get('id'));
    return work
      ? catalogJson(cc0Dto(work, origin))
      : catalogJson({ error: 'Unknown public work' }, { status: 404 });
  }
  const page = Number(query.get('page') ?? 1);
  const keyword = (query.get('q') || '').trim().normalize('NFKC').toLowerCase();
  const kind = query.get('categoryId');
  if (
    !Number.isInteger(page) ||
    page < 1 ||
    page > 300 ||
    (op === 'search' && (!keyword || keyword.length > 160)) ||
    (op === 'videos' && !Object.keys(catalogKinds).includes(kind || '')) ||
    !['recent', 'search', 'videos'].includes(op || '')
  ) {
    return catalogJson({ error: 'Invalid catalog query' }, { status: 400 });
  }
  const matches = works.filter(
    (row) =>
      (op !== 'videos' || row.kind === kind) &&
      (op !== 'search' ||
        row.title.includes(keyword) ||
        row.english.toLowerCase().includes(keyword) ||
        row.aliases?.some((alias) =>
          alias.normalize('NFKC').toLowerCase().includes(keyword)
        ))
  );
  return catalogJson({
    results: matches
      .slice((page - 1) * 30, page * 30)
      .map((row) => cc0Dto(row, origin)),
    page,
    pageCount: Math.ceil(matches.length / 30),
    total: matches.length,
  });
}

export async function GET(request: NextRequest) {
  if (cc0CatalogEnabled()) return cc0Response(request);
  const allowed = new Set(
    (process.env.DESKTOP_GUEST_SOURCE_KEYS ?? '')
      .split(',')
      .map((key) => key.trim())
      .filter(Boolean)
  );
  if (!allowed.size || !process.env.PASSWORD) {
    return catalogJson({ error: 'Guest catalog unavailable' }, { status: 404 });
  }
  const query = request.nextUrl.searchParams;
  const operation = query.get('op');
  const siteKey = query.get('source');
  const value = query.get('q')?.trim() ?? '';
  const isSearch = operation === 'search' || operation === 'work';
  const isRecent = operation === 'recent';
  const workId = query.get('work_id');
  const workYear = query.get('year') || '';
  const page = Number(query.get('page') ?? '1');
  if (
    !Number.isInteger(page) ||
    page < 1 ||
    page > 300 ||
    (isSearch && (!value || value.length > 160)) ||
    (operation === 'work' &&
      (workId !== publicWorkId(value, workYear) ||
        (workYear && !/^\d{4}$/.test(workYear))))
  ) {
    return catalogJson({ error: 'Invalid catalog query' }, { status: 400 });
  }

  try {
    const sites = (await getAvailableApiSites()).filter((site) =>
      allowed.has(site.key)
    );
    const filterCategory = !(await getConfig()).SiteConfig.DisableYellowFilter;
    const allowedCategory = (name: string) =>
      !filterCategory ||
      (name.length > 0 && !yellowWords.some((word) => name.includes(word)));
    if (operation === 'sources') {
      return catalogJson({
        sources: sites.map((site) => ({
          key: site.key,
          name: text(site.name),
        })),
      });
    }
    const selected = sites.find((site) => site.key === siteKey);
    if (!selected && (siteKey !== null || (!isSearch && !isRecent)))
      return catalogJson({ error: 'Unknown public source' }, { status: 404 });
    const selectedSites = selected ? [selected] : isSearch ? sites : sites.slice(0, 12);
    const globalSearch = isSearch && !selected;
    const signal = globalSearch
      ? nodeAbortSignal.any([request.signal, AbortSignal.timeout(SEARCH_BUDGET_MS)])
      : request.signal;
    const fetchRows = async (site: (typeof sites)[number]) => {
      const url = new URL(site.api);
      const category = query.get('categoryId') ?? '';
      const id = query.get('id') ?? '';
      switch (operation) {
        case 'categories':
          url.searchParams.set('ac', 'list');
          break;
        case 'videos':
          if (!/^[\w-]{1,80}$/.test(category)) throw Error('Invalid category');
          url.searchParams.set('ac', 'videolist');
          url.searchParams.set('t', category);
          url.searchParams.set('pg', String(page));
          break;
        case 'recent':
          url.searchParams.set('ac', 'videolist');
          url.searchParams.set('pg', String(page));
          break;
        case 'work':
        case 'search':
          url.searchParams.set('ac', 'videolist');
          url.searchParams.set('wd', value);
          break;
        case 'detail':
          if (!/^[\w-]{1,80}$/.test(id)) throw Error('Invalid identifier');
          url.searchParams.set('ac', 'videolist');
          url.searchParams.set('ids', id);
          break;
        default:
          throw Error('Unknown catalog operation');
      }
      const response = await fetch(url, {
        headers: API_CONFIG.search.headers,
        signal: nodeAbortSignal.any([
          signal,
          AbortSignal.timeout(globalSearch ? SEARCH_SOURCE_TIMEOUT_MS : 6500),
        ]),
        redirect: 'error',
      });
      if (!response.ok) throw Error('Catalog unavailable');
      const data = parseJsonLosslessIntegers<{
        list?: CmsRow[];
        class?: CmsRow[];
        pagecount?: number;
        total?: number;
      }>(await response.text());
      return {
        results: (data.list ?? [])
          .slice(0, 60)
          .map((row) => metadata(row, site.key, text(site.name)))
          .filter(
            (row) => row.id && row.title && allowedCategory(row.type_name)
          ),
        categories: (data.class ?? [])
          .slice(0, 400)
          .map((row) => ({
            id: text(row.type_id, 80),
            name: text(row.type_name),
            pid: text(row.type_pid, 80) || '0',
          }))
          .filter((row) => allowedCategory(row.name)),
        pageCount: Math.min(300, Math.max(0, Number(data.pagecount) || 0)),
        total: Math.max(0, Number(data.total) || 0),
      };
    };
    // Keep the configured source order even when faster sources finish first.
    const results: Awaited<ReturnType<typeof fetchRows>>[] = [];
    let next = 0;
    const concurrency = globalSearch ? SEARCH_CONCURRENCY : selectedSites.length;
    await Promise.all(
      Array.from({ length: Math.min(concurrency, selectedSites.length) }, async () => {
        while (next < selectedSites.length && !signal.aborted) {
          const index = next++;
          try {
            results[index] = await fetchRows(selectedSites[index]);
          } catch {
            // A failed upstream must not discard another source's results.
          }
        }
      })
    );
    const ok = results.filter(Boolean);
    if (selectedSites.length && !ok.length)
      return catalogJson(
        { error: 'Public catalog unavailable' },
        { status: 502 }
      );
    if (operation === 'categories')
      return catalogJson({ categories: ok[0]?.categories ?? [] });
    if (operation === 'detail') {
      const row = ok[0]?.results.find((row) => row.id === query.get('id'));
      return row
        ? catalogJson(row)
        : catalogJson({ error: 'Unknown public work' }, { status: 404 });
    }
    if (operation === 'work') {
      const results = ok.flatMap((data) => data.results);
      const row = results.find((row) => row.work_id === workId);
      if (!row)
        return catalogJson({ error: 'Unknown public work' }, { status: 404 });
      const {
        title,
        year,
        work_id,
        poster,
        desc,
        type_name,
        episodes_titles,
      } = row;
      return catalogJson({
        title,
        year,
        work_id,
        poster,
        desc,
        type_name,
        episodes_titles,
      });
    }
    return catalogJson({
      results: ok.flatMap((data) => data.results),
      page,
      pageCount: ok[0]?.pageCount ?? 0,
      total: ok[0]?.total ?? 0,
    });
  } catch {
    return catalogJson(
      { error: 'Public catalog unavailable' },
      { status: 502 }
    );
  }
}
