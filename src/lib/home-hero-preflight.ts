import { Resolver } from 'dns/promises';
import { get } from 'https';
import { BlockList, isIPv4 } from 'net';

import {
  encodeHeroImage,
  maxHeroBytes,
  storeHeroImage,
} from './home-hero-image';

// IPv4 only. Never hand the hostname back to a second resolver at connect time.
const special = new BlockList();
for (const cidr of [
  '0.0.0.0/8',
  '10.0.0.0/8',
  '100.64.0.0/10',
  '127.0.0.0/8',
  '169.254.0.0/16',
  '172.16.0.0/12',
  '192.0.0.0/24',
  '192.0.2.0/24',
  '192.31.196.0/24',
  '192.52.193.0/24',
  '192.88.99.0/24',
  '192.168.0.0/16',
  '192.175.48.0/24',
  '198.18.0.0/15',
  '198.51.100.0/24',
  '203.0.113.0/24',
  '224.0.0.0/3',
]) {
  const [address, prefix] = cidr.split('/');
  special.addSubnet(address, Number(prefix));
}

async function download(url: URL, stopped: Set<string>, timeout: number) {
  const resolver = new Resolver({ timeout: 1500, tries: 1 });
  const signal = AbortSignal.timeout(timeout);
  signal.addEventListener('abort', () => resolver.cancel(), { once: true });
  const addresses = await resolver.resolve4(url.hostname);
  if (
    !addresses.length ||
    addresses.some((ip) => !isIPv4(ip) || special.check(ip))
  )
    throw Error();

  return new Promise<Buffer>((resolve, reject) => {
    const request = get(
      {
        hostname: addresses[0],
        servername: url.hostname,
        headers: { Host: url.hostname },
        path: url.pathname,
        rejectUnauthorized: true,
        agent: false,
        signal,
      },
      (response) => {
        const status = response.statusCode || 0;
        if ([401, 403, 418, 429].includes(status)) stopped.add(url.hostname);
        response.on('error', reject);
        if (
          status !== 200 ||
          Number(response.headers['content-length']) > maxHeroBytes
        ) {
          response.destroy();
          reject(Error());
          return;
        }
        const chunks: Buffer[] = [];
        let size = 0;
        response.on('data', (chunk: Buffer) => {
          size += chunk.length;
          if (size > maxHeroBytes) response.destroy(Error());
          else chunks.push(chunk);
        });
        response.once('end', () => resolve(Buffer.concat(chunks)));
      }
    );
    request.once('error', reject);
  });
}

export function heroPreflight() {
  const hosts = process.env.HOME_HERO_IMAGE_HOSTS;
  if (!hosts) return;
  const allowed = new Set(
    hosts
      .toLowerCase()
      .split(',')
      .map((host) => host.trim())
  );
  const stopped = new Set<string>();
  const attempts = new Map<string, Set<string>>();
  let remaining = 24;
  let deadline = 0;

  // Called serially in chart order, so a denial also stops subsequent works.
  return async function select<T extends { href: string; poster: boolean }>(
    choices: T[],
    reserve = 0,
    work?: string
  ) {
    if (!deadline) deadline = Date.now() + 30000;
    const tried = (work && attempts.get(work)) || new Set<string>();
    if (work) attempts.set(work, tried);
    for (const choice of choices) {
      const url = new URL(choice.href);
      const host = url.hostname;
      if (
        !allowed.has(host) ||
        stopped.has(host) ||
        tried.has(host) ||
        !/^[a-z0-9.-]+\.[a-z]{2,}$/.test(host) ||
        /(?:^|\.)(localhost|local|internal|home\.arpa)$/.test(host) ||
        url.protocol !== 'https:' ||
        url.port ||
        url.username ||
        url.password ||
        /[?#]/.test(url.href)
      )
        continue;
      const timeout = Math.min(3500, deadline - Date.now());
      if (timeout <= 0 || remaining <= reserve || tried.size >= 2) break;
      tried.add(host);
      remaining--;
      try {
        const bytes = await download(url, stopped, timeout);
        const image = await encodeHeroImage(bytes, choice.poster);
        return { choice, cover: await storeHeroImage(image) };
      } catch {
        // Unreachable, rejected, oversized or undecodable. Never publish the URL.
      }
    }
  };
}
