#![allow(dead_code)]

use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use crate::proc::*;
use crate::state::*;
use crate::tgproxy::download_file;
use crate::ui::*;
use crate::win::pid_alive;
use crate::win::CREATE_NO_WINDOW;

const KEEP_LIST: [&str; 4] = [
    "ipset-all.txt",
    "list-general-user.txt",
    "list-exclude-user.txt",
    "ipset-exclude-user.txt",
];

fn temp_dir(tag: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!(
        "{}_{}_{}",
        tag,
        std::process::id(),
        Instant::now().elapsed().as_nanos()
    ));
    let _ = std::fs::create_dir_all(&d);
    d
}

fn copy_tree(src: &Path, dst: &Path, skip: &[&str]) -> (usize, Vec<String>) {
    let mut copied = 0usize;
    let mut failed = Vec::new();
    copy_tree_inner(src, dst, skip, &mut copied, &mut failed);
    (copied, failed)
}

fn copy_tree_inner(
    src: &Path,
    dst: &Path,
    skip: &[&str],
    copied: &mut usize,
    failed: &mut Vec<String>,
) {
    if !dst.exists() {
        let _ = std::fs::create_dir_all(dst);
    }
    let rd = match std::fs::read_dir(src) {
        Ok(rd) => rd,
        Err(_) => return,
    };
    for e in rd.flatten() {
        let name = e.file_name().to_string_lossy().to_string();
        if skip.contains(&name.as_str()) {
            continue;
        }
        let path = e.path();
        if path.is_dir() {
            copy_tree_inner(&path, &dst.join(&name), skip, copied, failed);
        } else {
            let target = dst.join(&name);
            match std::fs::copy(&path, &target) {
                Ok(_) => *copied += 1,
                Err(_) => failed.push(name),
            }
        }
    }
}

fn save_user_files(p: &P, tmp: &Path) -> Vec<(PathBuf, PathBuf)> {
    let mut saved = Vec::new();
    for f in KEEP_LIST {
        let src = p.zapret_lists.join(f);
        if src.exists() {
            let bak = tmp.join(f);
            if std::fs::copy(&src, &bak).is_ok() {
                saved.push((src, bak));
            }
        }
    }
    for flag in [
        p.zapret.join("utils").join("game_filter.enabled"),
        p.zapret.join("utils").join("check_updates.enabled"),
    ] {
        if flag.exists() {
            let name = flag
                .file_name()
                .map(|f| f.to_string_lossy().to_string())
                .unwrap_or_default();
            let bak = tmp.join(format!("flag__{}", name));
            if std::fs::copy(&flag, &bak).is_ok() {
                saved.push((flag, bak));
            }
        }
    }
    saved
}

fn restore_user_files(saved: &[(PathBuf, PathBuf)]) -> usize {
    let mut failed = 0;
    for (dst, bak) in saved {
        if let Some(dir) = dst.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        if std::fs::copy(bak, dst).is_err() {
            failed += 1;
        }
    }
    failed
}

fn extract(archive: &Path, dest: &Path, gz: bool) -> Result<(), String> {
    let mut args: Vec<&str> = Vec::new();
    if gz {
        args.push("-xzf");
    } else {
        args.push("-xf");
    }
    let a = archive.to_string_lossy().to_string();
    let d = dest.to_string_lossy().to_string();
    args.push(&a);
    args.push("-C");
    args.push(&d);
    let st = std::process::Command::new("tar.exe")
        .args(&args)
        .creation_flags(CREATE_NO_WINDOW)
        .status()
        .map_err(|e| e.to_string())?;
    if st.success() {
        Ok(())
    } else {
        Err(format!("tar extraction failed ({})", st))
    }
}

fn first_dir(path: &Path) -> Option<PathBuf> {
    std::fs::read_dir(path)
        .ok()?
        .flatten()
        .map(|e| e.path())
        .find(|p| p.is_dir())
}

