//! Updating itself. A new version comes from two places: a `Kovan-X.Y.Z.zip` put beside
//! `kovan.exe`, or the latest release of the GitHub repository named in Settings. Either is
//! installed only when the user presses the button.

use crate::store;
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::time::Duration;

pub const NOW: &str = env!("CARGO_PKG_VERSION");

#[derive(Clone, Debug, PartialEq)]
pub enum From {
    File(PathBuf),
    Web { url: String, sha256: String, name: String },
}

#[derive(Clone, Debug)]
pub struct Fresh {
    pub version: String,
    pub from: From,
}

fn number(version: &str) -> Option<[u32; 3]> {
    let mut parts = version.trim().trim_start_matches(['v', 'V']).split('.').map(|p| p.parse().ok());
    let all = [parts.next()??, parts.next()??, parts.next().unwrap_or(Some(0))?];
    parts.next().is_none().then_some(all)
}

fn newer(version: &str) -> bool {
    number(version) > number(NOW)
}

fn home() -> Option<PathBuf> {
    std::env::current_exe().ok()?.parent().map(Path::to_path_buf)
}

fn version_in(name: &str) -> Option<&str> {
    let low = name.to_lowercase();
    (low.starts_with("kovan-") && low.ends_with(".zip")).then(|| &name[6..name.len() - 4])
}

/// The newest zip in the folder, if it is newer than us.
fn beside(folder: &Path) -> Option<Fresh> {
    std::fs::read_dir(folder)
        .ok()?
        .flatten()
        .filter_map(|one| {
            let name = one.file_name().to_string_lossy().into_owned();
            let version = version_in(&name).filter(|v| newer(v))?.to_string();
            Some(Fresh { version, from: From::File(one.path()) })
        })
        .max_by_key(|f| number(&f.version))
}

fn on_github(repo: &str, base: &str) -> Result<Option<Fresh>, String> {
    let repo = repo.trim().trim_start_matches("https://github.com/").trim_matches('/');
    let plain =
        repo.split('/').count() == 2 && repo.chars().all(|c| c.is_ascii_alphanumeric() || "-_./".contains(c)) && !repo.contains("..");
    if !plain {
        return Err("the repository must be written owner/name".into());
    }
    let agent = ureq::AgentBuilder::new().timeout(Duration::from_secs(20)).build();
    let told: Value = match agent
        .get(&format!("{base}/repos/{repo}/releases/latest"))
        .set("User-Agent", "Kovan")
        .set("Accept", "application/vnd.github+json")
        .call()
    {
        Ok(answer) => answer.into_json().map_err(|e| e.to_string())?,
        Err(ureq::Error::Status(404, _)) => return Ok(None),
        Err(e) => return Err(e.to_string()),
    };
    let version = told["tag_name"].as_str().unwrap_or("").trim_start_matches(['v', 'V']).to_string();
    if !newer(&version) {
        return Ok(None);
    }
    let asset = told["assets"]
        .as_array()
        .into_iter()
        .flatten()
        .find(|a| a["name"].as_str().and_then(version_in).is_some())
        .ok_or("the release has no Kovan-….zip")?;
    let sha256 = asset["digest"]
        .as_str()
        .and_then(|d| d.strip_prefix("sha256:"))
        .ok_or("the release does not state the file's SHA-256")?
        .to_string();
    let from = From::Web { url: asset["browser_download_url"].as_str().unwrap_or("").into(), sha256, name: format!("Kovan-{version}.zip") };
    Ok(Some(Fresh { version, from }))
}

/// The repository whose release this is, written in by the workflow that built it; empty in other builds.
pub const OURS: &str = match option_env!("KOVAN_REPOSITORY") {
    Some(repo) => repo,
    None => "",
};

/// Where to look for releases: the repository named in Settings, else our own; none for "off".
fn repository<'a>(named: &'a str, ours: &'a str) -> Option<&'a str> {
    match named.trim() {
        "" => Some(ours).filter(|o| !o.is_empty()),
        off if off.eq_ignore_ascii_case("off") => None,
        named => Some(named),
    }
}

/// Is there a new version. The folder is always looked at, the internet only if there is a repository.
pub fn look(repo: &str) -> Result<Option<Fresh>, String> {
    let near = home().and_then(|h| beside(&h));
    let Some(repo) = repository(repo, OURS) else { return Ok(near) };
    let far = on_github(repo, "https://api.github.com")?;
    Ok([near, far].into_iter().flatten().max_by_key(|f| number(&f.version)))
}

