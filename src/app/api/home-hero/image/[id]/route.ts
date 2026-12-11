import { readFile } from 'fs/promises';
import path from 'path';
import { heroDir } from '@/lib/home-hero';
export async function GET(
  _req: Request,
  { params }: { params: { id: string } }
) {
  if (!/^[a-f0-9]{64}$/.test(params.id))
    return new Response(null, { status: 404 });
  try {
    return new Response(
      new Uint8Array(await readFile(path.join(heroDir, params.id))),
      {
        headers: {
          'Content-Type': 'image/webp',
          'Cache-Control': 'public, max-age=31536000, immutable',
          'X-Content-Type-Options': 'nosniff',
        },
      }
    );
  } catch {
    return new Response(null, { status: 404 });
  }
}
