import sharp from 'sharp';
import { cc0CatalogEnabled, readCC0Index } from '@/lib/cc0-catalog';

export async function GET(
  _request: Request,
  { params }: { params: { qid: string } }
) {
  if (!cc0CatalogEnabled()) return new Response(null, { status: 404 });
  const work = (await readCC0Index()).find((item) => item.qid === params.qid);
  if (!work) return new Response(null, { status: 404 });
  const title = work.english.replace(
    /[&<>"']/g,
    (value) =>
      ({
        '&': '&amp;',
        '<': '&lt;',
        '>': '&gt;',
        '"': '&quot;',
        "'": '&apos;',
      }[value] || '')
  );
  const color = { movie: '#16344b', tv: '#46305b', anime: '#19534d' }[
    work.kind
  ];
  const art = `<svg xmlns="http://www.w3.org/2000/svg" width="1280" height="720">
    <rect width="1280" height="720" fill="${color}"/>
    <circle cx="1040" cy="200" r="320" fill="#ffffff" opacity=".12"/>
    <path d="M720 720L1280 100V720Z" fill="#ffffff" opacity=".08"/>
    <text x="88" y="514" font-family="sans-serif" font-size="60" fill="white">${title}</text>
    <text x="92" y="579" font-family="sans-serif" font-size="30" fill="white">${work.year}</text>
  </svg>`;
  const image = await sharp(Buffer.from(art)).png().toBuffer();
  return new Response(new Uint8Array(image), {
    headers: {
      'Content-Type': 'image/png',
      'Cache-Control': 'public, max-age=3600',
      'X-Content-Type-Options': 'nosniff',
    },
  });
}
