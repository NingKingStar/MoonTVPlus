import { NextRequest, NextResponse } from 'next/server';

import { getAuthInfoFromCookie } from '@/lib/auth';
import { db } from '@/lib/db';
import { local } from '@/lib/home-hero';
import { sharedHomeHero } from '@/lib/shared-home-hero';

export const dynamic = 'force-dynamic';
const headers = { 'Cache-Control': 'private, no-store' };

export async function GET(request: NextRequest) {
  const auth = getAuthInfoFromCookie(request);
  if (!auth?.username) return new Response(null, { status: 401, headers });
  if (!local() && auth.username !== process.env.USERNAME) {
    const account = await db.getUserInfoV2(auth.username);
    if (!account || account.banned)
      return new Response(null, { status: 401, headers });
  }

  return NextResponse.json(await sharedHomeHero(request), { headers });
}
