import { NextRequest, NextResponse } from 'next/server';
import { mkdir, writeFile } from 'fs/promises';
import path from 'path';
import sharp from 'sharp';
import { authorized, digest, heroDir } from '@/lib/home-hero';
export async function POST(req: NextRequest) {
  if (!(await authorized(req))) return new Response(null, { status: 403 });
  const length = Number(req.headers.get('content-length'));
  if (!length || length > 8 * 1024 * 1024)
    return new Response(null, { status: 413 });
  let image;
  try {
    const bytes = Buffer.from(await req.arrayBuffer());
    if (bytes.length > 8 * 1024 * 1024) throw Error();
    const input = sharp(bytes, { limitInputPixels: 32000000 });
    if (
      !['jpeg', 'png', 'webp'].includes((await input.metadata()).format || '')
    )
      throw Error();
    image = await input
      .rotate()
      .resize({ width: 1280, height: 720 })
      .webp()
      .toBuffer();
  } catch {
    return new Response(null, { status: 400 });
  }
  const id = digest(image);
  await mkdir(heroDir, { recursive: true });
  await writeFile(path.join(heroDir, id), image);
  return NextResponse.json({ url: '/api/home-hero/image/' + id });
}
