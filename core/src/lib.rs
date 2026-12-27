//! Uncrate's engine: finds files on an Unraid NAS and on this Mac, puts
//! them in one sorted list, and connects the NAS over NFS.

pub mod discover;
pub mod find;
pub mod link;
pub mod mac;
pub mod nas;
pub mod preview;
pub mod run;

use serde::{Deserialize, Serialize};
use unicode_normalization::UnicodeNormalization;

/// What the person chose. Only the address is needed: `filled` works out the rest.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    /// The NAS on the LAN or Wi-Fi, used by default: an IP address or a name
    pub lan_host: String,
    /// A second address, for a direct Thunderbolt link. Blank for none.
    pub tb_host: String,
    /// What to call the NAS. Blank uses its own name.
    pub name: String,
    /// The name the NAS gave, remembered for when it can't be reached
    pub found_name: String,
    /// The NFS share on the NAS
    pub export: String,
    /// Where it's mounted on this Mac. Blank for /Volumes/<share>
    pub mount: String,
    /// Elasticsearch address of the Diskover index. Blank for port 9200 on the NAS
    pub es_url: String,
    /// The shared folder, as it appears in the index
    pub index_root: String,
    pub ssh_user: String,
    pub shortcut: String,
    pub open_at_login: bool,
    /// Connect to the NAS whenever it can be reached and isn't connected
    pub auto_connect: bool,
    /// auto, light, dark or unraid
    pub look: String,
    /// Folders to leave out of every search: a name, or a path such as "music/old"
    pub ignore: Vec<String>,
}

impl Default for Settings {
    fn default() -> Self {
        let blank = String::new;
        Settings {
            lan_host: blank(),
            tb_host: blank(),
            name: blank(),
            found_name: blank(),
            export: blank(),
            mount: blank(),
            es_url: blank(),
            index_root: blank(),
            ssh_user: "root".into(),
            shortcut: "Alt+Shift+Space".into(),
            open_at_login: false,
            auto_connect: false,
            look: "auto".into(),
            ignore: vec!["appdata".into()],
        }
    }
}

impl Settings {
    /// Tidy up, and reject anything that can't work. Some of these end up in a
    /// command that runs as administrator, so the rules are strict.
    pub fn cleaned(mut self) -> Result<Self, String> {
        for s in [&mut self.es_url, &mut self.index_root, &mut self.export, &mut self.mount] {
            *s = s.trim().trim_end_matches('/').to_string();
        }
        for s in [&mut self.lan_host, &mut self.tb_host, &mut self.ssh_user, &mut self.name, &mut self.found_name] {
            *s = s.trim().chars().filter(|c| !c.is_control()).take(80).collect();
        }
        // Forgive an address pasted from the browser
        for s in [&mut self.lan_host, &mut self.tb_host] {
            let bare = s.split_once("://").map_or(s.as_str(), |(_, r)| r);
            *s = bare.split('/').next().unwrap_or("").to_string();
        }
        if !self.es_url.is_empty() && !self.es_url.starts_with("http://") {
            return Err("The index address must start with http://".into());
        }
        let host = |h: &str| !h.starts_with('-') && h.chars().all(|c| c.is_ascii_alphanumeric() || ".-_:".contains(c));
        if !host(&self.lan_host) || !host(&self.tb_host) {
            return Err("The NAS's address can only have letters, numbers, dots and dashes.".into());
        }
        if self.ssh_user.is_empty() || !host(&self.ssh_user) {
            return Err("That SSH user name won't work.".into());
        }
        let path = |p: &str| {
            p.starts_with('/') && !p.chars().any(char::is_control) && !p.split('/').any(|x| x == "..")
        };
        if !self.export.is_empty() && !path(&self.export) {
            return Err("The shared folder must be a full path, such as /mnt/user/media".into());
        }
        if !self.mount.is_empty() && (!path(&self.mount) || !self.mount.starts_with("/Volumes/")) {
            return Err("The folder on this Mac must be inside /Volumes, such as /Volumes/media".into());
        }
        if !self.index_root.is_empty() && !path(&self.index_root) {
            return Err("The folder Diskover indexes must be a full path, such as /data".into());
        }
        if !["auto", "light", "dark", "unraid"].contains(&self.look.as_str()) {
            self.look = "auto".into();
        }
        let mut kept: Vec<String> = vec![];
        for f in &self.ignore {
            let f: String = f.trim().chars().filter(|c| !c.is_control()).take(300).collect();
            // Forgive a full Unraid path. Any other full path is one folder on this Mac, the NAS's among them;
            // a name or part of a path is left out wherever it turns up.
            // "=" in front of a full path: that folder's own files, and not its subfolders
            let (own, f) = match f.strip_prefix('=') {
                Some(rest) if rest.starts_with('/') => ("=", rest),
                _ => ("", f.as_str()),
            };
            let f = match f.strip_prefix("/mnt/user/") {
                Some(rest) if own.is_empty() => rest.trim_matches('/').to_string(),
                _ if f.starts_with('/') => format!("{own}/{}", f.trim_matches('/')),
                _ => f.trim_matches('/').to_string(),
            };
            let f = if f == "/" || f == "=/" { String::new() } else { f };
            if !f.is_empty() && !kept.iter().any(|k| k.to_lowercase() == f.to_lowercase()) {
                kept.push(f);
            }
        }
        kept.truncate(50);
        self.ignore = kept;
        Ok(self)
    }

