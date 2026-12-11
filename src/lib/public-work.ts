import { createHash } from 'crypto';

export function publicWorkId(title: string, year: string) {
  const name = title.normalize('NFKC').replace(/\s+/g, '').toLowerCase();
  return createHash('sha256')
    .update(JSON.stringify([name, year.trim()]))
    .digest('hex');
}

export function publicImageUrl(value: unknown) {
  if (typeof value !== 'string' || value.length > 2048) return '';
  try {
    const url = new URL(value);
    return url.protocol === 'https:' &&
      !url.username &&
      !url.password &&
      !url.search &&
      !url.hash
      ? url.href
      : '';
  } catch {
    return '';
  }
}
