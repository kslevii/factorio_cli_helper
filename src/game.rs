use crate::config::Config;
use crate::data::Db;
use crate::i18n::{Lang, tr};
use anyhow::{Context, Result, bail};
use serde_json::{Value, json};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Duration, Instant};

const TIMEOUT: Duration = Duration::from_secs(180);
// Without steam_appid.txt in the working directory the game restarts itself through the Steam client.
const STEAM_APP_ID: &str = "427520";
const ICON_KINDS: [&str; 5] = ["item", "fluid", "recipe", "entity", "quality"];

#[derive(Debug, Clone)]
pub struct Install {
    pub exe: PathBuf,
    pub read_data: PathBuf,
    pub user_dir: PathBuf,
}

impl Install {
    fn at(path: &Path, home: &Path) -> Option<Install> {
        let candidates = [
            path.to_path_buf(),
            path.join("Contents/MacOS/factorio"),
            path.join("factorio.app/Contents/MacOS/factorio"),
            path.join("bin/x64/factorio"),
        ];
        let exe = candidates.into_iter().find(|p| p.is_file())?;
        let read_data = exe.ancestors().skip(1).take(3).map(|p| p.join("data")).find(|p| p.join("base").is_dir())?;
        let root = read_data.parent()?;
        let user_dir = [
            home.join("Library/Application Support/factorio"),
            home.join(".factorio"),
            root.to_path_buf(),
        ]
        .into_iter()
        .find(|p| p.join("saves").is_dir())
        .unwrap_or_else(|| home.join(".factorio"));
        Some(Install { exe, read_data, user_dir })
    }

    fn expansion_mods(&self) -> Vec<String> {
        let official = fs::read_dir(&self.read_data).into_iter().flatten().flatten();
        official
            .filter_map(|entry| {
                let info = fs::read_to_string(entry.path().join("info.json")).ok()?;
                let info: Value = serde_json::from_str(&info).ok()?;
                (info["expansion_required"] == true).then(|| info["name"].as_str().map(String::from))?
            })
            .collect()
    }

    pub fn version(&self) -> Result<String> {
        let path = self.read_data.join("base/info.json");
        let text = fs::read_to_string(&path).with_context(|| tr!("cannot read {path}", path = path.display()))?;
        let info: Value = serde_json::from_str(&text)?;
        Ok(info["version"].as_str().unwrap_or("0.0.0").to_string())
    }
}

pub fn find_install(config: &Config) -> Result<Install> {
    let home = PathBuf::from(std::env::var_os("HOME").unwrap_or_default());
    if let Some(path) = &config.factorio {
        return Install::at(path, &home)
            .with_context(|| tr!("no Factorio at {path} (setting factorio)", path = path.display()));
    }
    let places = [
        home.join("Library/Application Support/Steam/steamapps/common/Factorio"),
        PathBuf::from("/Applications/factorio.app"),
        home.join("Applications/factorio.app"),
        home.join(".steam/steam/steamapps/common/Factorio"),
        home.join(".local/share/Steam/steamapps/common/Factorio"),
        home.join("factorio"),
    ];
    places
        .iter()
        .find_map(|p| Install::at(p, &home))
        .with_context(|| tr!("Factorio not found. Set the path: fac set factorio /path/to/factorio"))
}

pub fn dump(install: &Install, space_age: bool) -> Result<Db> {
    // The game runs only one --dump-* flag per launch and writes titles in one language.
    let (data, names) = std::thread::scope(|s| {
        let play = |lang: Lang, flag: &'static str| {
            s.spawn(move || {
                let run = RunDir::new(install, lang, space_age, None)?;
                run.play(install, &[flag])?;
                Ok::<_, anyhow::Error>(run)
            })
        };
        let data = play(Lang::En, "--dump-data");
        let names = Lang::ALL.map(|lang| (lang, play(lang, "--dump-prototype-locale")));
        (data.join().expect("export thread"), names.map(|(lang, run)| (lang, run.join().expect("export thread"))))
    });
    let data = data?;
    let dump = data.read_json("data-raw-dump.json")?;
    let names = names.into_iter().map(|(lang, run)| Ok((lang, run?))).collect::<Result<Vec<_>>>()?;
    let folders: Vec<(Lang, PathBuf)> = names.iter().map(|(lang, run)| (*lang, run.output())).collect();
    let mut db = Db::from_dump(&dump, &folders, &install.version()?)?;
    db.space_age = data.has_mod("space-age");
    Ok(db)
}

