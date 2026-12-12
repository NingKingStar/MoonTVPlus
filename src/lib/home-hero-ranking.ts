import { randomUUID } from 'crypto';
import { mkdir, readFile, rename, writeFile } from 'fs/promises';
import path from 'path';

import {
  cc0CatalogEnabled,
  cc0IndexPath,
  cc0Works,
  readCC0Index,
} from './cc0-catalog';
import { getAvailableApiSites, getConfig } from './config';
import { doubanRecommendationUrl, fetchDoubanData } from './douban';
import { digest, heroDir, readHero } from './home-hero';
import type { HeroItem } from './home-hero.types';
import { heroPreflight } from './home-hero-preflight';
import { parseJsonLosslessIntegers } from './json';
import { publicImageUrl } from './public-work';
import { fetchWikidataWork } from './wikidata-works';
import { yellowWords } from './yellow';

interface Rank {
  anime?: boolean;
  rated?: boolean;
  key: string;
  title: string;
  kind: 'movie' | 'tv';
  rank: number;
  rating: number;
  year?: string;
}
interface Suggestion {
  item: HeroItem;
  reason: string;
  category?: string;
}
interface Snapshot {
  catalog?: 'wikidata';
  day: string;
  ranks: Rank[];
  preview: Suggestion[];
  published: HeroItem[];
  publishedDay?: string;
}

export const normalizeHeroTitle = (title: string) =>
  title.normalize('NFKC').replace(/\s+/g, '').toLowerCase();
const identity = (row: HeroItem) => normalizeHeroTitle(row.title);
export const publicHeroSources = () =>
  new Set(
    (process.env.DESKTOP_GUEST_SOURCE_KEYS || '')
      .split(',')
      .map((key) => key.trim())
      .filter(Boolean)
  );
const snapshotPath = () => path.join(heroDir, 'chart.json');
export async function accountHeroSnapshotStatus() {
  const snapshot = await readHeroChart();
  return {
    day: snapshot?.day || null,
    candidates: snapshot?.preview.length || 0,
  };
}

export function balancedHero(
  items: HeroItem[],
  limit: number,
  pinned: HeroItem[] = []
) {
  const chosen: HeroItem[] = [];
  const keys = new Set<string>();
  const counts = new Map<HeroItem['kind'], number>();
  for (const item of pinned)
    counts.set(item.kind, (counts.get(item.kind) || 0) + 1);
  for (const item of items) {
    if (
      !item.kind ||
      (counts.get(item.kind) || 0) >= 2 ||
      keys.has(identity(item))
    )
      continue;
    counts.set(item.kind, (counts.get(item.kind) || 0) + 1);
    chosen.push(item);
    keys.add(identity(item));
    if (chosen.length >= limit) return chosen.slice(0, limit);
  }
  for (const item of items) {
    if (keys.has(identity(item))) continue;
    chosen.push(item);
    keys.add(identity(item));
    if (chosen.length >= limit) break;
  }
  const selected = new Set(chosen.slice(0, limit));
  return items.filter((item) => selected.has(item));
}

export async function readHeroChart(): Promise<Snapshot> {
  try {
    return JSON.parse(await readFile(snapshotPath(), 'utf8'));
  } catch (error) {
    if ((error as NodeJS.ErrnoException).code !== 'ENOENT') throw error;
    return { day: '', ranks: [], preview: [], published: [] };
  }
}

export function orderChart(ranks: Rank[], previous: Rank[]) {
  const old = new Map(previous.map((row) => [row.key, row.rank]));
  return ranks
    .map((row) => {
      const prior = old.get(row.key);
      const rise = prior === undefined ? 0 : prior - row.rank;
      const newcomer = previous.length > 0 && prior === undefined;
      return {
        ...row,
        score:
          65 -
          row.rank +
          Math.max(-10, Math.min(10, rise)) * 2 +
          (newcomer ? 8 : 0) +
          row.rating * 3 -
          (row.rated ? 12 : 0),
        reason:
          '豆瓣' +
          (row.kind === 'tv' ? '剧集' : '电影') +
          (row.rated ? '高分榜' : '热门榜') +
          '第 ' +
          row.rank +
          ' 位' +
          (newcomer
            ? ' · 新上榜'
            : rise
            ? ' · ' + (rise > 0 ? '上升 ' : '下降 ') + Math.abs(rise) + ' 位'
            : '') +
          (row.rating ? ' · 评分 ' + row.rating : ''),
      };
    })
    .sort(
      (a, b) =>
        b.score - a.score ||
        b.rating - a.rating ||
        (a.key < b.key ? -1 : a.key > b.key ? 1 : 0)
    );
}

