//! A service's page refused by a busy server that says when to come back, against a local OGC API
//! Features server of three pages of one feature.

use std::io::{Read, Write};
use std::sync::{
    Arc,
    atomic::{AtomicUsize, Ordering::SeqCst},
};
use std::time::{Duration, Instant};

use rustgis_data::loss::LossCode;
use serde_json::json;

use super::TEST_WAIT;
use crate::Session;

/// Serves the three pages. `refusal` gives the answer's status line and `Retry-After` for a page
/// and how often it was asked for before; an empty status never answers. With the address, how
/// often each page was asked for.
#[expect(clippy::unwrap_used, reason = "a test server: a socket or thread the system refuses fails the test, as it should")]
fn serve(refusal: impl Fn(usize, usize) -> Option<(&'static str, &'static str)> + Send + 'static) -> (String, Arc<[AtomicUsize; 3]>) {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let root = format!("http://{}/collections/a/items", listener.local_addr().unwrap());
    let (asked, base) = (Arc::new([const { AtomicUsize::new(0) }; 3]), root.clone());
    let hits = asked.clone();
    let run = move || {
        let mut unanswered = Vec::new();
        for stream in listener.incoming() {
            let Ok(mut stream) = stream else { continue };
            // All of the request's head, which may come in more than one read.
            let mut head = Vec::new();
            let mut buf = [0u8; 4096];
            while !head.ends_with(b"\r\n\r\n") {
                let n = stream.read(&mut buf).unwrap_or(0);
                if n == 0 {
                    break;
                }
                head.extend_from_slice(&buf[..n]);
            }
            let head = String::from_utf8_lossy(&head).to_string();
            let target = head.split_whitespace().nth(1).unwrap_or_default();
            let page = target.split_once("page=").and_then(|(_, n)| n.parse::<usize>().ok()).unwrap_or(0);
            let before = hits[page].fetch_add(1, SeqCst);
            let answer = match refusal(page, before) {
                Some(("", _)) => {
                    unanswered.push(stream);
                    continue;
                }
                Some((status, wait)) => {
                    format!("HTTP/1.1 {status}\r\nRetry-After: {wait}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n")
                }
                None => {
                    let next = (page < 2).then(|| json!({"rel": "next", "href": format!("{base}?page={}", page + 1)}));
                    let body = json!({"type": "FeatureCollection", "links": next.into_iter().collect::<Vec<_>>(), "features": [
                        {"type": "Feature", "id": page, "geometry": {"type": "Point", "coordinates": [page, 0]}, "properties": {"n": page}}]})
                    .to_string();
                    format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len())
                }
            };
            let _ = stream.write_all(answer.as_bytes());
        }
    };
    std::thread::Builder::new().spawn(run).unwrap();
    (root, asked)
}

fn counts(asked: &[AtomicUsize; 3]) -> [usize; 3] {
    [0, 1, 2].map(|page| asked[page].load(SeqCst))
}

/// Adds the service at `url` as layer `a`, and gives how many features it has.
fn add(s: &mut Session, url: &str) -> Result<usize, String> {
    s.run("layer.addUrl", &json!({"url": url, "name": "a", "service": true}))?;
    Ok(s.map().layer_by_name("a").map_or(0, |l| l.dataset.features.len()))
}

/// The layer's losses, as said.
fn losses(s: &Session) -> Vec<(String, LossCode)> {
    s.notices_since(0).iter().filter_map(|n| n.loss().map(|code| (n.text.clone(), code))).collect()
}

/// A first page refused once with a date and a later one refused once with seconds are both asked
/// for again: the layer is whole, and nothing is said.
#[test]
fn a_page_refused_once_is_asked_for_again_when_its_server_says() {
    let (url, asked) = serve(|page, before| match (page, before) {
        // A date gone by is a wait of a second, the shortest.
        (0, 0) => Some(("503 Service Unavailable", "Sun, 06 Nov 1994 08:49:37 GMT")),
        (1, 0) => Some(("429 Too Many Requests", "1")),
        _ => None,
    });
    let mut s = Session::new(crate::Project::default());
    assert_eq!(add(&mut s, &url), Ok(3), "{:?}", losses(&s));
    assert_eq!(counts(&asked), [2, 2, 1]);
    assert_eq!(losses(&s), []);
}

