//! A server's own icon: from its page, its address, or its folder. Never from another website.
use crate::{registry::write_private, web};
use base64::Engine;
use regex::Regex;
use std::{
    fs,
    path::{Path, PathBuf},
    sync::LazyLock,
};

/// By content, because development servers like to answer every address with a page.
pub fn sort_of(b: &[u8]) -> Option<&'static str> {
    match b {
        [0x89, b'P', b'N', b'G', ..] => Some("png"),
        [0, 0, 1, 0, ..] => Some("ico"),
        [0xff, 0xd8, 0xff, ..] => Some("jpg"),
        [b'G', b'I', b'F', b'8', ..] => Some("gif"),
        [b'R', b'I', b'F', b'F', _, _, _, _, b'W', b'E', b'B', b'P', ..] => Some("webp"),
        _ => {
            let start = String::from_utf8_lossy(&b[..b.len().min(2000)]).trim_start_matches('\u{feff}').trim_start().to_lowercase();
            (start.starts_with("<svg") || ((start.starts_with("<?xml") || start.starts_with("<!--") || start.starts_with("<!doctype svg")) && start.contains("<svg")))
                .then_some("svg")
        }
    }
}

pub fn data_url(u: &str) -> Option<Vec<u8>> {
    let (head, body) = u.strip_prefix("data:")?.split_once(',')?;
    let mut out = vec![];
    let mut b = body.bytes();
    while let Some(c) = b.next() {
        if c == b'%' {
            let hex = [b.next()?, b.next()?];
            out.push(u8::from_str_radix(std::str::from_utf8(&hex).ok()?, 16).ok()?);
        } else {
            out.push(c);
        }
    }
    if head.ends_with(";base64") {
        return base64::engine::general_purpose::STANDARD.decode(out).ok();
    }
    Some(out)
}

fn origin(url: &str) -> Option<&str> {
    let after = url.find("://")? + 3;
    Some(&url[..url[after..].find('/').map_or(url.len(), |i| after + i)])
}

/// The page's best icon, as a full address or a `data:` one.
pub fn link(html: &str, page: &str) -> Option<String> {
    static TAG: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?is)<link\b[^>]*>").expect("fixed pattern"));
    static ATTR: LazyLock<Regex> = LazyLock::new(|| Regex::new(r#"(?is)([a-z-]+)\s*=\s*(?:"([^"]*)"|'([^']*)'|([^\s>]+))"#).expect("fixed pattern"));
    let mut best: Option<(u32, String)> = None;
    for tag in TAG.find_iter(html) {
        let get = |name: &str| {
            ATTR.captures_iter(tag.as_str())
                .find(|c| c[1].eq_ignore_ascii_case(name))
                .and_then(|c| c.get(2).or(c.get(3)).or(c.get(4)))
                .map(|m| m.as_str().replace("&amp;", "&"))
        };
        let (Some(rel), Some(href)) = (get("rel"), get("href")) else { continue };
        let rel = rel.to_lowercase();
        let touch = rel.contains("apple-touch-icon");
        if !touch && !rel.split_whitespace().any(|r| r == "icon") {
            continue;
        }
        let site = origin(page)?;
        let full = if href.starts_with("data:") {
            href
        } else if href.starts_with("//") {
            format!("http:{href}")
        } else if href.contains("://") {
            href
        } else if href.starts_with('/') {
            format!("{site}{href}")
        } else {
            let dir = page.split(['?', '#']).next().unwrap_or(page);
            format!(
                "{}/{}",
                if dir.len() > site.len() { dir.rsplit_once('/').map_or(dir, |d| d.0) } else { site },
                href.trim_start_matches("./")
            )
        };
        if !full.starts_with("data:") && origin(&full) != Some(site) {
            continue;
        }
        let svg = full.starts_with("data:image/svg") || full.split('?').next().is_some_and(|f| f.ends_with(".svg"));
        let size = get("sizes").and_then(|s| s.split(['x', 'X']).next()?.parse().ok()).unwrap_or(if touch { 180 } else { 32 });
        let score = if svg { 10_000 } else { size };
        if best.as_ref().is_none_or(|b| score > b.0) {
            best = Some((score, full));
        }
    }
    best.map(|b| b.1)
}

pub fn from_site(url: &str) -> Option<Vec<u8>> {
    let site = origin(url)?;
    let first = web::ask(url)
        .filter(|a| a.kind.contains("html") || a.kind.is_empty())
        .and_then(|a| link(&String::from_utf8_lossy(&a.body), url));
    let fetch = |u: String| {
        if u.starts_with("data:") {
            data_url(&u)
        } else {
            web::ask(&u).filter(|a| a.status == 200).map(|a| a.body)
        }
    };
    first
        .into_iter()
        .chain([format!("{site}/favicon.svg"), format!("{site}/favicon.ico")])
        .filter_map(fetch)
        .find(|b| sort_of(b).is_some())
}

pub fn from_folder(dir: &Path) -> Option<Vec<u8>> {
    if dir.as_os_str().is_empty() {
        return None;
    }
    ["public", "static", "src/app", "app", "src/assets", "assets", "site", "www", "docs", ""]
        .iter()
        .flat_map(|d| {
            ["favicon.svg", "favicon.png", "favicon.ico", "icon.svg", "icon.png"]
                .iter()
                .map(move |f| dir.join(d).join(f))
        })
        .filter_map(|p| fs::read(p).ok())
        .find(|b| sort_of(b).is_some())
}

/// Saves it as `<id>.<kind>` and forgets the one it had.
pub fn keep(cache: &Path, id: &str, bytes: &[u8]) -> Option<PathBuf> {
    let to = cache.join(format!("{id}.{}", sort_of(bytes)?));
    if fs::read(&to).is_ok_and(|b| b == bytes) {
        return Some(to);
    }
    forget(cache, id);
    write_private(&to, bytes).ok()?;
    Some(to)
}
pub fn kept(cache: &Path, id: &str) -> Option<PathBuf> {
    ["svg", "png", "ico", "jpg", "gif", "webp"]
        .iter()
        .map(|x| cache.join(format!("{id}.{x}")))
        .find(|p| p.is_file())
}
pub fn forget(cache: &Path, id: &str) {
    while let Some(p) = kept(cache, id) {
        if fs::remove_file(p).is_err() {
            return;
        }
    }
}