export function rotateChart(
  previous: HeroItem[],
  preview: HeroItem[],
  limit: number,
  hasPublished = previous.length > 0,
  changes = 2
) {
  if (!hasPublished) return preview.slice(0, limit);
  const preferred = preview.slice(0, limit);
  const preferredKeys = new Set(preferred.map(identity));
  const current = previous.slice(0, limit);
  const currentKeys = new Set(current.map(identity));
  const incoming = preferred
    .filter((row) => !currentKeys.has(identity(row)))
    .slice(0, changes);
  return current
    .map((row) =>
      preferredKeys.has(identity(row)) ? row : incoming.shift() ?? row
    )
    .concat(incoming)
    .slice(0, limit);
}

async function readRanks(kind: Rank['kind']): Promise<Rank[]> {
  const url = new URL('https://movie.douban.com/j/search_subjects');
  url.search = new URLSearchParams({
    type: kind,
    tag: '热门',
    sort: 'recommend',
    page_limit: '50',
    page_start: '0',
  }).toString();
  const data = await fetchDoubanData<{
    subjects: Array<{ id: string; title: string; rate: string; year?: string }>;
  }>(url.href);
  const ranks = data.subjects.flatMap((row, index) =>
    row.id && typeof row.title === 'string' && row.title.trim()
      ? [
          {
            key: kind + ':' + row.id,
            title: row.title.trim(),
            kind,
            rank: index + 1,
            rating: Number(row.rate) || 0,
            year: row.year,
          },
        ]
      : []
  );
  if (!ranks.length) throw Error('Empty Douban chart');
  return ranks;
}

async function readRatedRanks(
  kind: Rank['kind'],
  anime = false,
  scoreSort = true
): Promise<Rank[]> {
  const params = new URLSearchParams({
    refresh: '0',
    start: '0',
    count: '20',
    selected_categories: JSON.stringify({ 类型: anime ? '动画' : '' }),
    uncollect: 'false',
    score_range: '0,10',
    tags: anime ? '动画' : '',
    sort: 'S',
  });
  if (!scoreSort) params.delete('sort');
  const data = await fetchDoubanData<{
    items: Array<{
      id: string;
      title: string;
      year: string;
      type: string;
      rating?: { value?: number };
    }>;
  }>(doubanRecommendationUrl(kind, params));
  return data.items.flatMap((row, index) => {
    const rating = Number(row.rating?.value);
    if (
      row.type !== kind ||
      !row.id ||
      typeof row.title !== 'string' ||
      !row.title.trim() ||
      !/^\d{4}$/.test(row.year) ||
      !(rating > 0 && rating <= 10)
    )
      return [];
    return [
      {
        key: kind + ':' + row.id,
        title: row.title.trim(),
        year: row.year,
        kind,
        rank: index + 1,
        rating,
        rated: scoreSort,
        anime,
      },
    ];
  });
}

