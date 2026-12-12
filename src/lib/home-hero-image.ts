import { randomUUID } from 'crypto';
import { mkdir, rename, writeFile } from 'fs/promises';
import path from 'path';

import { digest, heroDir } from './home-hero';

export const maxHeroBytes = 8 * 1024 * 1024;

export async function encodeHeroImage(bytes: Buffer, poster = false) {
  if (!bytes.length || bytes.length > maxHeroBytes) throw Error();
  const { default: sharp } = await import('sharp');
  const input = sharp(bytes, { limitInputPixels: 32000000 });
  const { format } = await input.metadata();
  if (!format || !['jpeg', 'png', 'webp'].includes(format)) throw Error();
  return input
    .rotate()
    .resize(
      poster
        ? { width: 720, height: 1280, fit: 'inside' }
        : { width: 1280, height: 720 }
    )
    .webp()
    .toBuffer();
}

export async function storeHeroImage(image: Buffer) {
  const id = digest(image);
  await mkdir(heroDir, { recursive: true });
  const staging = path.join(heroDir, randomUUID());
  await writeFile(staging, image, { mode: 0o600 });
  await rename(staging, path.join(heroDir, id));
  return '/api/home-hero/image/' + id;
}