fn zip_cache_path(p: &P, tag: &str) -> PathBuf {
    let safe: String = tag
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '.' || c == '-' || c == '_' {
                c
            } else {
                '_'
            }
        })
        .collect();
    p.zapret.join("versions").join(format!("{}.zip", safe))
}

pub fn zapret_zip_cached(p: &P, tag: &str) -> bool {
    zip_cache_path(p, tag).exists()
}

fn zip_url_of(rel: &serde_json::Value) -> Option<String> {
    rel["assets"].as_array().and_then(|a| {
        a.iter().find_map(|asset| {
            let name = asset["name"].as_str().unwrap_or("");
            if name.to_lowercase().ends_with(".zip") {
                asset["browser_download_url"]
                    .as_str()
                    .map(|s| s.to_string())
            } else {
                None
            }
        })
    })
}

pub fn fetch_zapret_versions() -> Vec<(String, String)> {
    let mut out = Vec::new();
    let json: serde_json::Value = match ureq::get(
        "https://api.github.com/repos/Flowseal/zapret-discord-youtube/releases?per_page=15",
    )
    .set("User-Agent", "unlock-internet")
    .set("Accept", "application/vnd.github+json")
    .call()
    {
        Ok(r) => match r.into_json::<serde_json::Value>() {
            Ok(v) => v,
            Err(_) => return out,
        },
        Err(_) => return out,
    };
    if let Some(arr) = json.as_array() {
        for rel in arr {
            let tag = match rel["tag_name"].as_str() {
                Some(t) => t.to_string(),
                None => continue,
            };
            if let Some(url) = zip_url_of(rel) {
                out.push((tag, url));
            }
        }
    }
    out
}

fn latest_zapret_release() -> Result<(String, String), String> {
    let json: serde_json::Value =
        ureq::get("https://api.github.com/repos/Flowseal/zapret-discord-youtube/releases/latest")
            .set("User-Agent", "unlock-internet")
            .set("Accept", "application/vnd.github+json")
            .call()
            .map_err(|e| e.to_string())?
            .into_json()
            .map_err(|e| e.to_string())?;
    let tag = json["tag_name"].as_str().unwrap_or("?").to_string();
    let zip_url = zip_url_of(&json).ok_or_else(|| "no .zip asset in latest release".to_string())?;
    Ok((tag, zip_url))
}

pub fn update_zapret(p: &P) -> bool {
    write_c("   updating zapret — fetching latest version...", CYAN);
    let (tag, zip_url) = match latest_zapret_release() {
        Ok(v) => v,
        Err(e) => {
            write_c(
                &format!("   [X] failed to fetch latest version info: {}", e),
                RED,
            );
            return false;
        }
    };
    write_c(&format!("   latest zapret version: {}", tag), GRAY);
    install_zapret_version(p, &tag, &zip_url)
}

