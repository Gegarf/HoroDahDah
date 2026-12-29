use serde::Deserialize;
#[cfg(windows)]
use std::io;
#[cfg(any(windows, test))]
use std::io::Read;
use std::time::Duration;

#[derive(Deserialize)]
struct GitHubRelease {
    tag_name: String,
    assets: Vec<GitHubReleaseAsset>,
}

#[derive(Deserialize)]
struct GitHubReleaseAsset {
    name: String,
    browser_download_url: String,
    digest: Option<String>,
}

#[derive(Clone)]
pub(crate) struct AvailableUpdate {
    pub(crate) version: semver::Version,
    #[cfg_attr(not(windows), allow(dead_code))]
    download_url: String,
    #[cfg_attr(not(windows), allow(dead_code))]
    sha256: String,
}

// Compare la dernière version publiée sur GitHub à la version installée.
pub(crate) fn check_latest_release() -> Result<Option<AvailableUpdate>, String> {
    let release = reqwest::blocking::Client::builder()
        .user_agent(concat!("HoroDahDah/", env!("CARGO_PKG_VERSION")))
        .https_only(true)
        .timeout(Duration::from_secs(10))
        .build()
        .map_err(|error| error.to_string())?
        .get("https://api.github.com/repos/Gegarf/HoroDahDah/releases/latest")
        .send()
        .and_then(reqwest::blocking::Response::error_for_status)
        .and_then(|response| response.json::<GitHubRelease>())
        .map_err(|error| error.to_string())?;
    release_update(release)
}

fn release_update(release: GitHubRelease) -> Result<Option<AvailableUpdate>, String> {
    let latest = semver::Version::parse(
        release
            .tag_name
            .strip_prefix('v')
            .unwrap_or(&release.tag_name),
    )
    .map_err(|error| format!("version publiée invalide : {error}"))?;
    let current = semver::Version::parse(env!("CARGO_PKG_VERSION"))
        .expect("la version définie dans Cargo.toml doit être valide");
    if latest <= current {
        return Ok(None);
    }
    let asset = release
        .assets
        .into_iter()
        .find(|asset| asset.name == "HoroDahDah.exe")
        .ok_or_else(|| {
            "le fichier HoroDahDah.exe est absent de la dernière publication".to_owned()
        })?;
    let sha256 = asset
        .digest
        .as_deref()
        .and_then(|value| value.strip_prefix("sha256:"))
        .filter(|value| value.len() == 64 && value.bytes().all(|byte| byte.is_ascii_hexdigit()))
        .ok_or_else(|| {
            "l’empreinte SHA-256 de HoroDahDah.exe est absente ou invalide".to_owned()
        })?;
    Ok(Some(AvailableUpdate {
        version: latest,
        download_url: asset.browser_download_url,
        sha256: sha256.to_owned(),
    }))
}

#[cfg(any(windows, test))]
fn verify_executable(mut file: impl Read, expected: &str) -> Result<(), String> {
    let mut signature = [0; 2];
    file.read_exact(&mut signature)
        .map_err(|error| error.to_string())?;
    if signature != *b"MZ" {
        return Err("le fichier téléchargé n’est pas un exécutable Windows valide".to_owned());
    }
    let mut hash = ring::digest::Context::new(&ring::digest::SHA256);
    hash.update(&signature);
    let mut buffer = [0; 8192];
    loop {
        let count = file.read(&mut buffer).map_err(|error| error.to_string())?;
        if count == 0 {
            break;
        }
        hash.update(&buffer[..count]);
    }
    let actual = hash.finish();
    use std::fmt::Write as _;
    let mut hex = String::with_capacity(64);
    for byte in actual.as_ref() {
        write!(hex, "{byte:02x}").expect("écriture en mémoire");
    }
    if !expected.eq_ignore_ascii_case(&hex) {
        return Err("l’empreinte SHA-256 du fichier téléchargé ne correspond pas à celle publiée sur GitHub".to_owned());
    }
    Ok(())
}

// PowerShell 5.1 a besoin du BOM UTF-8 pour lire les accents.
#[cfg(any(windows, test))]
const UPDATE_SCRIPT: &str = concat!(
    "\u{feff}",
    r#"param([int]$processId, [string]$downloadedPath, [string]$targetPath, [string]$sha256)
$ErrorActionPreference = 'Stop'
$preserveDownload = $false
try {
    Wait-Process -Id $processId -ErrorAction SilentlyContinue
    if ((Get-FileHash -LiteralPath $downloadedPath -Algorithm SHA256).Hash -ne $sha256) {
        throw 'L’empreinte SHA-256 du fichier téléchargé a changé.'
    }
    $preserveDownload = $true
    Move-Item -LiteralPath $downloadedPath -Destination $targetPath -Force
    $preserveDownload = $false
    Start-Process -FilePath $targetPath
} catch {
    Add-Type -AssemblyName System.Windows.Forms
    [System.Windows.Forms.MessageBox]::Show($_.Exception.Message, 'HoroDahDah - mise à jour') | Out-Null
} finally {
    if (-not $preserveDownload) {
        Remove-Item -LiteralPath $downloadedPath -Force -ErrorAction SilentlyContinue
    }
    Remove-Item -LiteralPath $PSCommandPath -Force -ErrorAction SilentlyContinue
}
"#
);