pub fn dump_icons(install: &Install, target: &Path) -> Result<()> {
    let run = RunDir::new(install, Lang::En, true, None)?;
    run.play(install, &["--dump-icon-sprites"])?;
    replace_icons(&run.output(), target)
}

fn replace_icons(from: &Path, target: &Path) -> Result<()> {
    let name = target.file_name().and_then(|n| n.to_str()).context("wrong icon folder")?;
    let parent = target.parent().context("wrong icon folder")?;
    fs::create_dir_all(parent).with_context(|| format!("cannot create {}", parent.display()))?;
    let fresh = parent.join(format!(".{name}.new-{}", std::process::id()));
    let old = parent.join(format!(".{name}.old-{}", std::process::id()));
    let copied = (|| {
        fs::create_dir(&fresh)?;
        let mut files = 0;
        for kind in ICON_KINDS {
            let source = from.join(kind);
            if !source.is_dir() {
                continue;
            }
            fs::create_dir(fresh.join(kind))?;
            for entry in fs::read_dir(&source)? {
                let path = entry?.path();
                if let (true, Some(file)) = (path.extension().is_some_and(|e| e == "png"), path.file_name()) {
                    fs::copy(&path, fresh.join(kind).join(file))?;
                    files += 1;
                }
            }
        }
        if files == 0 {
            bail!("the game exported no icons");
        }
        if target.exists() {
            fs::rename(target, &old)?;
        }
        if let Err(e) = fs::rename(&fresh, target) {
            let _ = fs::rename(&old, target);
            return Err(e.into());
        }
        Ok(())
    })();
    let _ = fs::remove_dir_all(if copied.is_ok() { &old } else { &fresh });
    copied.with_context(|| format!("cannot write icons to {}", target.display()))
}

pub(crate) struct ExtraMod {
    pub name: &'static str,
    pub files: Vec<(&'static str, String)>,
}

pub(crate) struct RunDir {
    root: PathBuf,
}

impl Drop for RunDir {
    fn drop(&mut self) {
        // The player's mods are symlinks here: remove_dir_all deletes the links and does not follow them.
        let _ = fs::remove_dir_all(&self.root);
    }
}

impl RunDir {
    pub(crate) fn new(install: &Install, lang: Lang, space_age: bool, extra: Option<ExtraMod>) -> Result<RunDir> {
        static COUNTER: AtomicU32 = AtomicU32::new(0);
        let id = COUNTER.fetch_add(1, Ordering::Relaxed);
        let run = RunDir { root: std::env::temp_dir().join(format!("fac-{}-{id}", std::process::id())) };
        fs::create_dir(&run.root).with_context(|| tr!("cannot create folder {path}", path = run.root.display()))?;
        fs::create_dir(run.root.join("write"))?;
        fs::create_dir(run.mods())?;
        fs::write(
            run.root.join("config.ini"),
            format!(
                "[path]\nread-data={}\nwrite-data={}\n[general]\nlocale={}\n",
                install.read_data.display(),
                run.root.join("write").display(),
                lang.code()
            ),
        )?;
        fs::write(run.root.join("steam_appid.txt"), STEAM_APP_ID)?;
        let disabled = if space_age { vec![] } else { install.expansion_mods() };
        run.link_mods(&install.user_dir.join("mods"), &disabled, extra)?;
        Ok(run)
    }

    fn mods(&self) -> PathBuf {
        self.root.join("mods")
    }

    pub(crate) fn path(&self, name: &str) -> PathBuf {
        self.root.join(name)
    }

    pub(crate) fn output(&self) -> PathBuf {
        self.root.join("write/script-output")
    }

    pub(crate) fn read_json(&self, name: &str) -> Result<Value> {
        let path = self.output().join(name);
        let file = fs::File::open(&path).with_context(|| tr!("the game did not create {name}", name = name))?;
        serde_json::from_reader(std::io::BufReader::new(file)).with_context(|| tr!("cannot parse {name}", name = name))
    }

