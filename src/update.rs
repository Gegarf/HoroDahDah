#[cfg(any(windows, test))]
use std::io;
use std::time::Duration;

#[derive(serde::Deserialize)]
struct GitHubRelease {
    tag_name: String,
    assets: Vec<GitHubReleaseAsset>,
}

#[derive(serde::Deserialize)]
struct GitHubReleaseAsset {
    name: String,
    state: String,
    browser_download_url: String,
}

#[derive(Clone)]
pub(crate) struct AvailableUpdate {
    pub(crate) version: semver::Version,
    download_url: String,
    checksum_url: String,
}

pub(crate) enum ReleaseAvailability {
    UpToDate,
    Pending(semver::Version),
    Available(AvailableUpdate),
}

pub(crate) fn check_latest_release() -> Result<ReleaseAvailability, String> {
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

    let current = semver::Version::parse(env!("CARGO_PKG_VERSION"))
        .expect("la version définie dans Cargo.toml doit être valide");
    release_update(release, &current)
}

fn release_update(
    release: GitHubRelease,
    current: &semver::Version,
) -> Result<ReleaseAvailability, String> {
    let latest = semver::Version::parse(release.tag_name.trim_start_matches('v'))
        .map_err(|error| format!("version publiée invalide : {error}"))?;
    if &latest <= current {
        return Ok(ReleaseAvailability::UpToDate);
    }

    let asset_url = |name| {
        release
            .assets
            .iter()
            .find(|asset| asset.name == name && asset.state == "uploaded")
            .map(|asset| asset.browser_download_url.clone())
    };
    match (
        asset_url("HoroDahDah.exe"),
        asset_url("HoroDahDah.exe.sha256"),
    ) {
        (Some(download_url), Some(checksum_url)) => {
            Ok(ReleaseAvailability::Available(AvailableUpdate {
                version: latest,
                download_url,
                checksum_url,
            }))
        }
        _ => Ok(ReleaseAvailability::Pending(latest)),
    }
}

#[cfg(any(windows, test))]
fn parse_checksum(contents: &str) -> Result<&str, String> {
    let checksum = contents.trim_start_matches('\u{feff}').trim();
    if checksum.len() == 64 && checksum.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        Ok(checksum)
    } else {
        Err("le fichier d’empreinte SHA-256 est invalide".to_owned())
    }
}

#[cfg(any(windows, test))]
fn verify_checksum(mut file: impl io::Read, expected: &str) -> Result<(), String> {
    use sha2::{Digest, Sha256};

    let mut hasher = Sha256::new();
    io::copy(&mut file, &mut hasher).map_err(|error| format!("lecture du fichier : {error}"))?;
    if format!("{:x}", hasher.finalize()).eq_ignore_ascii_case(expected) {
        Ok(())
    } else {
        Err("l’empreinte SHA-256 du fichier téléchargé ne correspond pas".to_owned())
    }
}

// PowerShell 5.1 a besoin du BOM UTF-8 pour lire les accents (présent dans le fichier).
#[cfg(any(windows, test))]
const UPDATE_SCRIPT: &str = concat!("\u{feff}", include_str!("../assets/update.ps1"));

