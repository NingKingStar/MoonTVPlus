import { createHash, createPrivateKey, createPublicKey, sign } from 'node:crypto';
import { createReadStream, readFileSync, statSync, writeFileSync } from 'node:fs';
import { basename, join } from 'node:path';
import { execFileSync } from 'node:child_process';

const [version, archive, output] = process.argv.slice(2);
if (!/^(0|[1-9]\d*)\.(0|[1-9]\d*)\.(0|[1-9]\d*)$/.test(version || '') || !archive || !output) {
  throw new Error('Usage: node prepare-windows-feed.mjs VERSION ARCHIVE EXISTING_STAGING_DIRECTORY');
}
const filename = `MoonTVPlus-${version}-Windows-x64-portable.zip`;
if (basename(archive) !== filename) throw new Error('Incorrect archive filename');
const info = statSync(archive);
if (!info.isFile() || !info.size || info.size > 512 * 1024 * 1024) throw new Error('Incorrect archive size');
function signingKey() {
  if (process.env.MOONTV_UPDATE_SIGNING_KEY_FILE) {
    return createPrivateKey(readFileSync(process.env.MOONTV_UPDATE_SIGNING_KEY_FILE));
  }
  const command = `$ErrorActionPreference='Stop'; Add-Type -AssemblyName System.Security;
$path=Join-Path $env:LOCALAPPDATA 'MoonTVPlus-ReleaseSigning/windows-ed25519.dpapi';
$bytes=[Security.Cryptography.ProtectedData]::Unprotect([IO.File]::ReadAllBytes($path),$null,'CurrentUser');
try {[Console]::OpenStandardOutput().Write($bytes,0,$bytes.Length)} finally {[Array]::Clear($bytes,0,$bytes.Length)}`;
  const raw = execFileSync('powershell.exe', ['-NoProfile', '-Command', command], { stdio: ['ignore', 'pipe', 'pipe'] });
  try {
    return createPrivateKey({ key: raw, format: 'der', type: 'pkcs8' });
  } finally {
    raw.fill(0);
  }
}
const privateKey = signingKey();
const rawPublic = createPublicKey(privateKey).export({ format: 'der', type: 'spki' }).subarray(-32);
const expectedKey = process.env.MOONTV_UPDATE_PUBLIC_KEY
  || readFileSync(new URL('../keys/windows-update-public.txt', import.meta.url), 'utf8').trim();
if (privateKey.asymmetricKeyType !== 'ed25519' || rawPublic.toString('base64') !== expectedKey) {
  throw new Error('Windows signing key does not match the configured channel key');
}
const digest = createHash('sha256');
for await (const chunk of createReadStream(archive)) digest.update(chunk);
const manifest = Buffer.from(JSON.stringify({
  id: 'org.moontvplus.desktop-nsh.appearance-trial',
  version,
  platforms: {
    'windows-x86_64': {
      url: `https://github.com/NingKingStar/MoonTVPlus/releases/download/windows-nsh-v${version}/${filename}`,
      size: info.size,
      sha256: digest.digest('hex'),
    },
  },
}) + '\n');
const signature = sign(null, Buffer.concat([Buffer.from('nsh-updater-manifest\0'), manifest]), privateKey);
writeFileSync(join(output, 'latest.json'), manifest, { flag: 'wx' });
writeFileSync(join(output, 'latest.json.sig'), signature.toString('base64') + '\n', { flag: 'wx' });
