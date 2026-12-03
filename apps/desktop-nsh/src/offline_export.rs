use super::*;
use std::io::{Seek, SeekFrom};
use windows::Win32::Security::Cryptography::*;

fn decrypted(cipher: &[u8], key: &[u8; 16], mut iv: [u8; 16]) -> Result<Vec<u8>> {
    if cipher.is_empty() || !cipher.len().is_multiple_of(16) {
        return Err("加密分片长度异常".into());
    }
    let mut alg = BCRYPT_ALG_HANDLE::default();
    let mut handle = BCRYPT_KEY_HANDLE::default();
    let result = (|| unsafe {
        // CNG takes the chaining mode as a NUL-terminated UTF-16 byte buffer.
        BCryptOpenAlgorithmProvider(
            &mut alg,
            BCRYPT_AES_ALGORITHM,
            None,
            BCRYPT_OPEN_ALGORITHM_PROVIDER_FLAGS(0),
        )
        .ok()?;
        let mode: Vec<u8> = "ChainingModeCBC\0"
            .encode_utf16()
            .flat_map(u16::to_le_bytes)
            .collect();
        BCryptSetProperty(alg.into(), BCRYPT_CHAINING_MODE, &mode, 0).ok()?;
        BCryptGenerateSymmetricKey(alg, &mut handle, None, key, 0).ok()?;
        let mut out = vec![0; cipher.len()];
        let mut count = 0;
        BCryptDecrypt(
            handle,
            Some(cipher),
            None,
            Some(&mut iv),
            Some(&mut out),
            &mut count,
            BCRYPT_BLOCK_PADDING,
        )
        .ok()?;
        out.truncate(count as usize);
        Ok::<_, windows::core::Error>(out)
    })();
    unsafe {
        if !handle.is_invalid() {
            let _ = BCryptDestroyKey(handle);
        }
        if !alg.is_invalid() {
            let _ = BCryptCloseAlgorithmProvider(alg, 0);
        }
    }
    result.map_err(|_| "分片解密失败，请重新校验下载".into())
}
fn quoted<'a>(line: &'a str, field: &str) -> Option<&'a str> {
    line.split_once(&format!("{field}=\""))?
        .1
        .split_once('"')
        .map(|(v, _)| v)
}
fn part(dir: &Path, name: &str) -> Result<PathBuf> {
    if !super::safe_name(name) {
        return Err("离线清单中的文件名异常".into());
    }
    let root = dir.canonicalize().map_err(io_error)?;
    let path = root.join(name).canonicalize().map_err(io_error)?;
    if !path.starts_with(root) {
        return Err("缓存文件位于任务目录外".into());
    }
    Ok(path)
}
fn media_sheet(dir: &Path, entry: &str) -> Result<String> {
    let mut next = entry.to_owned();
    for _ in 0..5 {
        let file = File::open(part(dir, &next)?).map_err(io_error)?;
        let mut s = String::new();
        file.take(4 * 1024 * 1024 + 1)
            .read_to_string(&mut s)
            .map_err(io_error)?;
        if s.len() > 4 * 1024 * 1024 {
            return Err("清单过大".into());
        }
        if !s.contains("#EXT-X-STREAM-INF:") {
            return Ok(s);
        }
        if s.lines().any(|l| {
            l.starts_with("#EXT-X-MEDIA:") && l.contains("TYPE=AUDIO") && l.contains("URI=")
        }) {
            return Err("此主清单使用独立音轨，可用本机离线播放".into());
        }
        next = s
            .lines()
            .find(|l| !l.starts_with('#') && !l.trim().is_empty())
            .ok_or("主清单未提供变体")?
            .to_string();
    }
    Err("清单嵌套过深".into())
}
pub fn extension(profile: &str, e: &Episode) -> Result<&'static str> {
    let (dir, entry) = super::complete(profile, e).ok_or("本集尚未完整缓存")?;
    if entry.ends_with(".mp4") {
        return Ok("mp4");
    }
    let list = media_sheet(&dir, &entry)?;
    Ok(if list.contains("#EXT-X-MAP:") {
        "mp4"
    } else {
        "ts"
    })
}
fn range(spec: &str, next: u64) -> Result<(u64, u64)> {
    let (length, offset) = spec
        .split_once('@')
        .map_or((spec, None), |(a, b)| (a, Some(b)));
    let start = offset
        .map(|s| s.parse())
        .transpose()
        .map_err(|_| "分片范围偏移无效")?
        .unwrap_or(next);
    let len = length.parse::<u64>().map_err(|_| "分片范围长度无效")?;
    if len == 0 || start.checked_add(len).is_none() {
        return Err("分片范围越界".into());
    }
    Ok((start, len))
}
fn append(
    dir: &Path,
    file: &str,
    span: Option<(u64, u64)>,
    crypt: Option<(&[u8; 16], [u8; 16])>,
    out: &mut File,
) -> Result<()> {
    let mut f = File::open(part(dir, file)?).map_err(io_error)?;
    let size = f.metadata().map_err(io_error)?.len();
    let (start, len) = span.unwrap_or((0, size));
    if start > size || len > size - start {
        return Err("缓存长度与分片范围不符".into());
    }
    f.seek(SeekFrom::Start(start)).map_err(io_error)?;
    let mut reader = f.take(len);
    if let Some((key, iv)) = crypt {
        if len > 128 * 1024 * 1024 {
            return Err("单个加密分片超过 128 MiB".into());
        }
        let mut cipher = vec![];
        reader.read_to_end(&mut cipher).map_err(io_error)?;
        out.write_all(&decrypted(&cipher, key, iv)?)
            .map_err(io_error)?;
    } else if io::copy(&mut reader, out).map_err(io_error)? != len {
        return Err("分片读取中断".into());
    }
    Ok(())
}
fn merge(dir: &Path, entry: &str, out: &mut File) -> Result<()> {
    if entry.ends_with(".mp4") {
        return append(dir, entry, None, None, out);
    }
    let sheet = media_sheet(dir, entry)?;
    let mut sequence = 0u128;
    let mut crypt: Option<([u8; 16], Option<u128>)> = None;
    let mut next_offset = 0;
    let mut span = None;
    for line in sheet.lines() {
        if let Some(n) = line.strip_prefix("#EXT-X-MEDIA-SEQUENCE:") {
            sequence = n.parse().map_err(|_| "媒体序列号异常")?;
        } else if line.starts_with("#EXT-X-KEY:") {
            if line.contains("METHOD=NONE") {
                crypt = None;
                continue;
            }
            let key = fs::read(part(dir, quoted(line, "URI").ok_or("缺少密钥文件")?)?)
                .map_err(io_error)?
                .try_into()
                .map_err(|_| "AES-128 密钥长度无效")?;
            let iv = line
                .split_once("IV=0x")
                .map(|(_, s)| u128::from_str_radix(s.split(',').next().unwrap_or(""), 16))
                .transpose()
                .map_err(|_| "加密 IV 异常")?;
            crypt = Some((key, iv));
        } else if line.starts_with("#EXT-X-MAP:") {
            let span = quoted(line, "BYTERANGE").map(|s| range(s, 0)).transpose()?;
            let iv = crypt
                .as_ref()
                .map(|(key, iv)| {
                    iv.map(|v| (key, v.to_be_bytes()))
                        .ok_or("加密初始化片段缺少显式 IV")
                })
                .transpose()?;
            append(
                dir,
                quoted(line, "URI").ok_or("缺少初始化文件")?,
                span,
                iv,
                out,
            )?;
        } else if let Some(s) = line.strip_prefix("#EXT-X-BYTERANGE:") {
            span = Some(range(s, next_offset)?);
        } else if !line.starts_with('#') && !line.trim().is_empty() {
            let cipher = crypt
                .as_ref()
                .map(|(key, iv)| (key, iv.unwrap_or(sequence).to_be_bytes()));
            append(dir, line, span, cipher, out)?;
            next_offset = span.map_or(0, |(s, n)| s + n);
            span = None;
            sequence = sequence.checked_add(1).ok_or("媒体序列号异常")?;
        }
    }
    Ok(())
}
pub fn save(profile: &str, e: &Episode, dest: &Path) -> Result<()> {
    let (folder, entry) = super::complete(profile, e).ok_or("本集尚未完整缓存")?;
    let parent = dest
        .parent()
        .ok_or("保存目录无效")?
        .canonicalize()
        .map_err(io_error)?;
    if parent.starts_with(super::root(profile).canonicalize().map_err(io_error)?) {
        return Err("请选择下载库外的导出位置".into());
    }
    let name = dest.file_name().ok_or("缺少导出文件名")?.to_string_lossy();
    let temp = parent.join(format!(".{name}.{}.moontv-part", std::process::id()));
    let mut out = File::create_new(&temp).map_err(io_error)?;
    let result = merge(&folder, &entry, &mut out).and_then(|_| out.sync_data().map_err(io_error));
    drop(out);
    let result = result.and_then(|_| fs::rename(&temp, dest).map_err(io_error));
    if result.is_err() {
        let _ = fs::remove_file(temp);
    }
    result
}

