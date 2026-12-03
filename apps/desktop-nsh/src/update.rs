//! Explicit installation into a new version directory. The running binary
//! and its profile are never written by the updater.

use std::{
    fs,
    io::{Read, Write},
    path::{Path, PathBuf},
    time::Duration,
};

use nsh_updater::{Available, Config, Download, install::Installation};

pub const DOWNLOADS: &str = "https://118.89.182.235/downloads/windows";
const ID: &str = "org.moontvplus.desktop-nsh.appearance-trial";
const MAX_ASSET: u64 = 512 * 1024 * 1024;
const PUBLIC_KEY: &str = include_str!("../keys/windows-update-public.txt");

pub fn configured() -> bool {
    crate::visual_preview::official() && !PUBLIC_KEY.trim().is_empty()
}

fn config(public_key: &str, current: &str) -> Result<Config, String> {
    Config::parse(
        serde_json::json!({
            "id": ID, "version": current, "publicKey": public_key,
            "url": format!("{DOWNLOADS}/latest.json")
        })
        .to_string()
        .as_bytes(),
    )
    .map_err(|e| e.to_string())
}

fn response(url: &str, seconds: u64) -> Result<ureq::Response, String> {
    if !url.starts_with("https://") {
        return Err("更新地址必须使用 HTTPS".into());
    }
    let response = crate::api_transport::proxy_agent_builder(url)
        .timeout(Duration::from_secs(seconds))
        .redirects(4)
        .build()
        .get(url)
        .set("Cache-Control", "no-cache")
        .call()
        .map_err(|e| e.to_string())?;
    if !response.get_url().starts_with("https://") {
        return Err("更新地址跳转到了非 HTTPS 地址".into());
    }
    Ok(response)
}

fn small(url: &str, max: u64) -> Result<Vec<u8>, String> {
    let mut bytes = Vec::new();
    response(url, 10)?
        .into_reader()
        .take(max + 1)
        .read_to_end(&mut bytes)
        .map_err(|e| e.to_string())?;
    if bytes.len() as u64 > max {
        return Err("更新清单超过大小限制".into());
    }
    Ok(bytes)
}

pub fn check() -> Result<Option<Available>, String> {
    if !configured() {
        return Err("当前构建未配置正式更新签名公钥".into());
    }
    let config = config(PUBLIC_KEY.trim(), env!("CARGO_PKG_VERSION"))?;
    let manifest_url = config.manifest_url();
    let signature_url = config.signature_url().ok_or("缺少更新签名位置")?;
    check_pair(&config, || {
        Ok((
            small(&manifest_url, 64 * 1024)?,
            small(&signature_url, 256)?,
        ))
    })
}

fn check_pair(
    config: &Config,
    mut fetch: impl FnMut() -> Result<(Vec<u8>, Vec<u8>), String>,
) -> Result<Option<Available>, String> {
    let public = config.public_key.as_deref().ok_or("缺少更新签名公钥")?;
    let (manifest, signature) = fetch()?;
    if nsh_updater::verify(public, &manifest, &signature).is_ok() {
        return validate(config, &manifest, &signature);
    }
    let (manifest, signature) = fetch()?;
    validate(config, &manifest, &signature)
}

fn validate(config: &Config, bytes: &[u8], signature: &[u8]) -> Result<Option<Available>, String> {
    let result = config
        .check(bytes, Some(signature), "windows-x86_64")
        .map_err(|e| e.to_string())?;
    if let Some(asset) = &result {
        let expected = format!(
            "https://github.com/NingKingStar/MoonTVPlus/releases/download/windows-nsh-v{}/MoonTVPlus-{}-Windows-x64-portable.zip",
            asset.version, asset.version
        );
        if !asset
            .version
            .split('.')
            .all(|field| !field.is_empty() && field.bytes().all(|c| c.is_ascii_digit()))
            || asset.url != expected
            || asset.size.is_none_or(|n| n == 0 || n > MAX_ASSET)
            || asset
                .sha256
                .as_ref()
                .is_none_or(|h| h.len() != 64 || !h.bytes().all(|c| c.is_ascii_hexdigit()))
        {
            return Err("更新资产不属于正式 Windows 发行".into());
        }
    }
    Ok(result)
}

