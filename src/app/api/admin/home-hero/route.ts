import { NextRequest, NextResponse } from 'next/server';
import {
  authorized,
  cleanItem,
  digest,
  readHero,
  saveHero,
} from '@/lib/home-hero';
import { getConfig } from '@/lib/config';
import { readHeroChart } from '@/lib/home-hero-ranking';
export const dynamic = 'force-dynamic';
export async function GET(req: NextRequest) {
  if (!(await authorized(req))) return new Response(null, { status: 403 });
  const doc = await readHero();
  const chart = await readHeroChart();
  return NextResponse.json(
    {
      ...doc,
      chart: {day:chart.day, preview:chart.preview, published:chart.published},
      revision: digest(JSON.stringify(doc)),
      tmdb: !!(await getConfig()).SiteConfig.TMDBApiKey,
    },
    { headers: { 'Cache-Control': 'private, no-store' } }
  );
}
export async function POST(req: NextRequest) {
  if (!(await authorized(req))) return new Response(null, { status: 403 });
  let doc, revision;
  try {
    const body = await req.json();
    if (
      !Array.isArray(body.items) ||
      body.items.length > 12 ||
      typeof body.autoFill !== 'boolean' ||
      (body.autoPublish !== undefined && typeof body.autoPublish !== 'boolean') ||
      typeof body.revision !== 'string'
    )
      throw Error();
    doc = { items: body.items.map(cleanItem), autoFill: body.autoFill, autoPublish: body.autoPublish === true };
    revision = body.revision;
  } catch {
    return new Response(null, { status: 400 });
  }
  if (!(await saveHero(doc, revision)))
    return new Response(null, { status: 409 });
  return NextResponse.json({ revision: digest(JSON.stringify(doc)) });
}