    /// Is this path, or folder, on the connected NAS?
    pub fn on_nas(&self, path: &str) -> bool {
        !self.mount.is_empty() && path.strip_prefix(self.mount.as_str()).is_some_and(|r| r.is_empty() || r.starts_with('/'))
    }

    /// A path on this Mac, as Unraid knows it.
    pub fn unraid_path(&self, path: &str) -> Option<String> {
        self.on_nas(path).then(|| format!("{}{}", self.export, &path[self.mount.len()..]))
    }

    /// The same settings with the blanks worked out.
    pub fn filled(&self) -> Self {
        let mut s = self.clone();
        if s.name.is_empty() {
            s.name = if s.found_name.is_empty() { "NAS".into() } else { s.found_name.clone() };
        }
        if s.mount.is_empty() && !s.export.is_empty() {
            // The name macOS gives it
            s.mount = format!("/Volumes/{}", s.export.rsplit('/').next().unwrap_or("nas"));
        }
        if s.es_url.is_empty() && !s.lan_host.is_empty() {
            s.es_url = format!("http://{}:9200", s.lan_host);
        }
        if s.index_root.is_empty() {
            // Diskover's container sees /mnt/user as /data
            s.index_root = format!("/data{}", s.export.strip_prefix("/mnt/user").unwrap_or(""));
        }
        s
    }
}

/// One file or folder, in one place.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct Copy {
    pub name: String,
    /// Folder, shortened for display
    pub folder: String,
    /// Full path on this Mac
    pub path: String,
    /// Unknown for folders on the Mac
    pub size: Option<u64>,
    /// Seconds since 1970
    pub modified: Option<i64>,
    /// When it was made. Only this Mac knows.
    pub created: Option<i64>,
    /// When it was last opened, where that's known
    pub opened: Option<i64>,
    /// Finder tags. Only this Mac has them.
    pub tags: Vec<String>,
    pub is_dir: bool,
    pub on_nas: bool,
}

/// Is this one of the folders to leave out, or inside one?
pub fn ignored(c: &Copy, folders: &[String]) -> bool {
    let same = |s: &str| s.nfc().collect::<String>().to_lowercase();
    let place = same(&format!("/{}/{}", c.folder, if c.is_dir { format!("{}/", c.name) } else { String::new() }));
    // A full path is that one folder. Anything else is a name, wherever it is.
    let path = same(&format!("{}/", c.path.trim_end_matches('/')));
    let parent = same(c.path.trim_end_matches('/').rsplit_once('/').map_or("", |(p, _)| p));
    folders.iter().any(|f| match f.strip_prefix('=') {
        // Only what's directly in it, and its subfolders stay
        Some(own) => !c.is_dir && parent == same(own),
        None if f.starts_with('/') => path.starts_with(&format!("{}/", same(f))),
        None => place.contains(&format!("/{}/", same(f))),
    })
}

pub fn extension(name: &str) -> String {
    match name.rsplit_once('.') {
        Some((stem, ext)) if !stem.is_empty() => ext.to_lowercase(),
        _ => String::new(),
    }
}

pub fn extensions(kind: &str) -> &'static [&'static str] {
    match kind {
        "audio" => &["mp3", "flac", "wav", "aif", "aiff", "m4a", "aac", "alac", "ogg", "opus", "wma", "dsf", "dff"],
        "video" => &["mkv", "mp4", "avi", "mov", "m4v", "wmv", "ts", "m2ts", "mpg", "mpeg", "webm", "flv"],
        "image" => &["jpg", "jpeg", "png", "gif", "heic", "webp", "tif", "tiff", "bmp", "svg", "psd", "raw", "cr2", "nef", "arw", "dng"],
        "document" => &["pdf", "doc", "docx", "xls", "xlsx", "xlsm", "csv", "ppt", "pptx", "txt", "md", "rtf", "pages", "numbers", "key", "epub"],
        "archive" => &["zip", "7z", "rar", "tar", "gz", "tgz", "bz2", "tbz", "tbz2", "xz", "txz", "zst", "lz", "lzma", "z", "cab", "sit", "sitx"],
        _ => &[],
    }
}

