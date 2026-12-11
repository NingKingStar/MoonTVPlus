import { publicWorkId } from './public-work';
import { readFile } from 'fs/promises';
import path from 'path';
import { heroDir } from './home-hero';

export const cc0CatalogEnabled = () =>
  process.env.HOME_HERO_CC0_CATALOG === '1';
export const catalogKinds = { movie: '电影', tv: '电视剧', anime: '动漫' };

export interface CC0Work {
  qid: string;
  title: string;
  english: string;
  year: string;
  kind: keyof typeof catalogKinds;
  season?: number;
  episode_count?: number;
  aliases?: string[];
}

export const cc0Works: readonly CC0Work[] = [
  {
    qid: 'Q57966215',
    title: '流浪地球',
    english: 'The Wandering Earth',
    year: '2019',
    kind: 'movie',
  },
  {
    qid: 'Q108659445',
    title: '流浪地球2',
    english: 'The Wandering Earth II',
    year: '2023',
    kind: 'movie',
  },
  {
    qid: 'Q109788700',
    title: '三体',
    english: 'Three-Body',
    year: '2023',
    kind: 'tv',
    season: 1,
    episode_count: 30,
  },
  {
    qid: 'Q110622646',
    title: '开端',
    english: 'Reset',
    year: '2022',
    kind: 'tv',
  },
  {
    qid: 'Q63350570',
    title: '鬼灭之刃',
    english: 'Demon Slayer',
    year: '2019',
    kind: 'anime',
    season: 1,
    episode_count: 26,
  },
  {
    qid: 'Q115792176',
    title: '葬送的芙莉莲',
    english: 'Frieren',
    year: '2023',
    kind: 'anime',
    season: 1,
    episode_count: 28,
  },
];

const initialIndex: CC0Work[] = [
  {
    qid: 'Q25188',
    title: '盗梦空间',
    english: 'Inception',
    year: '2010',
    kind: 'movie',
    aliases: ['全面启动', '潛行凶間'],
  },
];

export const cc0IndexPath = () => path.join(heroDir, 'cc0-index.json');

export async function readCC0Index() {
  let saved: CC0Work[] = [];
  try {
    saved = JSON.parse(await readFile(cc0IndexPath(), 'utf8'));
  } catch (error) {
    if ((error as NodeJS.ErrnoException).code !== 'ENOENT') throw error;
  }
  return Array.from(
    new Map(
      [...saved, ...cc0Works, ...initialIndex].map((work) => [work.qid, work])
    ).values()
  );
}

export function cc0WorkId(work: CC0Work) {
  return publicWorkId(work.title, work.year);
}

export function cc0Dto(work: CC0Work, origin: string) {
  const count = work.episode_count;
  const episode_numbers =
    work.kind !== 'movie' &&
    count &&
    Number.isInteger(count) &&
    count > 0 &&
    count <= 1000
      ? Array.from({ length: count }, (_, index) => index + 1)
      : [];
  return {
    id: work.qid,
    work_id: cc0WorkId(work),
    title: work.title,
    year: work.year,
    aliases: work.aliases,
    kind: work.kind,
    season: work.season,
    episode_count: work.episode_count,
    source: 'wikidata',
    source_name: 'Wikidata',
    type_name: catalogKinds[work.kind],
    vod_remarks: '',
    desc:
      work.year +
      ' 年' +
      catalogKinds[work.kind] +
      '。英文片名 ' +
      work.english +
      '。',
    poster: new URL('/api/guest-catalog/cover/' + work.qid, origin).href,
    episode_numbers,
    episodes_titles: episode_numbers.map((number) => '第 ' + number + ' 集'),
  };
}
