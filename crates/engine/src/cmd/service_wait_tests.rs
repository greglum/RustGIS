//! A service's page refused by a busy server that says when to come back, where the command's own
//! wait or the window's thread counts. The rest is in `tests/engine_part2/service_waits.rs`.

use std::time::{Duration, Instant};

use rustgis_data::loss::LossCode;
use serde_json::json;

use super::TEST_WAIT;
use crate::Session;
use busy_server::{counts, serve};

#[path = "../../../../tests/support/busy_server.rs"]
mod busy_server;

/// Adds the service at `url` as layer `a`, and gives how many features it has.
fn add(s: &mut Session, url: &str) -> Result<usize, String> {
    s.run("layer.addUrl", &json!({"url": url, "name": "a", "service": true}))?;
    Ok(s.map().layer_by_name("a").map_or(0, |l| l.dataset.features.len()))
}

/// The layer's losses, as said.
fn losses(s: &Session) -> Vec<(String, LossCode)> {
    s.notices_since(0).iter().filter_map(|n| n.loss().map(|code| (n.text.clone(), code))).collect()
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
