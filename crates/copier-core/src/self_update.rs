//! Installing a new release over the running portable app.
//!
//! 1. Download the release's archive for this platform with its `.sha256`
//!    file and the signature of that file.
//! 2. Check the signature against the public key built into the app, that the
//!    signed line names exactly the expected archive (so an older signed
//!    release can't be passed off as a new one), and the archive's checksum.
//! 3. Swap the executable. The running app is not affected (it keeps running
//!    the old file, renamed to `*.old`); the new version runs from the next start.

use std::io::Read;
use std::path::{Path, PathBuf};
use std::time::Duration;

use aws_lc_rs::{digest, signature};
use rustls::pki_types::{SubjectPublicKeyInfoDer, pem::PemObject};

use crate::error::{Error, Result};
use crate::update::ReleaseInfo;

/// Public half of the release signing key (see `scripts/sign-release.mjs`).
const PUBLIC_KEY_PEM: &[u8] = include_bytes!("../update-public-key.pem");

/// Far larger than any release; stops a runaway download.
const MAX_ARCHIVE_BYTES: u64 = 300 * 1024 * 1024;

fn failed(message: impl Into<String>) -> Error {
    Error::Update(message.into())
}

/// How a platform's release is packaged (see `scripts/package-portable*`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Package {
    WindowsZip,
    LinuxTarGz,
}

impl Package {
    /// The package for this build, if releases have one.
    pub fn current() -> Option<Self> {
        if cfg!(all(windows, target_arch = "x86_64")) {
            Some(Package::WindowsZip)
        } else if cfg!(all(target_os = "linux", target_arch = "x86_64")) {
            Some(Package::LinuxTarGz)
        } else {
            None
        }
    }

    pub fn archive_name(self, version: &str) -> String {
        match self {
            Package::WindowsZip => format!("cTrader-Copier-{version}-portable-windows-x64.zip"),
            Package::LinuxTarGz => format!("cTrader-Copier-{version}-portable-linux-x64.tar.gz"),
        }
    }

    /// The app's file name inside the archive.
    fn executable(self) -> &'static str {
        match self {
            Package::WindowsZip => "cTrader Copier.exe",
            Package::LinuxTarGz => "ctrader-copier",
        }
    }

    /// Reads the app's executable from the archive.
    fn extract(self, archive: &[u8]) -> Result<Vec<u8>> {
        let mut out = Vec::new();
        match self {
            Package::WindowsZip => {
                let mut zip = zip::ZipArchive::new(std::io::Cursor::new(archive)).map_err(|e| failed(format!("unreadable archive: {e}")))?;
                let mut file = zip.by_name(self.executable()).map_err(|e| failed(format!("the app is missing from the archive: {e}")))?;
                file.read_to_end(&mut out)?;
            }
            Package::LinuxTarGz => {
                let mut tar = tar::Archive::new(flate2::read::GzDecoder::new(archive));
                for entry in tar.entries()? {
                    let mut entry = entry?;
                    if entry.header().entry_type().is_file() && entry.path()?.file_name() == Some(self.executable().as_ref()) {
                        entry.read_to_end(&mut out)?;
                        break;
                    }
                }
            }
        }
        if out.is_empty() { Err(failed("the app is missing from the archive")) } else { Ok(out) }
    }
}

/// Checks the signed checksum file and returns the archive's SHA-256 (hex).
fn verified_checksum(checksum_file: &[u8], sig: &[u8], archive_name: &str, public_key_pem: &[u8]) -> Result<String> {
    let spki = SubjectPublicKeyInfoDer::from_pem_slice(public_key_pem).map_err(|e| failed(format!("bad public key: {e}")))?;
    // An Ed25519 SPKI ends with the 32-byte key.
    let key = spki.len().checked_sub(32).map(|at| &spki[at..]).ok_or_else(|| failed("bad public key"))?;
    signature::UnparsedPublicKey::new(&signature::ED25519, key)
        .verify(checksum_file, sig)
        .map_err(|_| failed("the release's signature is not valid; nothing was installed"))?;
    let text = std::str::from_utf8(checksum_file).map_err(|_| failed("unreadable checksum file"))?;
    let (hash, name) = text.trim().split_once(char::is_whitespace).ok_or_else(|| failed("unreadable checksum file"))?;
    if name.trim_start().trim_start_matches('*') != archive_name {
        return Err(failed(format!("the checksum is for {}, not {archive_name}", name.trim())));
    }
    Ok(hash.to_ascii_lowercase())
}