    // The game rewrites mod-list.json on start and adds the official mods it has found.
    fn has_mod(&self, name: &str) -> bool {
        let list = fs::read_to_string(self.mods().join("mod-list.json")).unwrap_or_default();
        let list: Value = serde_json::from_str(&list).unwrap_or_default();
        list["mods"].as_array().is_some_and(|mods| mods.iter().any(|m| m["name"] == name && m["enabled"] == true))
    }

    fn link_mods(&self, from: &Path, disabled: &[String], extra: Option<ExtraMod>) -> Result<()> {
        let mut list = json!({"mods": []});
        for entry in fs::read_dir(from).into_iter().flatten().flatten() {
            let (path, name) = (entry.path(), entry.file_name());
            match name.to_str() {
                Some("mod-list.json") => {
                    if let Some(v) = fs::read_to_string(&path).ok().and_then(|t| serde_json::from_str(&t).ok()) {
                        list = v;
                    }
                }
                // A copy, not a link: the game rewrites this file on exit.
                Some("mod-settings.dat") => {
                    fs::copy(&path, self.mods().join(name))?;
                }
                Some(n) if !n.starts_with('.') => symlink(&path, &self.mods().join(name))?,
                _ => {}
            }
        }
        if let Some(mods) = list["mods"].as_array_mut() {
            mods.retain(|m| disabled.iter().all(|name| m["name"] != **name));
            mods.extend(disabled.iter().map(|name| json!({"name": name, "enabled": false})));
        }
        if let Some(extra) = extra {
            let dir = self.mods().join(extra.name);
            fs::create_dir(&dir)?;
            for (file, text) in &extra.files {
                fs::write(dir.join(file), text)?;
            }
            if let Some(mods) = list["mods"].as_array_mut() {
                mods.push(json!({"name": extra.name, "enabled": true}));
            }
        }
        fs::write(self.mods().join("mod-list.json"), serde_json::to_string(&list)?)?;
        Ok(())
    }

