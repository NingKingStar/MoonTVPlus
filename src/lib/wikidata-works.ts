import type { CC0Work } from './cc0-catalog';

type Label = { value: string };
type Statement = {
  rank?: string;
  mainsnak?: { datavalue?: { value?: unknown } };
};
type Entity = {
  id: string;
  labels?: Record<string, Label>;
  aliases?: Record<string, Label[]>;
  claims?: Record<string, Statement[]>;
};
export type WorkQuery = {
  title: string;
  kind: CC0Work['kind'];
  year?: string;
  doubanId?: string;
};

const classIds = {
  movie: new Set(['Q11424']),
  tv: new Set(['Q5398426', 'Q21191270']),
  anime: new Set([
    'Q63952888',
    'Q581714',
    'Q20650540',
    'Q100269041',
    'Q136438882',
    'Q136465905',
  ]),
};
const languages = ['zh', 'zh-hans', 'zh-hant', 'en', 'ja'];
export const normalizedCatalogTitle = (name: string) =>
  name.normalize('NFKC').replace(/\s+/g, '').toLowerCase();

function values(entity: Entity, property: string) {
  return (entity.claims?.[property] || []).flatMap((statement) =>
    statement.rank === 'deprecated'
      ? []
      : [statement.mainsnak?.datavalue?.value]
  );
}

function asWork(entity: Entity, query: WorkQuery): CC0Work | undefined {
  if (!/^Q[1-9]\d{0,14}$/.test(entity.id)) return;
  const labels = languages
    .flatMap((code) => [
      entity.labels?.[code],
      ...(entity.aliases?.[code] || []),
    ])
    .flatMap((label) =>
      typeof label?.value === 'string' && label.value.length <= 120
        ? [label.value.trim()]
        : []
    );
  if (
    !labels.some(
      (label) =>
        normalizedCatalogTitle(label) === normalizedCatalogTitle(query.title)
    )
  )
    return;
  const classes = values(entity, 'P31').flatMap((value) =>
    value &&
    typeof value === 'object' &&
    'id' in value &&
    typeof value.id === 'string'
      ? [value.id]
      : []
  );
  const kind = (['anime', 'movie', 'tv'] as const).find((candidate) =>
    classes.some((id) => classIds[candidate].has(id))
  );
  if (!kind || kind !== query.kind) return;
  const dates = values(
    entity,
    kind === 'movie' || classes.includes('Q20650540') ? 'P577' : 'P580'
  );
  const years = dates
    .flatMap((value) =>
      value &&
      typeof value === 'object' &&
      'time' in value &&
      typeof value.time === 'string' &&
      /^\+\d{4}-/.test(value.time) &&
      'precision' in value &&
      Number(value.precision) >= 9
        ? [value.time.slice(1, 5)]
        : []
    )
    .sort();
  if (
    !years.length ||
    (query.year && years[0] !== query.year) ||
    (!query.year &&
      (!query.doubanId || !values(entity, 'P4529').includes(query.doubanId)))
  )
    return;
  const ordinal = values(entity, 'P1545').find(
    (value) => typeof value === 'string' && /^[1-9]\d?$/.test(value)
  );
  const count = values(entity, 'P1113')
    .flatMap((value) =>
      value && typeof value === 'object' && 'amount' in value
        ? [Number(value.amount)]
        : []
    )
    .filter((value) => Number.isInteger(value) && value > 0 && value <= 1000);
  const season =
    classes.includes('Q100269041') && ordinal ? Number(ordinal) : undefined;
  return {
    qid: entity.id,
    title: query.title,
    year: years[0],
    kind,
    aliases: Array.from(new Set(labels)).slice(0, 24),
    english: entity.labels?.en?.value?.trim().slice(0, 100) || query.title,
    season,
    episode_count: season && count.length === 1 ? count[0] : undefined,
  };
}

async function wiki<T>(
  args: Record<string, string>,
  signal: AbortSignal
): Promise<T> {
  const url = new URL('https://www.wikidata.org/w/api.php');
  url.search = new URLSearchParams({
    ...args,
    format: 'json',
    maxlag: '5',
  }).toString();
  const response = await fetch(url, {
    signal,
    redirect: 'error',
    cache: 'no-store',
    headers: {
      'User-Agent':
        'MoonTVPlusCatalog/1.0 (https://github.com/NingKingStar/MoonTVPlus)',
      Accept: 'application/json',
    },
  });
  if (!response.ok) throw Error('Wikidata returned ' + response.status);
  const body = await response.json();
  if (body.error) throw Error('Wikidata request unavailable');
  return body;
}

export async function fetchWikidataWork(query: WorkQuery) {
  const signal = AbortSignal.timeout(4500);
  const language = /[\p{Script=Han}]/u.test(query.title) ? 'zh' : 'en';
  const search = await wiki<{ search: Array<{ id: string }> }>(
    {
      action: 'wbsearchentities',
      search: query.title,
      language,
      limit: '6',
      type: 'item',
    },
    signal
  );
  const ids = search.search
    .map((row) => row.id)
    .filter((id) => /^Q[1-9]\d{0,14}$/.test(id))
    .slice(0, 6);
  if (!ids.length) return;
  const records = await wiki<{ entities: Record<string, Entity> }>(
    {
      action: 'wbgetentities',
      ids: ids.join('|'),
      props: 'labels|aliases|claims',
      languages: languages.join('|'),
    },
    signal
  );
  const matches = Object.values(records.entities).flatMap((row) => {
    const work = asWork(row, query);
    return work ? [work] : [];
  });
  if (matches.length === 1) return matches[0];
}