// Télécharge et vérifie l’exécutable avant de planifier son remplacement.
#[cfg(windows)]
pub(crate) fn download_and_install_update(update: &AvailableUpdate) -> Result<(), String> {
    use std::{
        io::{Seek, Write},
        os::windows::process::CommandExt,
        process::Command,
    };

    let executable = std::env::current_exe().map_err(|error| error.to_string())?;
    let parent = executable
        .parent()
        .ok_or_else(|| "dossier de l’exécutable introuvable".to_owned())?;
    let mut response = reqwest::blocking::Client::builder()
        .user_agent(concat!("HoroDahDah/", env!("CARGO_PKG_VERSION")))
        .https_only(true)
        .timeout(Duration::from_secs(120))
        .build()
        .map_err(|error| error.to_string())?
        .get(&update.download_url)
        .send()
        .and_then(reqwest::blocking::Response::error_for_status)
        .map_err(|error| error.to_string())?;

    let mut downloaded = tempfile::Builder::new()
        .prefix("horodahdah-")
        .suffix(".download")
        .tempfile_in(parent)
        .map_err(|error| error.to_string())?;
    io::copy(&mut response, &mut downloaded).map_err(|error| error.to_string())?;
    downloaded
        .as_file()
        .sync_all()
        .map_err(|error| error.to_string())?;
    downloaded.rewind().map_err(|error| error.to_string())?;
    verify_executable(&mut downloaded, &update.sha256)?;
    let mut downloaded = downloaded.into_temp_path();

    let mut updater = tempfile::Builder::new()
        .prefix("horodahdah-")
        .suffix(".ps1")
        .tempfile_in(parent)
        .map_err(|error| error.to_string())?;
    updater
        .write_all(UPDATE_SCRIPT.as_bytes())
        .map_err(|error| error.to_string())?;
    let mut updater = updater.into_temp_path();

    Command::new("powershell.exe")
        .args([
            "-NoProfile",
            "-NonInteractive",
            "-WindowStyle",
            "Hidden",
            "-ExecutionPolicy",
            "Bypass",
            "-File",
        ])
        .arg(&updater)
        .arg(std::process::id().to_string())
        .arg(&downloaded)
        .arg(&executable)
        .arg(&update.sha256)
        .creation_flags(0x08000000)
        .spawn()
        .map_err(|error| error.to_string())?;
    downloaded.disable_cleanup(true);
    updater.disable_cleanup(true);
    Ok(())
}

#[cfg(not(windows))]
pub(crate) fn download_and_install_update(_update: &AvailableUpdate) -> Result<(), String> {
    Err("l’installation automatique est disponible uniquement sous Windows".to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    const SHA256: &str = "41be9e5fd4b09e0072ec33f6418034d200bcf4702a5d4c395414d73b9527240c";

    #[test]
    fn a_release_requires_a_valid_digest_for_the_windows_asset() {
        for digest in [None, Some("sha256:123"), Some(&format!("sha512:{SHA256}"))] {
            assert!(release_update(release(digest)).is_err());
        }
        let update = release_update(release(Some(&format!("sha256:{SHA256}"))))
            .unwrap()
            .unwrap();
        assert_eq!(update.sha256, SHA256);
        assert!(update.download_url.ends_with("/HoroDahDah.exe"));

        let mut installed = release(None);
        installed.tag_name = format!("v{}", env!("CARGO_PKG_VERSION"));
        assert!(release_update(installed).unwrap().is_none());
    }

    fn release(digest: Option<&str>) -> GitHubRelease {
        let current = semver::Version::parse(env!("CARGO_PKG_VERSION")).unwrap();
        GitHubRelease {
            tag_name: format!("v{}.0.0", current.major + 1),
            assets: vec![GitHubReleaseAsset {
                name: "HoroDahDah.exe".to_owned(),
                browser_download_url: "https://example.com/HoroDahDah.exe".to_owned(),
                digest: digest.map(str::to_owned),
            }],
        }
    }

    #[test]
    fn executable_hash_covers_the_entire_download() {
        assert!(verify_executable(b"MZexecutable de test".as_slice(), SHA256).is_ok());
        assert!(verify_executable(b"MZexecutable de tesT".as_slice(), SHA256).is_err());
        assert!(verify_executable(b"MZexecutable de test!".as_slice(), SHA256).is_err());
        assert!(verify_executable(b"Texte".as_slice(), SHA256).is_err());
    }

    #[test]
    fn windows_powershell_script_starts_with_a_utf8_bom() {
        let bytes = UPDATE_SCRIPT.as_bytes();
        assert!(bytes.starts_with(&[0xEF, 0xBB, 0xBF]));
        assert!(
            std::str::from_utf8(&bytes[3..])
                .unwrap()
                .contains("mise à jour")
        );
        assert!(
            UPDATE_SCRIPT.find("Get-FileHash").unwrap() < UPDATE_SCRIPT.find("Move-Item").unwrap()
        );
        assert!(UPDATE_SCRIPT.contains("if (-not $preserveDownload)"));
    }
}