pub fn kind_of(name: &str, is_dir: bool) -> &'static str {
    if is_dir {
        return "folder";
    }
    let ext = extension(name);
    ["audio", "video", "image", "document", "archive"]
        .into_iter()
        .find(|k| extensions(k).contains(&ext.as_str()))
        .unwrap_or("file")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_full_path_leaves_out_one_folder_and_a_name_leaves_out_every_one() {
        let c = |path: &str, folder: &str, name: &str, is_dir: bool| Copy { path: path.into(), folder: folder.into(), name: name.into(), is_dir, ..Default::default() };
        let one = vec!["/Volumes/media/music/old".to_string()];
        assert!(ignored(&c("/Volumes/media/music/old/a.flac", "music/old", "a.flac", false), &one));
        assert!(ignored(&c("/Volumes/media/Music/Old", "Music", "Old", true), &one));
        assert!(!ignored(&c("/Volumes/media/music/older/a.flac", "music/older", "a.flac", false), &one));
        assert!(!ignored(&c("/Users/me/music/old/a.flac", "music/old", "a.flac", false), &one));
        assert!(ignored(&c("/Users/me/music/old/a.flac", "music/old", "a.flac", false), &["old".to_string()]));
        // Kept as typed: a full path keeps its slash, a name loses any
        let s = Settings { ignore: vec!["/Users/me/Library/".into(), "/appdata/".into(), "/mnt/user/media/x".into(), "music/old/".into(), "/".into()], ..Default::default() }.cleaned().unwrap();
        assert_eq!(s.ignore, ["/Users/me/Library", "/appdata", "media/x", "music/old"]);
        // "=" in front: the folder's own files go, and what's in its subfolders stays
        let own = vec!["=/Volumes/media/music/old".to_string()];
        assert!(ignored(&c("/Volumes/media/music/old/a.flac", "music/old", "a.flac", false), &own));
        assert!(!ignored(&c("/Volumes/media/music/old/live/a.flac", "music/old/live", "a.flac", false), &own));
        assert!(!ignored(&c("/Volumes/media/music/old/live", "music/old", "live", true), &own));
        assert_eq!(Settings { ignore: vec!["=/Users/me/x/".into(), "=name".into()], ..Default::default() }.cleaned().unwrap().ignore, ["=/Users/me/x", "=name"]);
    }

    #[test]
    fn settings_are_cleaned() {
        let ok = Settings { mount: " /Volumes/Media/ ".into(), look: "neon".into(), lan_host: "http://tower.local/Main".into(), ..Default::default() }.cleaned().unwrap();
        assert_eq!((ok.mount.as_str(), ok.look.as_str(), ok.lan_host.as_str()), ("/Volumes/Media", "auto", "tower.local"));
        assert!(Settings::default().cleaned().is_ok(), "blank is fine before setup");
        for bad in [
            Settings { es_url: "tower:9200".into(), ..Default::default() },
            Settings { lan_host: "tower; rm -rf /".into(), ..Default::default() },
            Settings { lan_host: "-oProxyCommand=x".into(), ..Default::default() },
            Settings { mount: "/etc".into(), ..Default::default() },
            Settings { mount: "/Volumes/../etc".into(), ..Default::default() },
            Settings { export: "/mnt/a\nb".into(), ..Default::default() },
        ] {
            assert!(bad.clone().cleaned().is_err(), "{bad:?}");
        }
    }

    #[test]
    fn blanks_are_worked_out() {
        let s = Settings { lan_host: "tower.local".into(), export: "/mnt/user/media".into(), ..Default::default() };
        let f = s.filled();
        assert_eq!((f.name.as_str(), f.mount.as_str(), f.es_url.as_str(), f.index_root.as_str()), ("NAS", "/Volumes/media", "http://tower.local:9200", "/data/media"));
        assert_eq!(Settings { found_name: "Tower".into(), ..s.clone() }.filled().name, "Tower");
        assert_eq!(Settings { found_name: "Tower".into(), name: "Loft".into(), ..s }.filled().name, "Loft");
        assert_eq!(f.unraid_path("/Volumes/media/a b/c.mp3").as_deref(), Some("/mnt/user/media/a b/c.mp3"));
        assert_eq!(f.unraid_path("/Volumes/media2/c.mp3"), None);
        assert_eq!(Settings { export: "/mnt/addons/all".into(), ..Default::default() }.filled().index_root, "/data");
    }

    #[test]
    fn ignored_folders() {
        let c = |folder: &str, name: &str, is_dir| Copy { name: name.into(), folder: folder.into(), path: String::new(), is_dir, on_nas: true, ..Default::default() };
        let list = Settings { ignore: ["/mnt/user/AppData/", " music/old ", "appdata", ""].map(String::from).to_vec(), ..Default::default() }.cleaned().unwrap().ignore;
        assert_eq!(list, ["AppData", "music/old"]);
        assert!(ignored(&c("appdata/x", "a.log", false), &list) && ignored(&c("a/appdata", "a", false), &list));
        assert!(ignored(&c("", "appdata", true), &list) && ignored(&c("music/Old/b", "a", false), &list));
        assert!(!ignored(&c("", "appdata", false), &list) && !ignored(&c("appdata2", "a", false), &list) && !ignored(&c("old", "music", true), &list));
    }

    #[test]
    fn kinds() {
        assert_eq!(kind_of("a.FLAC", false), "audio");
        assert_eq!(kind_of("a.flac", true), "folder");
        assert_eq!(kind_of(".flac", false), "file");
        assert_eq!(kind_of("Backup.7Z", false), "archive");
        assert_eq!(kind_of("site.tar.gz", false), "archive");
        assert_eq!(kind_of("zip", false), "file");
    }
}