fn validated_directory(profile: &str, path: &Path) -> Result<PathBuf> {
    if !path.is_absolute() || !path.is_dir() {
        return Err("导出目录不可用，请重新选择".into());
    }
    let dest = path.canonicalize().map_err(io_error)?;
    let profile_root = super::directory(profile)?
        .canonicalize()
        .map_err(io_error)?;
    let managed = profile_root
        .parent()
        .and_then(Path::parent)
        .ok_or("下载库目录无效")?;
    let exe = std::env::current_exe()
        .map_err(io_error)?
        .canonicalize()
        .map_err(io_error)?;
    if dest.starts_with(managed) || exe.parent().is_some_and(|p| dest.starts_with(p)) {
        return Err("请选择应用目录和资料库以外的文件夹".into());
    }
    Ok(dest)
}

pub fn choose_directory(profile: &str, path: &Path) -> Result<()> {
    let dest = validated_directory(profile, path)?;
    let bytes = serde_json::to_vec(&dest).map_err(|_| "目录名无法保存")?;
    atomic(&root(profile).join("export-directory.json"), &bytes)
}

pub fn chosen_directory(profile: &str) -> Option<PathBuf> {
    let data = fs::read(root(profile).join("export-directory.json")).ok()?;
    serde_json::from_slice(&data).ok()
}

