mod common;
use common::*;
use std::fs;
use traytya::{icons, manager::State};

#[test]
fn the_best_icon_link_of_a_page_is_used_and_only_from_its_own_address() {
    let f = |h: &str| icons::link(h, "http://localhost:5/sub/");
    assert_eq!(
        f(r#"<LINK href='/a.png' rel="icon" sizes=32x32><link rel="shortcut icon" href="b.svg?v=1&amp;x=2">"#).as_deref(),
        Some("http://localhost:5/sub/b.svg?v=1&x=2")
    );
    assert_eq!(
        f(r#"<link rel="icon" sizes="16x16" href="/s.png"><link rel="icon" sizes="64x64" href="/l.png">"#).as_deref(),
        Some("http://localhost:5/l.png")
    );
    assert_eq!(f(r#"<link rel="stylesheet" href="/icon.css">"#), None);
    assert_eq!(f(r#"<link rel="icon" href="https://elsewhere.test/i.png">"#), None);
    assert_eq!(f(r#"<link rel="icon" href="//elsewhere.test/i.png">"#), None);
    assert!(f(r#"<link rel="icon" href="data:image/svg+xml,%3Csvg/%3E">"#).unwrap().starts_with("data:"));
}

#[test]
fn a_page_is_not_mistaken_for_a_picture() {
    assert_eq!(icons::sort_of(b"<!doctype html><svg>"), None);
    assert_eq!(icons::sort_of(b"\n<?xml version='1.0'?><svg xmlns='x'/>"), Some("svg"));
    assert_eq!(icons::sort_of(b"\x89PNG\r\n\x1a\n.."), Some("png"));
    assert_eq!(icons::sort_of(b"\0\0\x01\0.."), Some("ico"));
    assert_eq!(icons::sort_of(b""), None);
    assert_eq!(icons::data_url("data:image/svg+xml,%3Csvg/%3E").unwrap(), b"<svg/>");
    assert_eq!(icons::data_url("data:image/png;base64,iVBO").unwrap(), b"\x89PN");
}

#[test]
fn a_running_server_gets_its_icon_and_a_stopped_one_uses_its_folder() {
    let b = Sandbox::new();
    let port = free_port();
    fs::create_dir(b.path().join("site")).unwrap();
    fs::write(b.path().join("site/index.html"), "<link rel=icon href=/pic>").unwrap();
    fs::write(b.path().join("site/pic"), "<svg id='page'/>").unwrap();
    fs::create_dir(b.path().join("public")).unwrap();
    fs::write(b.path().join("public/favicon.svg"), "<svg id='folder'/>").unwrap();
    let s = b.add("Icon", &format!("python3 -m http.server {port} --bind 127.0.0.1 -d site"), Some(port));
    b.app.refresh_icon(&s.id);
    let icon = |b: &Sandbox| fs::read_to_string(b.app.status(&s.id).unwrap().icon.expect("no icon")).unwrap();
    assert_eq!(icon(&b), "<svg id='folder'/>");
    b.app.start(&s.id, "you").unwrap();
    until("the port", || b.app.status(&s.id).unwrap().state == State::Running);
    b.app.refresh_icon(&s.id);
    assert_eq!(icon(&b), "<svg id='page'/>");
}