pub fn install_zapret_version(p: &P, tag: &str, zip_url: &str) -> bool {
    if let Some(rec) = zap_slot().lock().unwrap().as_ref() {
        if pid_alive(rec.pid) {
            write_c("   stopping zapret before update...", YELLOW);
            crate::zapret::stop_zapret(p);
            std::thread::sleep(Duration::from_millis(600));
        }
    }
    if count_procs("winws.exe") > 0 {
        taskkill_image("winws.exe");
        std::thread::sleep(Duration::from_millis(500));
    }
    for sv in ["WinDivert14", "WinDivert"] {
        net_stop(sv);
    }
    std::thread::sleep(Duration::from_millis(400));

    let tmp = temp_dir("zapret_update");
    let d = tmp.join("extract");
    let _ = std::fs::create_dir_all(&d);

    let result: Result<(), String> = (|| {
        let cache = zip_cache_path(p, tag);
        let zip = if cache.exists() {
            write_c(
                &format!("   {} already downloaded — using cache", tag),
                GRAY,
            );
            cache
        } else {
            let tmpzip = tmp.join("zapret.zip");
            write_c(&format!("   downloading {} ...", tag), CYAN);
            download_file(zip_url, &tmpzip)?;
            let size = std::fs::metadata(&tmpzip).map(|m| m.len()).unwrap_or(0);
            write_c(
                &format!(
                    "   downloaded {:.1} MB, extracting...",
                    size as f64 / 1_048_576.0
                ),
                GRAY,
            );
            if let Some(dir) = cache.parent() {
                let _ = std::fs::create_dir_all(dir);
            }
            let _ = std::fs::copy(&tmpzip, &cache);
            tmpzip
        };
        extract(&zip, &d, false)?;
        let mut root = first_dir(&d).unwrap_or_else(|| d.clone());
        if !root.join("bin").exists() {
            root = d.clone();
        }
        let saved = save_user_files(p, &tmp);
        write_c("   replacing files...", CYAN);
        let (_, mut failed) = copy_tree(&root.join("bin"), &p.zapret_bin, &[]);
        let (_, mut f2) = copy_tree(&root.join("lists"), &p.zapret_lists, &[]);
        failed.append(&mut f2);
        if root.join("utils").exists() {
            let (_, mut f3) = copy_tree(&root.join("utils"), &p.zapret.join("utils"), &[]);
            failed.append(&mut f3);
        }
        if let Ok(rd) = std::fs::read_dir(&root) {
            for e in rd.flatten() {
                let path = e.path();
                let name = path
                    .file_name()
                    .map(|f| f.to_string_lossy().to_string())
                    .unwrap_or_default();
                let lower = name.to_lowercase();
                if (lower.ends_with(".bat") || lower == "license.txt")
                    && path.is_file()
                    && std::fs::copy(&path, p.zapret.join(&name)).is_err()
                {
                    failed.push(name);
                }
            }
        }
        let restore_failed = restore_user_files(&saved);
        if restore_failed > 0 {
            write_c(
                &format!(
                    "   [!] {} user setting(s) could not be restored",
                    restore_failed
                ),
                YELLOW,
            );
        }
        if !failed.is_empty() {
            write_c(
                &format!(
                    "   [!] failed to replace {} locked file(s): {}",
                    failed.len(),
                    failed.join(", ")
                ),
                YELLOW,
            );
            write_c(
                "      reboot the system and retry the update (WinDivert driver held the file)",
                GRAY,
            );
        } else {
            write_c(&format!("   [ok] zapret updated to {}", tag), GREEN);
        }
        add_log(
            &format!("[mgr] zapret updated to {} ({} locked)", tag, failed.len()),
            GREEN,
        );
        let _ = std::fs::write(p.zapret.join(".version"), tag);
        Ok(())
    })();

    let _ = std::fs::remove_dir_all(&tmp);
    if let Err(e) = result {
        write_c(&format!("   [X] update failed: {}", e), RED);
        add_log(&format!("[mgr] zapret update FAILED: {}", e), RED);
        return false;
    }
    true
}