/// Opens the zip and puts its files in place. Running programs cannot be deleted but can be renamed:
/// the old one becomes `.old`, the new one takes its place, the old ones are deleted at the next start.
pub fn install(fresh: &Fresh) -> Result<PathBuf, String> {
    let home = home().ok_or("Kovan's folder was not found")?;
    let bytes = match &fresh.from {
        From::File(path) => std::fs::read(path).map_err(|e| e.to_string())?,
        From::Web { url, sha256, name } => {
            if !url.starts_with("https://") {
                return Err("the download address is not https".into());
            }
            let agent = ureq::AgentBuilder::new().timeout(Duration::from_secs(600)).build();
            let mut bytes = vec![];
            agent
                .get(url)
                .set("User-Agent", "Kovan")
                .call()
                .map_err(|e| e.to_string())?
                .into_reader()
                .take(300 << 20)
                .read_to_end(&mut bytes)
                .map_err(|e| e.to_string())?;
            let real: String = Sha256::digest(&bytes).iter().map(|b| format!("{b:02x}")).collect();
            if !real.eq_ignore_ascii_case(sha256) {
                return Err("the downloaded file is not the one the release states (SHA-256 differs)".into());
            }
            let _ = std::fs::write(home.join(name), &bytes);
            bytes
        }
    };
    unpack(&bytes, &home)?;
    store::log("update", serde_json::json!({"from": NOW, "to": fresh.version}));
    Ok(home.join("kovan.exe"))
}

fn unpack(bytes: &[u8], home: &Path) -> Result<(), String> {
    let mut zip = zip::ZipArchive::new(std::io::Cursor::new(bytes)).map_err(|e| e.to_string())?;
    // First all of it into memory and through the checks: half a zip must not leave half an installation.
    let mut files = vec![];
    for n in 0..zip.len() {
        let mut one = zip.by_index(n).map_err(|e| e.to_string())?;
        let path = one.enclosed_name().ok_or("the zip holds a path outside its folder")?;
        let Ok(inside) = path.strip_prefix("Kovan").map(Path::to_path_buf) else { return Err("this is not a Kovan package".into()) };
        if one.is_dir() || inside.as_os_str().is_empty() {
            continue;
        }
        let mut data = vec![];
        one.read_to_end(&mut data).map_err(|e| e.to_string())?;
        files.push((inside, data));
    }
    for need in ["kovan.exe", "kovan-cli.exe"] {
        if !files.iter().any(|(p, data)| p == Path::new(need) && data.starts_with(b"MZ")) {
            return Err(format!("the package has no {need}"));
        }
    }
    // What was written, and where the file that stood there went.
    let mut moved: Vec<(PathBuf, Option<PathBuf>)> = vec![];
    let put = |moved: &mut Vec<(PathBuf, Option<PathBuf>)>| -> Result<(), String> {
        for (inside, data) in &files {
            let place = home.join(inside);
            if std::fs::read(&place).is_ok_and(|old| old == *data) {
                continue;
            }
            std::fs::create_dir_all(place.parent().unwrap()).map_err(|e| e.to_string())?;
            if place.exists() {
                let old = PathBuf::from(format!("{}.old", place.display()));
                let _ = std::fs::remove_file(&old);
                std::fs::rename(&place, &old).map_err(|e| format!("{}: {e}", inside.display()))?;
                moved.push((place.clone(), Some(old)));
            } else {
                moved.push((place.clone(), None));
            }
            std::fs::write(&place, data).map_err(|e| format!("{}: {e}", inside.display()))?;
        }
        Ok(())
    };
    put(&mut moved).inspect_err(|_| {
        // It did not work: put the old ones back.
        for (place, old) in moved.iter().rev() {
            let _ = std::fs::remove_file(place);
            if let Some(old) = old {
                let _ = std::fs::rename(old, place);
            }
        }
    })
}