struct Scratch(PathBuf);
impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn install_into(
    root: &Path,
    asset: Available,
    mut reader: impl Read,
) -> Result<PathBuf, Box<dyn std::error::Error>> {
    let target = root.join(format!("MoonTVPlus-{}", asset.version));
    if target.exists() {
        return Err("目标版本目录已存在，未覆盖任何文件".into());
    }
    fs::create_dir_all(root)?;
    let scratch = root.join(format!(
        ".pending-{}-{}",
        std::process::id(),
        crate::api_transport::now_ms()
    ));
    fs::create_dir(&scratch)?;
    let scratch = Scratch(scratch);
    let archive = scratch.0.join("release.zip");
    let mut out = fs::File::create_new(&archive)?;
    let mut verify = Download::new(asset.sha256.as_deref().ok_or("缺少 SHA256")?, asset.size);
    let mut buf = [0u8; 64 * 1024];
    loop {
        let n = reader.read(&mut buf)?;
        if n == 0 {
            break;
        }
        verify.update(&buf[..n])?;
        out.write_all(&buf[..n])?;
    }
    verify.finish()?;
    out.sync_all()?;
    drop(out);
    let staging = scratch.0.join("prepared");
    fs::create_dir(&staging)?;
    let executable = staging.join("moontvplus.exe");
    let installation = Installation::directory(&staging, &executable).ok_or("无效的安装位置")?;
    installation.install(&archive)?;
    if !staging.join("runtime").is_dir() {
        return Err("更新包缺少运行时文件".into());
    }
    fs::rename(&staging, &target)?;
    Ok(target)
}

pub fn install(expected_version: &str) -> Result<PathBuf, String> {
    let asset = check()?
        .filter(|asset| asset.version == expected_version)
        .ok_or("更新清单已变更，请重新检查")?;
    let root = std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .ok_or("无法找到本机应用目录")?
        .join("MoonTVPlus")
        .join("versions");
    let response = response(&asset.url, 180)?;
    install_into(&root, asset, response.into_reader()).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn signed_release_installation_keeps_existing_data() {
        let Some(fixtures) = std::env::var_os("MOONTV_UPDATE_TEST_FIXTURES") else {
            return;
        };
        let fixtures = PathBuf::from(fixtures);
        let key = fs::read_to_string(fixtures.join("public.txt")).unwrap();
        let bytes = fs::read(fixtures.join("latest.json")).unwrap();
        let signature = fs::read(fixtures.join("latest.json.sig")).unwrap();
        let config = super::config(key.trim(), "1.0.5").unwrap();
        let asset = validate(&config, &bytes, &signature).unwrap().unwrap();
        assert_eq!(asset.version, "1.0.6");
        assert!(
            validate(
                &super::config(key.trim(), "1.0.6").unwrap(),
                &bytes,
                &signature
            )
            .unwrap()
            .is_none()
        );
        assert!(validate(&config, &bytes, b"invalid signature").is_err());
        let wrong_key =
            super::config("11qYAYKxCrfVS/7TyWQHOg7hcvPapiMlrwIaaPcHURo=", "1.0.5").unwrap();
        assert!(validate(&wrong_key, &bytes, &signature).is_err());
        let mut tampered = bytes.clone();
        tampered.push(b' ');
        assert!(validate(&config, &tampered, &signature).is_err());
        let mut attempts = 0;
        let recovered = check_pair(&config, || {
            attempts += 1;
            let manifest = if attempts == 1 { &tampered } else { &bytes };
            Ok((manifest.clone(), signature.clone()))
        })
        .unwrap()
        .unwrap();
        assert_eq!(recovered.version, asset.version);
        assert_eq!(attempts, 2);
        let mut attempts = 0;
        let rejected = check_pair(&config, || {
            attempts += 1;
            Ok((tampered.clone(), signature.clone()))
        });
        assert!(rejected.is_err());
        assert_eq!(attempts, 2);
        let root = fixtures.join(format!("installed-{}", std::process::id()));
        fs::create_dir(&root).unwrap();
        let _cleanup = Scratch(root.clone());
        let old = root.join("MoonTVPlus-1.0.5");
        fs::create_dir(&old).unwrap();
        fs::write(old.join("moontvplus.exe"), b"previous executable").unwrap();
        fs::write(root.join("profile-sentinel"), b"old data").unwrap();
        let archive = fs::read(fixtures.join("MoonTVPlus-1.0.6-Windows-x64-portable.zip")).unwrap();
        assert!(install_into(&root, asset.clone(), &archive[..archive.len() - 1]).is_err());
        let mut invalid = archive.clone();
        invalid[0] ^= 1;
        assert!(install_into(&root, asset.clone(), invalid.as_slice()).is_err());
        // A release can be well signed but packaged incorrectly.
        let bad_package = b"not a portable archive";
        let mut wrong_layout = asset.clone();
        use sha2::Digest;
        wrong_layout.sha256 = Some(format!("{:x}", sha2::Sha256::digest(bad_package)));
        wrong_layout.size = Some(bad_package.len() as u64);
        assert!(install_into(&root, wrong_layout, &bad_package[..]).is_err());
        assert!(!root.join("MoonTVPlus-1.0.6").exists());
        let installed = install_into(&root, asset.clone(), archive.as_slice()).unwrap();
        assert!(installed.join("runtime").join("sentinel.txt").is_file());
        assert!(install_into(&root, asset, archive.as_slice()).is_err());
        assert_eq!(
            fs::read(old.join("moontvplus.exe")).unwrap(),
            b"previous executable"
        );
        assert_eq!(
            fs::read(root.join("profile-sentinel")).unwrap(),
            b"old data"
        );
        assert_eq!(fs::read_dir(&root).unwrap().count(), 3);
    }
}