pub fn update_unlock_internet(p: &P) -> bool {
    write_c("   checking unlock-internet updates...", CYAN);
    let sha: String =
        match ureq::get("https://api.github.com/repos/vp-programs/unlock-internet/commits/HEAD")
            .set("User-Agent", "unlock-internet")
            .set("Accept", "application/vnd.github+json")
            .call()
        {
            Ok(r) => match r.into_json::<serde_json::Value>() {
                Ok(v) => match v["sha"].as_str() {
                    Some(s) => s.to_string(),
                    None => {
                        write_c("   [X] cannot read repository", RED);
                        return false;
                    }
                },
                Err(e) => {
                    write_c(&format!("   [X] cannot read repository: {}", e), RED);
                    return false;
                }
            },
            Err(e) => {
                write_c(&format!("   [X] cannot read repository: {}", e), RED);
                return false;
            }
        };
    let local_file = p.root.join(".version-gh");
    let local = std::fs::read_to_string(&local_file)
        .map(|s| s.trim().to_string())
        .unwrap_or_default();
    if local == sha {
        write_c(
            &format!(
                "   [ok] already up to date ({}...)",
                &sha[..sha.len().min(10)]
            ),
            GREEN,
        );
        add_log("[mgr] unlock-internet: up to date", GREEN);
        return true;
    }
    let local_show = if local.is_empty() {
        "(first run)".to_string()
    } else if local.len() > 12 {
        format!("{}...", &local[..12])
    } else {
        local.clone()
    };
    write_c(&format!("   local : {}", local_show), GRAY);
    write_c(
        &format!("   remote: {}...", &sha[..sha.len().min(12)]),
        GRAY,
    );
    let a = prompt_choice("   update? [Y/n] ")
        .unwrap_or_default()
        .to_lowercase();
    if !a.is_empty() && a != "y" && a != "yes" {
        write_c("   cancelled", YELLOW);
        return false;
    }

    write_c("   stopping services + unmounting WinDivert...", YELLOW);
    crate::zapret::stop_zapret(p);
    crate::tgproxy::stop_tgproxy(p);
    for sv in ["WinDivert14", "WinDivert"] {
        net_stop(sv);
    }
    std::thread::sleep(Duration::from_millis(600));

    let tmp = temp_dir("uia_keep");
    let saved = save_user_files(p, &tmp);

    let result: Result<usize, String> = (|| {
        let tar_gz = tmp.join("repo.tar.gz");
        let work = tmp.join("extract");
        let _ = std::fs::create_dir_all(&work);
        write_c(
            &format!(
                "   downloading latest (commit {}...)",
                &sha[..sha.len().min(10)]
            ),
            GRAY,
        );
        let url = format!(
            "https://api.github.com/repos/vp-programs/unlock-internet/tarball/{}",
            sha
        );
        download_file(&url, &tar_gz)?;
        let meta = std::fs::metadata(&tar_gz).map(|m| m.len()).unwrap_or(0);
        if meta < 64 {
            return Err("download failed (empty file)".into());
        }
        write_c(
            &format!(
                "   {:.1} MB downloaded, extracting...",
                meta as f64 / 1_048_576.0
            ),
            GRAY,
        );
        extract(&tar_gz, &work, true)?;
        let mut top = first_dir(&work).unwrap_or_else(|| work.clone());
        if !top.join("version.txt").exists() && !top.join("unlock-internet.bat").exists() {
            top = work.clone();
        }
        let (copied, failed) = copy_tree(&top, &p.root, &[".git"]);
        if !failed.is_empty() {
            write_c(
                &format!(
                    "   [!] could not overwrite {} file(s): {}",
                    failed.len(),
                    failed.join(", ")
                ),
                YELLOW,
            );
            write_c(
                "      they may be locked (running .exe) — restart the app after update",
                GRAY,
            );
        }
        Ok(copied)
    })();

    let restore_failed = restore_user_files(&saved);
    let _ = std::fs::remove_dir_all(&tmp);
    if restore_failed > 0 {
        write_c(
            &format!(
                "   [!] {} user setting(s) could not be restored",
                restore_failed
            ),
            YELLOW,
        );
    }

    match result {
        Ok(copied) => {
            let _ = std::fs::write(&local_file, &sha);
            write_c(
                &format!(
                    "   [ok] unlock-internet updated to {}... ({} files)",
                    &sha[..sha.len().min(10)],
                    copied
                ),
                GREEN,
            );
            add_log(
                &format!(
                    "[mgr] unlock-internet updated to {}",
                    &sha[..sha.len().min(10)]
                ),
                GREEN,
            );
            true
        }
        Err(e) => {
            write_c(&format!("   [X] update failed: {}", e), RED);
            false
        }
    }
}