/// What was read is kept, with the notice, when the page is refused again, when the server names
/// too long a wait, when the wait doesn't fit in the command's own, and on the window's thread,
/// which never waits.
#[test]
fn a_page_still_refused_or_not_worth_the_wait_keeps_what_was_read() {
    for (case, wait, second, command, window, tries) in [
        ("refused again", "1", "429 Too Many Requests", None, false, 2),
        ("too long a wait", "31", "", None, false, 1),
        ("past the command's wait", "20", "", Some(10), false, 1),
        ("on the window's thread", "1", "", None, true, 1),
    ] {
        let (url, asked) =
            serve(move |page, before| (page == 1).then_some((if before == 0 { "429 Too Many Requests" } else { second }, wait)));
        let mut s = Session::new(crate::Project::default());
        s.on_window_thread = window;
        TEST_WAIT.with(|w| w.set(command.map(Duration::from_secs)));
        let started = Instant::now();
        let added = add(&mut s, &url);
        TEST_WAIT.with(|w| w.set(None));
        assert_eq!(added, Ok(1), "{case}");
        assert_eq!(counts(&asked), [1, tries, 0], "{case}");
        let text = format!("a: the page after feature 1 couldn't be read (http status: 429 (retry after {wait} s)); the rest aren't read");
        assert_eq!(losses(&s), [(text, LossCode::DroppedFeature)], "{case}");
        assert!(started.elapsed() < Duration::from_secs(10), "{case}: {:?}", started.elapsed());
    }
}

/// A command that waited for a busy server and then runs out of its own wait keeps what was read,
/// with the notice, as one that stopped at the refusal did: at the page asked for again, and at a
/// later one.
#[test]
fn a_command_that_waited_keeps_what_was_read_when_its_time_runs_out() {
    for refused in [0, 1] {
        let (url, asked) = serve(move |page, before| match (page, before) {
            (page, 0) if page == refused => Some(("429 Too Many Requests", "1")),
            (1, _) => Some(("", "")),
            _ => None,
        });
        let mut s = Session::new(crate::Project::default());
        TEST_WAIT.with(|w| w.set(Some(Duration::from_secs(3))));
        let added = add(&mut s, &url);
        TEST_WAIT.with(|w| w.set(None));
        assert_eq!(added, Ok(1), "page {refused} refused");
        assert_eq!(counts(&asked)[refused], 2, "page {refused} refused");
        let losses = losses(&s);
        assert!(
            matches!(&losses[..], [(text, LossCode::DroppedFeature)] if text.starts_with("a: the page after feature 1 couldn't be read (") && text.contains("time")),
            "page {refused} refused: {losses:?}"
        );
    }
}

/// Cancelled once the page was refused.
struct CancelOnce(Arc<[AtomicUsize; 3]>);

impl rustgis_data::progress::Probe for CancelOnce {
    fn cancelled(&self) -> bool {
        self.0[1].load(SeqCst) > 0
    }
    fn begin(&self, _: u64) {}
    fn advance(&self, _: u64) {}
}

/// Cancel ends the wait, and the features read before it aren't added as a layer.
#[test]
fn cancel_ends_the_wait_and_adds_nothing() {
    let (url, asked) = serve(|page, _| (page == 1).then_some(("429 Too Many Requests", "25")));
    let mut s = Session::new(crate::Project::default());
    let started = Instant::now();
    let probe = rustgis_data::progress::install(Some(Arc::new(CancelOnce(asked.clone()))));
    let added = add(&mut s, &url);
    drop(probe);
    assert!(added.as_ref().is_err_and(|e| e.ends_with("cancelled")), "{added:?}");
    assert!(s.map().layers.is_empty());
    assert_eq!(counts(&asked), [1, 1, 0]);
    assert!(started.elapsed() < Duration::from_secs(10), "{:?}", started.elapsed());
}