pub fn copy_to_directory(profile: &str, e: &Episode, dest: &Path) -> Result<String> {
    use std::os::windows::ffi::OsStrExt;
    use windows::{Win32::Storage::FileSystem::MoveFileW, core::PCWSTR};
    let dest = validated_directory(profile, dest)?;
    let (folder, entry) = super::complete(profile, e).ok_or("尚未完整缓存")?;
    let ext = extension(profile, e)?;
    let title: String = e
        .title
        .chars()
        .filter(|c| !c.is_control() && !r#"<>:"/\|?*"#.contains(*c))
        .take(48)
        .collect();
    let base = format!("MoonTVPlus-{}-{}", title.trim(), e.index + 1);
    let tmp = dest.join(format!(".moontv-{}-{}.part", std::process::id(), {
        static SERIAL: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        SERIAL.fetch_add(1, Ordering::Relaxed)
    }));
    let mut out = File::create_new(&tmp).map_err(io_error)?;
    let result = merge(&folder, &entry, &mut out).and_then(|_| out.sync_all().map_err(io_error));
    drop(out);
    let result = result.and_then(|_| {
        let wide = |p: &Path| {
            p.as_os_str()
                .encode_wide()
                .chain(Some(0))
                .collect::<Vec<_>>()
        };
        let from = wide(&tmp);
        for n in 0..1000 {
            let name = if n == 0 {
                format!("{base}.{ext}")
            } else {
                format!("{base} ({n}).{ext}")
            };
            let to = wide(&dest.join(&name));
            match unsafe { MoveFileW(PCWSTR(from.as_ptr()), PCWSTR(to.as_ptr())) } {
                Ok(()) => return Ok(name),
                Err(e) if matches!(e.code().0 as u32, 0x80070050 | 0x800700B7) => continue,
                Err(_) => return Err("无法将完整媒体写入导出目录".into()),
            }
        }
        Err("同名导出文件过多，请选择其他文件夹".into())
    });
    if result.is_err() {
        let _ = fs::remove_file(tmp);
    }
    result
}