fn sha256_hex(data: &[u8]) -> String {
    digest::digest(&digest::SHA256, data).as_ref().iter().map(|b| format!("{b:02x}")).collect()
}

fn beside(exe: &Path, suffix: &str) -> PathBuf {
    let mut name = exe.file_name().unwrap_or_default().to_owned();
    name.push(suffix);
    exe.with_file_name(name)
}

/// Replaces `exe` with `new`. The old file is kept as `*.old` (Windows can't
/// delete a running program) until [`clean_up`].
fn swap(exe: &Path, new: &[u8]) -> Result<()> {
    let (staged, old) = (beside(exe, ".new"), beside(exe, ".old"));
    let write = || -> std::io::Result<()> {
        use std::io::Write;
        let mut f = std::fs::File::create(&staged)?;
        f.write_all(new)?;
        f.sync_all()?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&staged, std::fs::Permissions::from_mode(0o755))?;
        }
        Ok(())
    };
    let result = write().and_then(|()| {
        let _ = std::fs::remove_file(&old);
        std::fs::rename(exe, &old)?;
        std::fs::rename(&staged, exe).inspect_err(|_| {
            // Never leave the folder without the app.
            let _ = std::fs::rename(&old, exe);
        })
    });
    result.map_err(|e| {
        let _ = std::fs::remove_file(&staged);
        failed(format!("could not replace {}: {e}", exe.display()))
    })
}

/// Deletes what an earlier update left next to `exe`. Call at start-up.
pub fn clean_up(exe: &Path) {
    for suffix in [".old", ".new"] {
        let _ = std::fs::remove_file(beside(exe, suffix));
    }
}

/// True if the release has everything needed to install it on this platform.
pub fn installable(release: &ReleaseInfo) -> bool {
    Package::current().is_some_and(|p| asset_urls(release, p).is_some())
}

/// Download addresses of the archive, its checksum file and the signature.
fn asset_urls(release: &ReleaseInfo, package: Package) -> Option<[&str; 3]> {
    let name = package.archive_name(&release.version);
    let url = |suffix: &str| release.assets.iter().find(|a| a.name == format!("{name}{suffix}")).map(|a| a.url.as_str());
    Some([url("")?, url(".sha256")?, url(".sha256.sig")?])
}

async fn download(http: &reqwest::Client, url: &str) -> Result<Vec<u8>> {
    let mut res = http.get(url).send().await?;
    if !res.status().is_success() {
        return Err(failed(format!("download failed: the server answered {}", res.status())));
    }
    let mut out = Vec::new();
    while let Some(chunk) = res.chunk().await? {
        if (out.len() + chunk.len()) as u64 > MAX_ARCHIVE_BYTES {
            return Err(failed("the download is unexpectedly large"));
        }
        out.extend_from_slice(&chunk);
    }
    Ok(out)
}

/// Downloads `release`, verifies it and puts it in place of `exe`.
pub async fn install(release: &ReleaseInfo, exe: &Path) -> Result<()> {
    let package = Package::current().ok_or_else(|| failed("there are no releases for this platform"))?;
    install_package(release, package, exe, PUBLIC_KEY_PEM).await
}

