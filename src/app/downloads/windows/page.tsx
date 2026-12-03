import { createPublicKey, verify } from 'node:crypto';
import { readFile } from 'node:fs/promises';
import { join } from 'node:path';

export const dynamic = 'force-dynamic';

const CHANNEL = 'org.moontvplus.desktop-nsh.appearance-trial';

async function windowsRelease() {
  const key = Buffer.from(process.env.MOONTV_UPDATE_PUBLIC_KEY || '', 'base64');
  if (key.length !== 32) return null;
  try {
    const directory = join(process.cwd(), 'public', 'downloads', 'windows');
    const [manifest, signed] = await Promise.all([
      readFile(join(directory, 'latest.json')),
      readFile(join(directory, 'latest.json.sig'), 'utf8'),
    ]);
    if (manifest.length > 65536 || signed.length > 256) return null;
    const der = Buffer.concat([Buffer.from('302a300506032b6570032100', 'hex'), key]);
    const publicKey = createPublicKey({ key: der, format: 'der', type: 'spki' });
    if (!verify(null, Buffer.concat([Buffer.from('nsh-updater-manifest\0'), manifest]), publicKey, Buffer.from(signed, 'base64'))) return null;
    const data = JSON.parse(manifest.toString('utf8'));
    const version: unknown = data.version;
    if (data.id !== CHANNEL || typeof version !== 'string' || !/^(0|[1-9]\d*)\.(0|[1-9]\d*)\.(0|[1-9]\d*)$/.test(version)) return null;
    const asset = data.platforms?.['windows-x86_64'];
    const expectedUrl = `https://github.com/NingKingStar/MoonTVPlus/releases/download/windows-nsh-v${version}/MoonTVPlus-${version}-Windows-x64-portable.zip`;
    if (asset?.url !== expectedUrl || !/^[0-9a-f]{64}$/i.test(asset.sha256) || !Number.isSafeInteger(asset.size) || asset.size <= 0 || asset.size > 512 * 1024 * 1024) return null;
    return { version, url: expectedUrl, hash: String(asset.sha256), size: Number(asset.size) };
  } catch {
    return null;
  }
}

export default async function WindowsDownloads() {
  const release = await windowsRelease();
  return (
    <main className="mx-auto max-w-2xl space-y-5 px-6 py-16">
      <h1 className="text-3xl font-bold">MoonTVPlus for Windows</h1>
      {release ? (
        <section className="space-y-4">
          <p>Windows x64 · {release.version} · {(release.size / 1048576).toFixed(1)} MiB</p>
          <a className="inline-block rounded-lg bg-violet-700 px-4 py-2 font-semibold text-white" href={release.url}>下载 Windows 便携安装包</a>
          <p>完整解压到新目录，关闭旧版，再运行其中的 moontvplus.exe。原有本机设置和账号资料会继续使用。</p>
          <p>SHA-256 <code className="break-all">{release.hash}</code></p>
        </section>
      ) : <p>当前没有可验证的 Windows 发行包。</p>}
    </main>
  );
}
