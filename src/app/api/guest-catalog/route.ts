import { NextRequest, NextResponse } from 'next/server';

import { API_CONFIG, getAvailableApiSites } from '@/lib/config';
import { parseJsonLosslessIntegers } from '@/lib/json';

export const runtime = 'nodejs';
export const dynamic = 'force-dynamic';

function catalogJson(body: unknown, init?: { status: number }) {
  return NextResponse.json(body, { ...init, headers: { 'Cache-Control': 'private, no-store' } });
}

type CmsRow = Record<string, unknown>;

function text(value: unknown, length = 160): string {
  if (typeof value !== 'string' && typeof value !== 'number') return '';
  return String(value).replace(/<[^>]*>/g, ' ').replace(/(?:https?:)?\/\/[^\s<>"']+/gi, '').trim().slice(0, length);
}

function poster(value: unknown): string {
  if (typeof value !== 'string') return '';
  try {
    const url = new URL(value);
    if (url.protocol !== 'https:' || url.username || url.password || url.search || url.hash ||
        !/\.(?:jpe?g|png|webp|avif)$/i.test(url.pathname)) return '';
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
      const names = group.split('#').slice(0, 1000).flatMap(entry => {
        const [label, address, extra] = entry.split('$');
        return !extra && address?.endsWith('.m3u8') ? [text(label)] : [];
      });
      if (names.length > episodeNames.length) episodeNames = names;
    }
    episodeNames = episodeNames.map((label, index) => label || String(index + 1));
  }
  return {
    id: text(row.vod_id, 80), title: text(row.vod_name), poster: poster(row.vod_pic),
    year: text(row.vod_year, 16), source, source_name: sourceName,
    type_name: text(row.type_name), vod_remarks: text(row.vod_remarks),
    desc: text(row.vod_content, 1200), episodes_titles: episodeNames,
  };
}

export async function GET(request: NextRequest) {
  const allowed = new Set((process.env.DESKTOP_GUEST_SOURCE_KEYS ?? '').split(',').map(key => key.trim()).filter(Boolean));
  if (!allowed.size || !process.env.PASSWORD) {
    return catalogJson({ error: 'Guest catalog unavailable' }, { status: 404 });
  }
  const query = request.nextUrl.searchParams;
  const operation = query.get('op');
  const siteKey = query.get('source');
  const value = query.get('q')?.trim() ?? '';
  const isSearch = operation === 'search';
  const page = Number(query.get('page') ?? '1');
  if (!Number.isInteger(page) || page < 1 || page > 300 ||
      (isSearch && (!value || value.length > 80))) {
    return catalogJson({ error: 'Invalid catalog query' }, { status: 400 });
  }

  try {
    const sites = (await getAvailableApiSites()).filter(site => allowed.has(site.key));
    if (operation === 'sources') {
      return catalogJson({ sources: sites.map(site => ({ key: site.key, name: text(site.name) })) });
    }
    const selected = sites.find(site => site.key === siteKey);
    if (!isSearch && !selected) return catalogJson({ error: 'Unknown public source' }, { status: 404 });
    const selectedSites = isSearch ? sites.slice(0, 6) : selected ? [selected] : [];
    const fetchRows = async (site: typeof sites[number]) => {
      const url = new URL(site.api);
      const category = query.get('categoryId') ?? '';
      const id = query.get('id') ?? '';
      switch (operation) {
        case 'categories': url.searchParams.set('ac', 'list'); break;
        case 'videos':
          if (!/^[\w-]{1,80}$/.test(category)) throw Error('Invalid category');
          url.searchParams.set('ac', 'videolist');
          url.searchParams.set('t', category);
          url.searchParams.set('pg', String(page));
          break;
        case 'search':
          url.searchParams.set('ac', 'videolist');
          url.searchParams.set('wd', value);
          break;
        case 'detail':
          if (!/^[\w-]{1,80}$/.test(id)) throw Error('Invalid identifier');
          url.searchParams.set('ac', 'videolist');
          url.searchParams.set('ids', id);
          break;
        default: throw Error('Unknown catalog operation');
      }
      const response = await fetch(url, { headers: API_CONFIG.search.headers, signal: AbortSignal.timeout(6500), redirect: 'error' });
      if (!response.ok) throw Error('Catalog unavailable');
      const data = parseJsonLosslessIntegers<{ list?: CmsRow[]; class?: CmsRow[]; pagecount?: number; total?: number }>(await response.text());
      return {
        results: (data.list ?? []).slice(0, 60).map(row => metadata(row, site.key, text(site.name))).filter(row => row.id && row.title),
        categories: (data.class ?? []).slice(0, 400).map(row => ({ id: text(row.type_id, 80), name: text(row.type_name), pid: text(row.type_pid, 80) || '0' })),
        pageCount: Math.min(300, Math.max(0, Number(data.pagecount) || 0)),
        total: Math.max(0, Number(data.total) || 0),
      };
    };
    const outcomes = await Promise.allSettled(selectedSites.map(fetchRows));
    const ok = outcomes.flatMap(result => result.status === 'fulfilled' ? [result.value] : []);
    if (outcomes.length && !ok.length) return catalogJson({ error: 'Public catalog unavailable' }, { status: 502 });
    if (operation === 'categories') return catalogJson({ categories: ok[0]?.categories ?? [] });
    if (operation === 'detail') {
      const row = ok[0]?.results.find(row => row.id === query.get('id'));
      return row ? catalogJson(row) : catalogJson({ error: 'Unknown public work' }, { status: 404 });
    }
    return catalogJson({ results: ok.flatMap(data => data.results), page, pageCount: ok[0]?.pageCount ?? 0, total: ok[0]?.total ?? 0 });
  } catch {
    return catalogJson({ error: 'Public catalog unavailable' }, { status: 502 });
  }
}
