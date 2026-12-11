export interface HeroItem {
  title: string;
  subtitle: string;
  badge: string;
  cover_url: string;
  source: string;
  id: string;
  enabled: boolean;
  year?: string;
  image_fit?: 'backdrop' | 'poster';
  kind?: 'movie' | 'tv' | 'anime';
}
export interface HeroDocument {
  items: HeroItem[];
  autoFill: boolean;
  autoPublish?: boolean;
}
