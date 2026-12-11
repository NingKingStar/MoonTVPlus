import type { NextRequest } from 'next/server';

import { getAvailableApiSites } from './config';
import {
  cc0CatalogEnabled,
  cc0Dto,
  cc0Works,
  readCC0Index,
} from './cc0-catalog';
import { cleanItem, readHero } from './home-hero';
import {
  normalizeHeroTitle,
  publicHeroSources,
  readHeroChart,
} from './home-hero-ranking';
import { publicImageUrl, publicWorkId } from './public-work';

export async function sharedHomeHero(request: NextRequest) {
  if (cc0CatalogEnabled()) {
    const chart = await readHeroChart();
    const ranked = chart.catalog === 'wikidata' ? chart.published : [];
    const index = new Map(
      (await readCC0Index()).map((work) => [work.qid, work])
    );
    const origin =
      process.env.HOME_HERO_PUBLIC_ORIGIN || request.nextUrl.origin;
    const items = Array.from(
      new Set([
        ...ranked.map((item) => item.id),
        ...cc0Works.map((work) => work.qid),
      ])
    )
      .flatMap((qid) => index.get(qid) || [])
      .slice(0, 6)
      .map((work) => {
        const row = cc0Dto(work, origin);
        return {
          id: row.work_id,
          work_id: row.work_id,
          title: row.title,
          year: row.year,
          source: '',
          enabled: true,
          kind: row.kind,
          cover_url: row.poster,
          image_fit: 'backdrop',
          badge: '公开资料',
          subtitle: '',
        };
      });
    return request.nextUrl.searchParams.get('format') === 'items'
      ? { items }
      : items;
  }
  const [doc, chart, sites] = await Promise.all([
    readHero(),
    readHeroChart(),
    getAvailableApiSites(),
  ]);
  const enabled = new Set(sites.map((site) => site.key));
  const approved = publicHeroSources();
  const allowed = (source: string) =>
    !source || (approved.has(source) && enabled.has(source));
  const manual = new Set(
    doc.items
      .filter((row) => allowed(row.source))
      .map((row) => normalizeHeroTitle(row.title))
  );
  const candidates = [
    ...doc.items,
    ...(doc.autoPublish
      ? chart.published.filter(
          (row) => !manual.has(normalizeHeroTitle(row.title))
        )
      : []),
  ];
  const origin = process.env.HOME_HERO_PUBLIC_ORIGIN || request.nextUrl.origin;
  const seen = new Set<string>();
  const items = candidates
    .flatMap((raw) => {
      const item = cleanItem(raw);
      if (!item.enabled || !allowed(item.source)) return [];
      const name = normalizeHeroTitle(item.title);
      if (seen.has(name)) return [];
      seen.add(name);
      const id = publicWorkId(item.title, item.year || '');
      const cover_url = item.cover_url.startsWith('/')
        ? new URL(item.cover_url, origin).href
        : publicImageUrl(item.cover_url);
      return [{ ...item, id, work_id: id, source: '', cover_url }];
    })
    .slice(0, 6);
  return request.nextUrl.searchParams.get('format') === 'items'
    ? { items }
    : items;
}
