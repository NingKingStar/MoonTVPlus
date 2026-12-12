import { NextRequest, NextResponse } from 'next/server';

import { authorized } from '@/lib/home-hero';
import {
  encodeHeroImage,
  maxHeroBytes,
  storeHeroImage,
} from '@/lib/home-hero-image';

export async function POST(req: NextRequest) {
  if (!(await authorized(req))) return new Response(null, { status: 403 });
  const length = Number(req.headers.get('content-length'));
  if (!length || length > maxHeroBytes)
    return new Response(null, { status: 413 });
  let image;
  try {
    image = await encodeHeroImage(Buffer.from(await req.arrayBuffer()));
  } catch {
    return new Response(null, { status: 400 });
  }
  return NextResponse.json({ url: await storeHeroImage(image) });
}