// Télécharge et vérifie l’exécutable avant de planifier son remplacement.
#[cfg(windows)]
pub(crate) fn download_and_install_update(update: &AvailableUpdate) -> Result<(), String> {
    use std::fs;
    use std::io::{Read, Seek, SeekFrom};
    use std::os::windows::process::CommandExt;
    use std::process::{Command, Stdio};
    use std::time::Instant;

    let executable = std::env::current_exe().map_err(|error| error.to_string())?;
    let parent = executable
        .parent()
        .ok_or_else(|| "dossier de l’exécutable introuvable".to_owned())?;
    let write_error = |error| {
        format!(
            "Impossible d’écrire dans « {} » : {error}. Placez HoroDahDah dans un dossier où vous avez le droit d’écrire, puis relancez-le.",
            parent.display(),
        )
    };
    let staging = tempfile::Builder::new()
        .prefix("HoroDahDah-update-")
        .tempdir_in(parent)
        .map_err(write_error)?;
    let downloaded = staging.path().join("HoroDahDah.new.exe");
    let updater = staging.path().join("install-update.ps1");
    let ready = staging.path().join("ready");
    let mut file = fs::File::create_new(&downloaded).map_err(write_error)?;

    let client = reqwest::blocking::Client::builder()
        .user_agent(concat!("HoroDahDah/", env!("CARGO_PKG_VERSION")))
        .https_only(true)
        .timeout(Duration::from_secs(120))
        .build()
        .map_err(|error| error.to_string())?;
    let fetch = |url: &str| {
        client
            .get(url)
            .send()
            .and_then(reqwest::blocking::Response::error_for_status)
    };
    let mut checksum_contents = String::new();
    let checksum_bytes = fetch(&update.checksum_url)
        .map_err(|error| format!("téléchargement de l’empreinte SHA-256 : {error}"))?
        .take(1025)
        .read_to_string(&mut checksum_contents)
        .map_err(|error| format!("lecture de l’empreinte SHA-256 : {error}"))?;
    if checksum_bytes > 1024 {
        return Err("le fichier d’empreinte SHA-256 est trop grand".to_owned());
    }
    let expected = parse_checksum(&checksum_contents)?;

    let mut response = fetch(&update.download_url)
        .map_err(|error| format!("téléchargement de HoroDahDah.exe : {error}"))?;
    io::copy(&mut response, &mut file).map_err(|error| error.to_string())?;
    file.sync_all().map_err(|error| error.to_string())?;
    drop(file);

    let mut file = fs::File::open(&downloaded).map_err(|error| error.to_string())?;
    verify_checksum(&mut file, expected)?;
    let mut signature = [0; 2];
    file.seek(SeekFrom::Start(0))
        .and_then(|_| file.read_exact(&mut signature))
        .map_err(|error| error.to_string())?;
    if signature != *b"MZ" {
        return Err("le fichier téléchargé n’est pas un exécutable Windows valide".to_owned());
    }
    drop(file);

    fs::write(&updater, UPDATE_SCRIPT.as_bytes()).map_err(write_error)?;
    let powershell = std::env::var_os("SystemRoot")
        .map(std::path::PathBuf::from)
        .ok_or_else(|| "dossier système Windows introuvable".to_owned())?
        .join(r"System32\WindowsPowerShell\v1.0\powershell.exe");
    let mut child = Command::new(powershell)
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
        .arg(&executable)
        .arg(expected)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .creation_flags(0x08000000)
        .spawn()
        .map_err(|error| format!("démarrage du programme d’installation : {error}"))?;

    let deadline = Instant::now() + Duration::from_secs(15);
    let startup = loop {
        match child.try_wait() {
            Ok(Some(status)) => {
                let reason = fs::read_to_string(staging.path().join("startup-error.txt"))
                    .unwrap_or_else(|_| format!("code de sortie : {status}"));
                break Err(format!(
                    "le programme d’installation n’a pas démarré : {reason}"
                ));
            }
            Err(error) => {
                break Err(format!(
                    "surveillance du programme d’installation : {error}"
                ));
            }
            Ok(None) => {}
        }
        if ready.is_file() {
            break Ok(());
        }
        if Instant::now() >= deadline {
            break Err(
                "le programme d’installation n’a pas confirmé son démarrage à temps".to_owned(),
            );
        }
        std::thread::sleep(Duration::from_millis(100));
    };
    if startup.is_err() {
        let _ = child.kill();
        let _ = child.wait();
    } else {
        // Le script est responsable du dossier à partir du signal de démarrage.
        let _ = staging.keep();
    }
    startup
}

#[cfg(not(windows))]
pub(crate) fn download_and_install_update(update: &AvailableUpdate) -> Result<(), String> {
    let _ = (&update.download_url, &update.checksum_url);
    Err("l’installation automatique est disponible uniquement sous Windows".to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn checks_sha256_before_installing() -> Result<(), String> {
        let expected =
            parse_checksum("BA7816BF8F01CFEA414140DE5DAE2223B00361A396177A9CB410FF61F20015AD\r\n")?;
        verify_checksum(&b"abc"[..], expected)?;
        assert!(verify_checksum(&b"changed"[..], expected).is_err());
        assert!(parse_checksum("").is_err());
        assert!(parse_checksum("incorrect").is_err());
        Ok(())
    }

    fn github_asset(name: &str, state: &str) -> GitHubReleaseAsset {
        GitHubReleaseAsset {
            name: name.to_owned(),
            state: state.to_owned(),
            browser_download_url: format!("https://example.test/{name}"),
        }
    }

    #[test]
    fn waits_for_both_published_update_assets() {
        let current = semver::Version::new(2, 0, 0);
        let latest = semver::Version::new(2, 0, 1);
        for assets in [
            vec![],
            vec![github_asset("HoroDahDah.exe", "uploaded")],
            vec![github_asset("HoroDahDah.exe.sha256", "uploaded")],
            vec![
                github_asset("HoroDahDah.exe", "uploaded"),
                github_asset("HoroDahDah.exe.sha256", "starter"),
            ],
        ] {
            let release = GitHubRelease {
                tag_name: "v2.0.1".to_owned(),
                assets,
            };
            assert!(matches!(
                release_update(release, &current),
                Ok(ReleaseAvailability::Pending(version)) if version == latest,
            ));
        }

        let release = GitHubRelease {
            tag_name: "v2.0.1".to_owned(),
            assets: vec![
                github_asset("HoroDahDah.exe", "uploaded"),
                github_asset("HoroDahDah.exe.sha256", "uploaded"),
            ],
        };
        assert!(matches!(
            release_update(release, &current),
            Ok(ReleaseAvailability::Available(update)) if update.version == latest,
        ));
    }

    #[test]
    fn does_not_report_incomplete_publication_for_an_existing_version() {
        let release = GitHubRelease {
            tag_name: "v2.0.0".to_owned(),
            assets: vec![],
        };
        assert!(matches!(
            release_update(release, &semver::Version::new(2, 0, 0)),
            Ok(ReleaseAvailability::UpToDate),
        ));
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
            UPDATE_SCRIPT.find("Get-FileHash").unwrap()
                < UPDATE_SCRIPT.find("[IO.File]::Replace").unwrap()
        );
        assert!(UPDATE_SCRIPT.contains("if ($ready)"));
    }
}