interface CatalogRow {
  vod_id: string | number;
  vod_name: string;
  vod_year: string;
  vod_play_url: string;
  vod_pic?: string;
  type_name?: string;
}
const hasEpisodes = (row: CatalogRow) =>
  typeof row.vod_play_url === 'string' &&
  row.vod_play_url
    .split(/\$\$\$|#/)
    .some((episode) => /\$https?:\/\/[^$\s]+/i.test(episode));
async function lookup(url: URL) {
  const result = await fetch(url, {
    signal: AbortSignal.timeout(3500),
    cache: 'no-store',
    redirect: 'error',
  });
  if (!result.ok) throw Error('Upstream request failed');
  return result.text();
}

const images = new Map<string, { cover: string; expires: number }>();
async function findCover(rank: Rank, year: string, apiKey: string) {
  const key = rank.key + ':' + year;
  const cached = images.get(key);
  if (cached && cached.expires > Date.now()) return cached.cover;
  const search = new URL('https://api.themoviedb.org/3/search/' + rank.kind);
  search.search = new URLSearchParams({
    api_key: apiKey,
    query: rank.title,
    language: 'zh-CN',
    [rank.kind === 'tv' ? 'first_air_date_year' : 'year']: year,
  }).toString();
  const { results } = JSON.parse(await lookup(search)) as {
    results: Array<{
      title?: string;
      name?: string;
      release_date?: string;
      first_air_date?: string;
      backdrop_path?: string;
    }>;
  };
  const matching = results.filter(
    (row) =>
      normalizeHeroTitle(row.title || row.name || '') ===
        normalizeHeroTitle(rank.title) &&
      (row.release_date || row.first_air_date || '').slice(0, 4) === year
  );
  const image = matching.length === 1 ? matching[0].backdrop_path : undefined;
  if (!image || !/^\/[\w.-]+\.(jpg|png|webp)$/i.test(image)) return '';
  const cover = 'https://image.tmdb.org/t/p/w1280' + image;
  if (images.size >= 512) images.clear();
  images.set(key, { cover, expires: Date.now() + 12 * 3600000 });
  return cover;
}

let refreshing: Promise<void> | undefined;
export function refreshHeroChart() {
  if (!refreshing)
    refreshing = refresh().finally(() => {
      refreshing = undefined;
    });
  return refreshing;
}

async function refresh() {
  if (cc0CatalogEnabled()) {
    const previous = await readHeroChart();
    const day = new Date().toISOString().slice(0, 10);
    if (previous.catalog === 'wikidata' && previous.day === day) return;
    const ranks = (
      await Promise.all([
        readRanks('movie'),
        readRanks('tv'),
        readRatedRanks('movie', true).catch(() => []),
        readRatedRanks('tv', true).catch(() => []),
        readRatedRanks('tv', true, false).catch(() => []),
      ])
    ).flat();
    const ordered = orderChart(
      ranks,
      previous.catalog === 'wikidata' ? previous.ranks : []
    )
      .map((rank) => {
        const age = rank.year
          ? Math.max(0, Number(day.slice(0, 4)) - Number(rank.year))
          : 0;
        return { ...rank, score: rank.score - Math.min(100, age * 5) };
      })
      .sort((left, right) => right.score - left.score);
    const index = new Map(
      (await readCC0Index()).map((work) => [work.qid, work])
    );
    const buckets = { movie: 0, tv: 0, anime: 0 };
    const animeKeys = new Set(
      ranks.filter((rank) => rank.anime).map((rank) => rank.key)
    );
    const seen = new Set<string>();
    const nominations = ordered.flatMap((rank) => {
      const normalized = normalizeHeroTitle(rank.title);
      if (seen.has(normalized)) return [];
      const kind: 'anime' | 'movie' | 'tv' = animeKeys.has(rank.key)
        ? 'anime'
        : rank.kind;
      if (buckets[kind] >= 8) return [];
      buckets[kind]++;
      seen.add(normalized);
      return [{ rank, kind, normalized }];
    });
    const matches = [];
    for (let offset = 0; offset < nominations.length; offset += 3) {
      const batch = await Promise.all(
        nominations
          .slice(offset, offset + 3)
          .map(async ({ rank, kind, normalized }) => {
            const existing =
              rank.year &&
              Array.from(index.values()).find(
                (work) =>
                  work.kind === kind &&
                  work.year === rank.year &&
                  [work.title, ...(work.aliases || [])].some(
                    (name) => normalizeHeroTitle(name) === normalized
                  )
              );
            return (
              existing ||
              (await fetchWikidataWork({
                title: rank.title,
                kind,
                year: rank.year,
                doubanId: rank.key.split(':')[1],
              }).catch(() => undefined))
            );
          })
      );
      for (const work of batch) {
        if (!work) continue;
        const stable = index.get(work.qid) || work;
        index.set(work.qid, stable);
        matches.push(stable);
      }
    }
    const toItem = (work: (typeof cc0Works)[number]): HeroItem => ({
      title: work.title,
      year: work.year,
      id: work.qid,
      source: '',
      enabled: true,
      kind: work.kind,
      cover_url: '',
      subtitle: '',
      badge: '',
    });
    const seed = cc0Works.map(toItem);
    const preferred = balancedHero([...matches.map(toItem), ...seed], 6);
    const current = previous.catalog === 'wikidata' ? previous.published : [];
    const published =
      matches.length || !current.length
        ? rotateChart(current, preferred, 6)
        : current;
    await writeSnapshot(cc0IndexPath(), Array.from(index.values()));
    await writeSnapshot(snapshotPath(), {
      catalog: 'wikidata',
      day,
      ranks,
      published,
      publishedDay: day,
      preview: published.map((item) => ({ item, reason: 'Wikidata CC0' })),
    });
    return;
  }
  const doc = await readHero();
  const day = new Date().toISOString().slice(0, 10);
  const publicSnapshot = await readHeroChart();
  const previous = publicSnapshot;
  if (!previous.catalog && previous.day === day) return;
  const allowed = publicHeroSources();
  const preflight = heroPreflight();
  const sites = (await getAvailableApiSites()).filter((site) =>
    allowed.has(site.key)
  );
  const config = await getConfig();
  const apiKey = config.SiteConfig.TMDBApiKey;
  if (!sites.length) return;
  const [
    movies,
    television,
    ratedMovies,
    ratedTelevision,
    animeMovies,
    animeTelevision,
  ] = await Promise.all([
    readRanks('movie'),
    readRanks('tv'),
    readRatedRanks('movie').catch(() => []),
    readRatedRanks('tv').catch(() => []),
    readRatedRanks('movie', true).catch(() => []),
    readRatedRanks('tv', true).catch(() => []),
  ]);
  const rankedLists = [
    movies,
    television,
    ratedMovies,
    ratedTelevision,
    animeMovies,
    animeTelevision,
  ];
  const animeKeys = new Set(
    [...animeMovies, ...animeTelevision].map((row) => row.key)
  );
  const animeWorks = new Set(
    [...animeMovies, ...animeTelevision].map((row) =>
      JSON.stringify([normalizeHeroTitle(row.title), row.year])
    )
  );
  const ranksByKey = new Map(
    [
      ...ratedMovies,
      ...ratedTelevision,
      ...animeMovies,
      ...animeTelevision,
    ].map((row) => [row.key, row])
  );
  for (const row of [...movies, ...television]) {
    const rated = ranksByKey.get(row.key);
    ranksByKey.set(row.key, {
      ...row,
      year: row.year || rated?.year,
      rating: row.rating || rated?.rating || 0,
      anime: animeKeys.has(row.key),
    });
  }
  const ranks = Array.from(ranksByKey.values());
  const catalog = new Map<string, Array<{ row: CatalogRow; source: string }>>();
  function addCatalogRow(row: CatalogRow, source: string) {
    if (
      typeof row.vod_name !== 'string' ||
      !/^\d{4}$/.test(String(row.vod_year)) ||
      !/^[\w-]{1,80}$/.test(String(row.vod_id)) ||
      !hasEpisodes(row) ||
      (!config.SiteConfig.DisableYellowFilter &&
        yellowWords.some((word) => row.type_name?.includes(word)))
    )
      return;
    const title = normalizeHeroTitle(row.vod_name);
    const matches = catalog.get(title) || [];
    if (
      matches.some(
        (entry) =>
          entry.source === source &&
          String(entry.row.vod_id) === String(row.vod_id)
      )
    )
      return;
    matches.push({ row, source });
    catalog.set(title, matches);
  }
  for (let i = 0; i < sites.length; i += 3) {
    const results = await Promise.allSettled(
      sites.slice(i, i + 3).map(async (site) => {
        const url = new URL(site.api);
        url.searchParams.set('ac', 'videolist');
        url.searchParams.set('pg', '1');
        const { list } = parseJsonLosslessIntegers<{ list: CatalogRow[] }>(
          await lookup(url)
        );
        return list.slice(0, 100).map((row) => ({ row, source: site.key }));
      })
    );
    for (const result of results) {
      if (result.status !== 'fulfilled') continue;
      for (const entry of result.value) addCatalogRow(entry.row, entry.source);
    }
  }
  {
    const titles = new Map(
      rankedLists
        .flatMap((list) => list.slice(0, 3))
        .map((row) => [normalizeHeroTitle(row.title), row.title])
    );
    const jobs = sites.flatMap((site) =>
      Array.from(titles).flatMap(([key, title]) =>
        catalog.get(key)?.some((entry) => entry.source === site.key)
          ? []
          : [{ site, key, title }]
      )
    );
    const deadline = Date.now() + 30000;
    for (let i = 0; i < jobs.length && Date.now() < deadline; i += 12) {
      await Promise.allSettled(
        jobs.slice(i, i + 12).map(async ({ site, key, title }) => {
          const url = new URL(site.api);
          url.searchParams.set('ac', 'videolist');
          url.searchParams.set('wd', title);
          const rows = parseJsonLosslessIntegers<{ list: CatalogRow[] }>(
            await lookup(url)
          ).list;
          const exact = rows
            .filter(
              (row) =>
                typeof row.vod_name === 'string' &&
                normalizeHeroTitle(row.vod_name) === key
            )
            .slice(0, 3);
          for (const row of exact) addCatalogRow(row, site.key);
          const ids = exact
            .filter(
              (row) =>
                !hasEpisodes(row) && /^[\w-]{1,80}$/.test(String(row.vod_id))
            )
            .map((row) => row.vod_id);
          if (!ids.length || Date.now() >= deadline) return;
          url.searchParams.delete('wd');
          url.searchParams.set('ids', ids.join(','));
          for (const row of parseJsonLosslessIntegers<{ list: CatalogRow[] }>(
            await lookup(url)
          ).list.slice(0, 3)) {
            if (
              typeof row.vod_name === 'string' &&
              normalizeHeroTitle(row.vod_name) === key
            )
              addCatalogRow(row, site.key);
          }
        })
      );
    }
  }
  const sourceKeys = new Set(sites.map((site) => site.key));
  const visibleManual = (items: HeroItem[]) =>
    items.filter((item) => !item.source || sourceKeys.has(item.source));
  const occupied = new Set(visibleManual(doc.items).map(identity));
  const preview: Suggestion[] = [];
  const remoteSlots = publicSnapshot.published
    .slice(0, 6)
    .filter(
      (item) => sourceKeys.has(item.source) && publicImageUrl(item.cover_url)
    ).length;
  const yesterday = new Date(Date.parse(day) - 86400000)
    .toISOString()
    .slice(0, 10);
  const ranked = orderChart(
    ranks,
    previous?.day === yesterday ? previous.ranks : []
  )
    .filter(
      (rank) =>
        !occupied.has(normalizeHeroTitle(rank.title)) &&
        catalog.has(normalizeHeroTitle(rank.title))
    )
    .map((rank) => {
      const year =
        (preflight && Number(rank.year)) ||
        Math.max(
          ...(catalog.get(normalizeHeroTitle(rank.title)) || []).map((entry) =>
            Number(entry.row.vod_year)
          )
        );
      const age = Math.max(0, Number(day.slice(0, 4)) - year);
      return { ...rank, score: rank.score + Math.max(-140, 28 - age * 14) };
    })
    .sort((a, b) => b.score - a.score);
  for (let i = 0; i < Math.min(48, ranked.length); i += 3) {
    const candidates = await Promise.all(
      ranked.slice(i, i + 3).map(async (rank) => {
        const matches = catalog.get(normalizeHeroTitle(rank.title)) || [];
        const eligible = matches.filter(
          ({ row }) => !rank.year || String(row.vod_year) === String(rank.year)
        );
        const years = new Set(eligible.map(({ row }) => String(row.vod_year)));
        if (years.size !== 1) return;
        const year = String(eligible[0].row.vod_year);
        const cover = apiKey
          ? await findCover(rank, year, apiKey).catch(() => '')
          : '';
        // Targeted CMS searches finish out of order. Keep configured source
        // priority for both the first attempt and the exact-work fallback.
        if (preflight)
          eligible.sort(
            (a, b) =>
              sites.findIndex((site) => site.key === a.source) -
              sites.findIndex((site) => site.key === b.source)
          );
        const choices = eligible.flatMap(({ row, source }): Suggestion[] => {
          const fallback = publicImageUrl(row.vod_pic);
          if (!cover && !fallback) return [];
          return [
            {
              item: {
                title: rank.title,
                year,
                source,
                id: String(row.vod_id),
                cover_url: preflight ? fallback : cover || fallback,
                image_fit: cover && !preflight ? 'backdrop' : 'poster',
                kind:
                  rank.anime ||
                  animeWorks.has(
                    JSON.stringify([normalizeHeroTitle(rank.title), year])
                  ) ||
                  /动画|动漫|番剧/.test(row.type_name || '')
                    ? 'anime'
                    : rank.kind,
                enabled: true,
                badge: rank.rated ? '豆瓣高分' : '豆瓣热门',
                subtitle: '',
              },
              reason: rank.reason,
              category: row.type_name,
            },
          ];
        });
        return { choices, cover };
      })
    );
    for (const candidate of candidates) {
      if (!candidate?.choices.length) continue;
      const { choices, cover } = candidate;
      const key = identity(choices[0].item);
      if (occupied.has(key)) continue;
      if (preflight) {
        const urls = choices.flatMap((row) =>
          row.item.cover_url
            ? [{ row, href: row.item.cover_url, poster: true }]
            : []
        );
        if (cover)
          urls.unshift({ row: choices[0], href: cover, poster: false });
        const selected = await preflight(
          urls,
          remoteSlots,
          workKey(choices[0].item)
        );
        if (!selected) continue;
        const { row, poster } = selected.choice;
        preview.push({
          ...row,
          item: {
            ...row.item,
            cover_url: selected.cover,
            image_fit: poster ? 'poster' : 'backdrop',
          },
        });
      } else {
        preview.push(...choices);
      }
      occupied.add(key);
    }
  }
  if (!preview.length) return;
  const latest = await readHero();
  const publicManual = visibleManual(latest.items);
  const manual = new Set(publicManual.map(identity));
  const pins = publicManual.filter((item) => item.enabled);
  const keep = (item: HeroItem) =>
    sourceKeys.has(item.source) && !manual.has(identity(item));
  const limit = Math.max(0, 6 - pins.length);
  const snapshot: Snapshot = {
    day,
    ranks,
    preview,
    published: publicSnapshot.published,
    publishedDay: publicSnapshot.publishedDay,
  };
  if (latest.autoPublish && publicSnapshot.publishedDay !== day) {
    const current = publicSnapshot.published.filter(keep);
    const preferred = balancedHero(
      preview.map((row) => row.item).filter(keep),
      limit,
      pins
    );
    const retained: HeroItem[] = [];
    let changes = 2;
    if (preflight) {
      // Rotation keeps old objects by title. Refresh the artwork in place only
      // for the same year, and never carry an unchecked remote URL forward.
      for (const item of current.slice(0, limit)) {
        const fresh = preview.find(
          ({ item: next }) =>
            identity(item) === identity(next) &&
            item.year === next.year &&
            keep(next)
        );
        if (fresh) {
          retained.push(fresh.item);
          continue;
        }
        // A different year is an incoming work and consumes a rotation slot.
        const remake = preferred.find(
          (next) => identity(next) === identity(item)
        );
        if (remake && changes) {
          retained.push(remake);
          changes--;
          continue;
        }
        if (await intactCover(item)) {
          retained.push(item);
          continue;
        }
        const href = publicImageUrl(item.cover_url);
        if (!href) continue;
        const migrated = await preflight(
          [{ href, poster: item.image_fit === 'poster' }],
          0,
          workKey(item)
        );
        if (migrated) retained.push({ ...item, cover_url: migrated.cover });
      }
    }
    snapshot.published = rotateChart(
      preflight ? retained : current,
      preferred,
      limit,
      !!publicSnapshot.publishedDay || (!!preflight && current.length > 0),
      changes
    );
    // A partial preflight must not shrink a visible chart, including on
    // migration from remote URLs. Leave the day unchanged so cron can retry.
    if (
      preflight &&
      snapshot.published.length < Math.min(current.length, limit)
    )
      return;
    snapshot.publishedDay = day;
  }
  await writeSnapshot(snapshotPath(), snapshot);
}

async function writeSnapshot(destination: string, snapshot: unknown) {
  await mkdir(heroDir, { recursive: true });
  const staging = path.join(heroDir, randomUUID());
  await writeFile(staging, JSON.stringify(snapshot), { mode: 0o600 });
  await rename(staging, destination);
}

function workKey(item: HeroItem) {
  return JSON.stringify([identity(item), item.year]);
}

async function intactCover(item: HeroItem) {
  const id = /^\/api\/home-hero\/image\/([a-f0-9]{64})$/.exec(
    item.cover_url
  )?.[1];
  if (!id) return false;
  const bytes = await readFile(path.join(heroDir, id)).catch(() => null);
  return !!bytes && digest(bytes) === id;
}