/// Old files left from an update.
pub fn sweep() {
    fn clean(folder: &Path, deep: u8) {
        for one in std::fs::read_dir(folder).into_iter().flatten().flatten() {
            let path = one.path();
            if path.is_dir() && deep > 0 && path.file_name().is_some_and(|n| n == "source" || n == "src" || n == "voice-models") {
                clean(&path, deep - 1);
            } else if path.extension().is_some_and(|e| e == "old") {
                let _ = std::fs::remove_file(path);
            }
        }
    }
    if let Some(home) = home() {
        clean(&home, 3);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    fn package(files: &[(&str, &[u8])]) -> Vec<u8> {
        let mut zip = zip::ZipWriter::new(std::io::Cursor::new(vec![]));
        for (name, data) in files {
            zip.start_file(*name, zip::write::SimpleFileOptions::default()).unwrap();
            zip.write_all(data).unwrap();
        }
        zip.finish().unwrap().into_inner()
    }

    #[test]
    fn versions_compare_as_numbers() {
        assert!(number("0.10.0") > number("0.9.9") && number("v1.2").is_some() && number("1.x").is_none());
        assert!(!newer(NOW) && newer("99.0.0") && !newer("abc"));
        assert_eq!(version_in("Kovan-1.2.3.zip"), Some("1.2.3"));
        assert_eq!(version_in("kovan.zip"), None);
        assert_eq!(
            (repository(" ", "a/b"), repository("", ""), repository("Off", "a/b"), repository("c/d", "a/b")),
            (Some("a/b"), None, None, Some("c/d"))
        );
    }

    #[test]
    fn a_release_must_state_its_sum() {
        let door = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let base = format!("http://127.0.0.1:{}", door.local_addr().unwrap().port());
        std::thread::spawn(move || {
            let asset = |digest: &str| {
                format!(
                    r#"{{"tag_name":"v99.1.0","assets":[{{"name":"notes.txt"}},{{"name":"Kovan-99.1.0.zip","browser_download_url":"https://x/y.zip"{digest}}}]}}"#
                )
            };
            for (n, guest) in door.incoming().flatten().enumerate() {
                let mut guest = guest;
                let _ = guest.read(&mut [0u8; 2000]);
                let body = [asset(r#","digest":"sha256:ab""#), asset(""), r#"{"tag_name":"v0.0.1","assets":[]}"#.into()][n.min(2)].clone();
                let _ = write!(guest, "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len());
            }
        });
        let found = on_github("https://github.com/a/b/", &base).unwrap().unwrap();
        assert_eq!(
            (found.version.as_str(), &found.from),
            ("99.1.0", &From::Web { url: "https://x/y.zip".into(), sha256: "ab".into(), name: "Kovan-99.1.0.zip".into() })
        );
        assert!(on_github("a/b", &base).is_err());
        assert!(on_github("a/b", &base).unwrap().is_none());
        for bad in ["a", "a/b/c", "../b", "a/b?x=1"] {
            assert!(on_github(bad, &base).is_err(), "{bad}");
        }
    }

    #[test]
    fn a_package_replaces_and_a_bad_one_changes_nothing() {
        let home = std::env::temp_dir().join(format!("kovan-package-{}", std::process::id()));
        std::fs::create_dir_all(&home).unwrap();
        std::fs::write(home.join("kovan.exe"), b"MZ old").unwrap();
        std::fs::write(home.join("mine.txt"), b"x").unwrap();
        let read = |name: &str| std::fs::read(home.join(name)).unwrap();
        for bad in [
            package(&[("Kovan/kovan.exe", b"MZ new")]),
            package(&[("Other/kovan.exe", b"MZ new")]),
            package(&[("Kovan/../../bad.exe", b"MZ"), ("Kovan/kovan.exe", b"MZ"), ("Kovan/kovan-cli.exe", b"MZ")]),
            // (mine.txt is a file, so the last one cannot be written.)
            package(&[("Kovan/kovan.exe", b"MZ new"), ("Kovan/kovan-cli.exe", b"MZ cli"), ("Kovan/mine.txt/x", b"x")]),
            b"not a zip".to_vec(),
        ] {
            assert!(unpack(&bad, &home).is_err());
            assert_eq!(read("kovan.exe"), b"MZ old");
            assert!(!home.join("kovan-cli.exe").exists());
        }
        unpack(&package(&[("Kovan/kovan.exe", b"MZ new"), ("Kovan/kovan-cli.exe", b"MZ cli"), ("Kovan/source/src/a.rs", b"a")]), &home)
            .unwrap();
        assert_eq!(
            (read("kovan.exe"), read("kovan.exe.old"), read("mine.txt"), read("source/src/a.rs")),
            (b"MZ new".to_vec(), b"MZ old".to_vec(), b"x".to_vec(), b"a".to_vec())
        );
        std::fs::remove_dir_all(&home).unwrap();
    }
}
