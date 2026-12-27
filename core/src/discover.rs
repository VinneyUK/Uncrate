//! Finding the NAS, its name and its shares, so there's little to type in.

use crate::run::{listen, run};
use crate::Settings;
use std::net::IpAddr;
use std::time::Duration;

/// Servers that announce themselves on the network, as names such as "tower.local".
pub fn servers() -> Vec<String> {
    let out = listen("/usr/bin/dns-sd", &["-B", "_smb._tcp", "local."], Duration::from_secs(3));
    let mut found: Vec<String> = out
        .lines()
        .filter(|l| l.contains(" Add "))
        .filter_map(|l| Some(l.split_once("_smb._tcp.")?.1.trim().to_string()))
        .filter(|n| !n.is_empty() && n.chars().all(|c| c.is_ascii_alphanumeric() || c == '-'))
        .map(|n| format!("{n}.local"))
        .collect();
    found.sort_by_key(|n| n.to_lowercase());
    found.dedup();
    found
}

/// Folders the NAS shares over NFS.
pub fn shares(host: &str) -> Option<Vec<String>> {
    if host.is_empty() {
        return None;
    }
    let out = run("/usr/bin/showmount", &["-e", host], Duration::from_secs(8)).ok()??;
    out.ok.then(|| parse_shares(&out.out))
}

fn parse_shares(text: &str) -> Vec<String> {
    // Each line is a folder, then who may use it: one or more addresses, with
    // spaces between and sometimes one after. A folder's own name can have spaces too.
    let who = |t: &str| {
        let t = t.trim_matches(|c| c == '(' || c == ')' || c == ',');
        t == "*" || t.eq_ignore_ascii_case("everyone") || t.contains('.') || t.contains(':') || t.starts_with('@')
    };
    text.lines()
        .filter(|l| l.starts_with('/'))
        .map(|l| {
            let mut words: Vec<&str> = l.split_whitespace().collect();
            while words.len() > 1 && who(words[words.len() - 1]) {
                words.pop();
            }
            words.join(" ")
        })
        .collect()
}

/// What the NAS calls itself. Unraid puts it in the title of its login page.
pub fn name(s: &Settings) -> Option<String> {
    if s.lan_host.is_empty() {
        return None;
    }
    // Only the title is read, so a self-signed certificate doesn't matter here
    let page = format!("http://{}/login", s.lan_host);
    let title = run("/usr/bin/curl", &["-skL", "--noproxy", "*", "-m", "5", "--max-filesize", "2000000", &page], Duration::from_secs(8))
        .ok()
        .flatten()
        .and_then(|o| title_name(&o.out));
    title.or_else(|| host_name(&s.lan_host)).or_else(|| {
        let out = run("/usr/bin/dscacheutil", &["-q", "host", "-a", "ip_address", &s.lan_host], Duration::from_secs(5)).ok()??;
        host_name(out.out.lines().find_map(|l| l.strip_prefix("name: "))?.trim())
    })
}

fn title_name(html: &str) -> Option<String> {
    let title = html.split_once("<title>")?.1.split_once("</title>")?.0;
    let name = title.trim().strip_suffix("/Login")?.trim();
    // Unraid names are letters, numbers, dots and dashes
    (!name.is_empty() && name.len() <= 40 && name.chars().all(|c| c.is_ascii_alphanumeric() || ".-_".contains(c))).then(|| name.to_string())
}

/// "tower.local" is called "tower". An IP address has no name in it.
fn host_name(host: &str) -> Option<String> {
    if host.parse::<IpAddr>().is_ok() {
        return None;
    }
    host.split('.').next().filter(|n| !n.is_empty()).map(String::from)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shares_with_spaces_after_them() {
        let out = "Exports list on tower:\n/mnt/addons/media 192.168.0.0/24 \n/mnt/user/My Share            192.168.0.0/24 10.255.0.0/24\n/mnt/user/open *\n/mnt/user/all (everyone)\n";
        assert_eq!(parse_shares(out), ["/mnt/addons/media", "/mnt/user/My Share", "/mnt/user/open", "/mnt/user/all"]);
    }

    #[test]
    fn names() {
        assert_eq!(title_name("<head>\n <title>Tower/Login</title>").as_deref(), Some("Tower"));
        assert_eq!(title_name("<title>Some router</title>"), None);
        assert_eq!(title_name("<title><b>x</b>/Login</title>"), None);
        assert_eq!(host_name("tower.local").as_deref(), Some("tower"));
        assert_eq!(host_name("10.0.0.5"), None);
    }

    #[test]
    fn share_lists() {
        let t = "Exports list on tower:\n/mnt/user/media                     *\n/mnt/user/my files   10.0.0.0/24,10.0.1.0/24\n";
        assert_eq!(parse_shares(t), ["/mnt/user/media", "/mnt/user/my files"]);
    }
}