    pub(crate) fn play(&self, install: &Install, args: &[&str]) -> Result<()> {
        let log_path = self.root.join("run.log");
        let log = fs::File::create(&log_path)?;
        let mut child = Command::new(&install.exe)
            .arg("--config")
            .arg(self.root.join("config.ini"))
            .arg("--mod-directory")
            .arg(self.mods())
            .args(args)
            .current_dir(&self.root)
            .stdin(Stdio::null())
            .stderr(log.try_clone()?)
            .stdout(log)
            .spawn()
            .with_context(|| tr!("cannot start {path}", path = install.exe.display()))?;
        let started = Instant::now();
        let status = loop {
            if let Some(status) = child.try_wait()? {
                break status;
            }
            if started.elapsed() > TIMEOUT {
                let _ = child.kill();
                let _ = child.wait();
                bail!(tr!("Factorio did not finish in {seconds} s", seconds = TIMEOUT.as_secs()));
            }
            std::thread::sleep(Duration::from_millis(20));
        };
        let log = String::from_utf8_lossy(&fs::read(&log_path).unwrap_or_default()).into_owned();
        // The benchmark can exit with code 0 after a script error.
        if let Some(problem) = log_error(&log) {
            bail!("Factorio: {problem}");
        }
        if !status.success() {
            let tail: Vec<&str> = log.lines().rev().take(5).collect();
            let tail = tail.into_iter().rev().collect::<Vec<_>>().join("\n");
            bail!(tr!("Factorio exited with an error ({status}):\n{tail}", status = status, tail = tail));
        }
        Ok(())
    }
}

fn log_error(log: &str) -> Option<String> {
    if log.contains("Steam requires game restart") {
        return Some(tr!("Steam restarts the game instead of letting it run. Start the Steam client and try again"));
    }
    let lines: Vec<&str> = log.lines().collect();
    let at = lines.iter().position(|l| {
        let l = l.trim_start_matches(|c: char| c.is_ascii_digit() || c == '.' || c == ' ');
        l.starts_with("Error ") || l.starts_with("Error:") || l.starts_with("Failed to load")
    })?;
    let clean = |l: &str| l.trim_start_matches(|c: char| c.is_ascii_digit() || c == '.' || c == ' ').trim().to_string();
    let more = lines[at + 1..].iter().take(3).take_while(|l| !l.trim_start().starts_with(|c: char| c.is_ascii_digit()));
    Some(std::iter::once(clean(lines[at])).chain(more.map(|l| clean(l))).collect::<Vec<_>>().join("\n"))
}

#[cfg(unix)]
fn symlink(from: &Path, to: &Path) -> Result<()> {
    std::os::unix::fs::symlink(from, to).with_context(|| tr!("cannot link the mod {path}", path = from.display()))
}

#[cfg(windows)]
fn symlink(from: &Path, to: &Path) -> Result<()> {
    if from.is_dir() { std::os::windows::fs::symlink_dir(from, to)? } else { fs::copy(from, to).map(|_| ())? }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::{Install, RunDir, log_error, replace_icons};
    use crate::i18n::Lang;
    use serde_json::{Value, json};
    use std::fs;

    #[test]
    fn finds_script_error_with_details() {
        let log = "   1.2 Loading map\n   1.3 Error MainLoop.cpp:1: Exception at tick 60\nattempt to index nil\n   1.4 Goodbye\n";
        assert_eq!(log_error(log).unwrap(), "Error MainLoop.cpp:1: Exception at tick 60\nattempt to index nil");
        assert_eq!(log_error("   0.1 Factorio initialised\n   0.2 Goodbye\n"), None);
        assert!(log_error("Steam requires game restart, restarting...\n").unwrap().contains("Steam"));
    }

    #[test]
    fn expansion_mods_are_disabled_only_in_the_copy() {
        let root = std::env::temp_dir().join(format!("fac-mods-{}", std::process::id()));
        let install = Install { exe: root.join("exe"), read_data: root.join("data"), user_dir: root.join("user") };
        for (name, expansion) in [("base", false), ("space-age", true), ("quality", true)] {
            fs::create_dir_all(install.read_data.join(name)).unwrap();
            let info = json!({"name": name, "expansion_required": expansion});
            fs::write(install.read_data.join(name).join("info.json"), info.to_string()).unwrap();
        }
        fs::create_dir_all(install.user_dir.join("mods")).unwrap();
        let list = json!({"mods": [{"name": "base", "enabled": true}, {"name": "space-age", "enabled": true}, {"name": "other", "enabled": true}]});
        let original = install.user_dir.join("mods/mod-list.json");
        fs::write(&original, list.to_string()).unwrap();

        let with = RunDir::new(&install, Lang::En, true, None).unwrap();
        assert!(with.has_mod("space-age") && with.has_mod("other"));
        let without = RunDir::new(&install, Lang::En, false, None).unwrap();
        assert!(without.has_mod("base") && without.has_mod("other") && !without.has_mod("space-age"));
        let copy: Value = serde_json::from_str(&fs::read_to_string(without.mods().join("mod-list.json")).unwrap()).unwrap();
        assert!(copy["mods"].as_array().unwrap().contains(&json!({"name": "quality", "enabled": false})));
        assert_eq!(fs::read_to_string(&original).unwrap(), list.to_string());
        fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn icons_are_replaced_only_after_success() {
        let root = std::env::temp_dir().join(format!("fac-icons-{}", std::process::id()));
        let (from, target) = (root.join("from"), root.join("icons"));
        fs::create_dir_all(from.join("technology")).unwrap();
        fs::create_dir_all(target.join("item")).unwrap();
        fs::write(target.join("item/old.png"), "old").unwrap();
        fs::write(from.join("technology/a.png"), "x").unwrap();
        assert!(replace_icons(&from, &target).is_err());
        assert!(target.join("item/old.png").exists());

        fs::create_dir_all(from.join("item")).unwrap();
        fs::write(from.join("item/iron-plate.png"), "x").unwrap();
        replace_icons(&from, &target).unwrap();
        assert!(target.join("item/iron-plate.png").exists());
        assert!(!target.join("item/old.png").exists() && !target.join("technology").exists());
        assert_eq!(fs::read_dir(&root).unwrap().count(), 2);
        fs::remove_dir_all(&root).unwrap();
    }
}