async fn install_package(release: &ReleaseInfo, package: Package, exe: &Path, public_key_pem: &[u8]) -> Result<()> {
    let [archive_url, checksum_url, sig_url] = asset_urls(release, package).ok_or_else(|| failed("this release can't be installed automatically"))?;
    let http = reqwest::Client::builder()
        .connect_timeout(Duration::from_secs(30))
        .read_timeout(Duration::from_secs(60))
        .user_agent(concat!("ctrader-copier/", env!("CARGO_PKG_VERSION")))
        .build()?;
    // The signature first: nothing large is fetched for an unsigned release.
    let checksum_file = download(&http, checksum_url).await?;
    let sig = download(&http, sig_url).await?;
    let expected = verified_checksum(&checksum_file, &sig, &package.archive_name(&release.version), public_key_pem)?;
    let archive = download(&http, archive_url).await?;
    if sha256_hex(&archive) != expected {
        return Err(failed("the download is damaged (checksum mismatch); nothing was installed"));
    }
    let exe = exe.to_owned();
    tokio::task::spawn_blocking(move || swap(&exe, &package.extract(&archive)?))
        .await
        .map_err(|e| failed(e.to_string()))?
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::update::ReleaseAsset;
    use aws_lc_rs::signature::{Ed25519KeyPair, KeyPair};
    use std::collections::HashMap;
    use std::io::Write;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    const VERSION: &str = "9.9.9";

    fn signing_key() -> (Ed25519KeyPair, Vec<u8>) {
        let pair = Ed25519KeyPair::generate().unwrap();
        // SPKI = fixed Ed25519 prefix + key.
        let mut der = vec![0x30, 0x2a, 0x30, 0x05, 0x06, 0x03, 0x2b, 0x65, 0x70, 0x03, 0x21, 0x00];
        der.extend_from_slice(pair.public_key().as_ref());
        (pair, pem(&der))
    }

    fn pem(der: &[u8]) -> Vec<u8> {
        const ALPHABET: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
        let mut b64 = String::new();
        for c in der.chunks(3) {
            let n = (c[0] as u32) << 16 | (*c.get(1).unwrap_or(&0) as u32) << 8 | *c.get(2).unwrap_or(&0) as u32;
            for i in 0..4 {
                b64.push(if i <= c.len() { ALPHABET[(n >> (18 - 6 * i) & 63) as usize] as char } else { '=' });
            }
        }
        format!("-----BEGIN PUBLIC KEY-----\n{b64}\n-----END PUBLIC KEY-----\n").into_bytes()
    }

    fn archive(package: Package, contents: &[u8]) -> Vec<u8> {
        match package {
            Package::WindowsZip => {
                let mut zip = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
                let options = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
                zip.start_file("README.txt", options).unwrap();
                zip.write_all(b"read me").unwrap();
                zip.start_file("cTrader Copier.exe", options).unwrap();
                zip.write_all(contents).unwrap();
                zip.finish().unwrap().into_inner()
            }
            Package::LinuxTarGz => {
                let mut tar = tar::Builder::new(flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast()));
                for (name, data) in [("README.txt", b"read me".as_slice()), ("ctrader-copier", contents)] {
                    let mut header = tar::Header::new_gnu();
                    header.set_size(data.len() as u64);
                    header.set_mode(0o755);
                    tar.append_data(&mut header, format!("cTrader-Copier-9.9.9-portable-linux-x64/{name}"), data).unwrap();
                }
                tar.into_inner().unwrap().finish().unwrap()
            }
        }
    }

    /// Serves `files` over HTTP and returns the release that lists them.
    async fn serve(files: HashMap<String, Vec<u8>>) -> ReleaseInfo {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let assets = files.keys().map(|n| ReleaseAsset { name: n.clone(), url: format!("{base}/{n}") }).collect();
        tokio::spawn(async move {
            while let Ok((mut stream, _)) = listener.accept().await {
                let mut buf = vec![0; 4096];
                let n = stream.read(&mut buf).await.unwrap();
                let head = String::from_utf8_lossy(&buf[..n]).into_owned();
                let body = &files[head.split_whitespace().nth(1).unwrap().trim_start_matches('/')];
                let _ = stream.write_all(format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", body.len()).as_bytes()).await;
                let _ = stream.write_all(body).await;
            }
        });
        ReleaseInfo { version: VERSION.into(), url: String::new(), notes: String::new(), published_at: None, assets }
    }

    fn release_files(package: Package, key: &Ed25519KeyPair, contents: &[u8]) -> HashMap<String, Vec<u8>> {
        let name = package.archive_name(VERSION);
        let data = archive(package, contents);
        let checksum = format!("{}  {name}\r\n", sha256_hex(&data)).into_bytes();
        let sig = key.sign(&checksum).as_ref().to_vec();
        HashMap::from([(format!("{name}.sha256"), checksum), (format!("{name}.sha256.sig"), sig), (name, data)])
    }

    fn installed_app() -> (tempfile::TempDir, PathBuf) {
        let dir = tempfile::tempdir().unwrap();
        let exe = dir.path().join("cTrader Copier.exe");
        std::fs::write(&exe, "old version").unwrap();
        (dir, exe)
    }

    #[tokio::test]
    async fn installs_a_signed_release() {
        crate::init_crypto();
        for package in [Package::WindowsZip, Package::LinuxTarGz] {
            let (key, public) = signing_key();
            let (dir, exe) = installed_app();
            let release = serve(release_files(package, &key, b"new version")).await;
            install_package(&release, package, &exe, &public).await.unwrap();
            assert_eq!(std::fs::read(&exe).unwrap(), b"new version");
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                assert_eq!(std::fs::metadata(&exe).unwrap().permissions().mode() & 0o777, 0o755);
            }
            assert_eq!(std::fs::read_to_string(beside(&exe, ".old")).unwrap(), "old version");
            clean_up(&exe);
            assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 1, "only the app is left");
        }
    }

    #[tokio::test]
    async fn rejects_anything_not_signed_for_this_exact_release() {
        crate::init_crypto();
        let package = Package::WindowsZip;
        let name = package.archive_name(VERSION);
        let (key, public) = signing_key();
        let (other_key, _) = signing_key();
        let (_dir, exe) = installed_app();

        let wrong_key = release_files(package, &other_key, b"evil");
        let mut damaged = release_files(package, &key, b"new version");
        damaged.insert(name.clone(), archive(package, b"evil"));
        // An older release, correctly signed, offered under a newer version.
        let mut replayed = release_files(package, &key, b"older version");
        let old_line = format!("{}  {}\n", sha256_hex(&replayed[&name]), package.archive_name("0.1.0")).into_bytes();
        replayed.insert(format!("{name}.sha256.sig"), key.sign(&old_line).as_ref().to_vec());
        replayed.insert(format!("{name}.sha256"), old_line);

        for (files, expected) in [(wrong_key, "signature"), (damaged, "checksum mismatch"), (replayed, "0.1.0")] {
            let release = serve(files).await;
            let e = install_package(&release, package, &exe, &public).await.unwrap_err().to_string();
            assert!(e.contains(expected), "{e}");
            assert_eq!(std::fs::read(&exe).unwrap(), b"old version");
        }

        let mut unsigned = release_files(package, &key, b"new version");
        unsigned.remove(&format!("{name}.sha256.sig"));
        let release = serve(unsigned).await;
        assert!(asset_urls(&release, package).is_none(), "unsigned releases are only offered as a download");
    }

    #[test]
    fn a_failed_swap_keeps_the_app() {
        let dir = tempfile::tempdir().unwrap();
        let missing = dir.path().join("gone").join("app");
        assert!(swap(&missing, b"new").is_err());
        let (_dir, exe) = installed_app();
        // The staging file can't be created: nothing changes.
        std::fs::create_dir(beside(&exe, ".new")).unwrap();
        assert!(swap(&exe, b"new").is_err());
        assert_eq!(std::fs::read(&exe).unwrap(), b"old version");
    }

    #[test]
    fn the_built_in_public_key_is_usable() {
        // A wrong signature, not a bad key.
        let e = verified_checksum(b"x", &[0; 64], "x", PUBLIC_KEY_PEM).unwrap_err().to_string();
        assert!(e.contains("signature is not valid"), "{e}");
    }

    /// `scripts/sign-release.mjs` and this module agree. Run with a file
    /// signed by the real key: SIGNED_CHECKSUM=<path to .sha256>.
    #[test]
    #[ignore = "needs a checksum file signed with the release key"]
    fn accepts_the_release_scripts_signature() {
        let path = PathBuf::from(std::env::var_os("SIGNED_CHECKSUM").expect("SIGNED_CHECKSUM"));
        let archive_name = path.file_stem().unwrap().to_str().unwrap();
        verified_checksum(&std::fs::read(&path).unwrap(), &std::fs::read(beside(&path, ".sig")).unwrap(), archive_name, PUBLIC_KEY_PEM).unwrap();
    }
}
