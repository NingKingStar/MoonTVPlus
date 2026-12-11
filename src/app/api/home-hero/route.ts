import { NextRequest, NextResponse } from 'next/server';

import { sharedHomeHero } from '@/lib/shared-home-hero';

export const dynamic = 'force-dynamic';

export async function GET(request: NextRequest) {
  return NextResponse.json(await sharedHomeHero(request), {
    headers: { 'Cache-Control': 'public, max-age=0, must-revalidate' },
  });
}
