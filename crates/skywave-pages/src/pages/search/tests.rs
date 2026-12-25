use skywave_proto::{ContextId, Event, EventBatch, EventKind};
use skywave_replica::{DeviceId, PairedCredentials, Seam};

use super::*;

/// The page as tests build it: hit times in UTC, whatever the machine's zone.
type SearchPage = super::SearchPage<Utc>;

const NOW: i64 = 1_793_448_000;

/// A paired core with no engine and two sessions: "a fox asked" in `/srv/a`,
/// then "the fox ran" in `/srv/b`. The page is closed.
struct Fixture {
    _dir: tempfile::TempDir,
    core: Core,
    seam: Seam,
    a: SessionId,
    b: SessionId,
    page: SearchPage,
}

impl Fixture {
    fn new() -> Fixture {
        let dir = tempfile::tempdir().unwrap();
        let core = Core::open_detached(dir.path()).unwrap();
        let seam = core.seam();
        let credentials = PairedCredentials {
            device_id: DeviceId::new(),
            device_key_pem: "KEY".into(),
            device_cert_pem: "CERT".into(),
            ca_cert_pem: "CA".into(),
        };
        seam.pairing_succeeded(&"srv:7443".parse().unwrap(), credentials)
            .unwrap();
        let f = Fixture {
            _dir: dir,
            core,
            seam,
            a: SessionId::new(),
            b: SessionId::new(),
            page: SearchPage::new(Utc),
        };
        for (session, workdir) in [(f.a, "/srv/a"), (f.b, "/srv/b")] {
            f.log(
                session,
                0,
                EventKind::SessionCreated {
                    workdir: workdir.into(),
                    context_name: "start".into(),
                    from: None,
                    worktree: None,
                },
            );
        }
        for (session, minute, text) in [(f.a, 1, "a fox asked"), (f.b, 2, "the fox ran")] {
            f.log(
                session,
                minute,
                EventKind::AgentMessage {
                    parent: None,
                    text: text.into(),
                    full: None,
                },
            );
        }
        f
    }

    fn log(&self, session: SessionId, minute: i64, kind: EventKind) {
        let event = Event {
            session_id: session,
            at: DateTime::from_timestamp(NOW + minute * 60, 0).unwrap(),
            command_id: None,
            context: ContextId::first_of(session),
            kind,
        };
        self.seam
            .apply_events(&EventBatch {
                from: Seq(self.seam.cursor().unwrap().0 + 1),
                events: vec![event],
            })
            .unwrap();
    }

    /// Calls the page two minutes after its last message.
    fn on<T>(&mut self, op: impl FnOnce(&mut SearchPage, SearchModules<'_>, i64) -> T) -> T {
        let modules = SearchModules { core: &self.core };
        op(&mut self.page, modules, NOW + 4 * 60)
    }

    fn open(&mut self, scope: Option<SessionId>, query: Option<&str>) -> SearchScreen {
        self.on(|page, modules, now| page.open(1, scope, query, modules, now))
    }

    fn search(&mut self, query: &str) -> SearchScreen {
        self.on(|page, modules, now| page.search(query, modules, now))
            .unwrap()
    }

    fn synced(&mut self) -> Option<SearchScreen> {
        self.on(|page, modules, now| page.synced(modules, now))
    }

    /// Takes one step of the search under way: the screen if it changed.
    fn step(&mut self) -> Option<SearchScreen> {
        self.page.step(SearchModules { core: &self.core });
        self.synced()
    }

    /// Takes steps until the search under way is over: how many it took,
    /// and the screen the last one changed to.
    fn steps(&mut self) -> (usize, SearchScreen) {
        let mut steps = 0;
        loop {
            assert!(self.page.searching(), "no search under way");
            steps += 1;
            if let Some(screen) = self.step() {
                assert!(
                    !self.page.searching(),
                    "only the last step moves the screen"
                );
                return (steps, screen);
            }
        }
    }

    /// The screen once the search under way is over.
    fn finish(&mut self) -> SearchScreen {
        self.steps().1
    }
}

fn snippets(screen: &SearchScreen) -> Vec<&str> {
    screen.hits.iter().map(|hit| hit.snippet.as_str()).collect()
}

#[test]
fn a_query_finds_items_of_every_session_newest_first() {
    let mut f = Fixture::new();
    let shown = f.open(None, None);
    assert_eq!((shown.status, shown.scope), (None, None));
    assert!(!f.page.searching(), "there is nothing to search for");

    let shown = f.search("fox");
    assert_eq!(shown.status.as_deref(), Some("searching…"));
    let shown = f.finish();
    assert_eq!(shown.status.as_deref(), Some("2 matches"));
    assert_eq!(shown.found_query, "fox");
    assert_eq!(snippets(&shown), ["the fox ran", "a fox asked"]);
    let hit = &shown.hits[0];
    assert_eq!(hit.session, f.b);
    assert!(hit.at.is_some());
    assert_eq!(
        (hit.kind.as_str(), hit.time.as_str()),
        ("Agent", "2 min ago")
    );
    assert_eq!(hit.matched, std::iter::once(4..7).collect::<Vec<_>>());
}

#[test]
fn a_session_hit_names_no_item() {
    let mut f = Fixture::new();
    f.open(None, Some("/srv/a"));
    let shown = f.finish();
    let hits: Vec<_> = shown.hits.iter().map(|hit| (hit.session, hit.at)).collect();
    assert_eq!(hits, [(f.a, None)]);
}

#[test]
fn the_hits_stay_until_the_next_answer_and_an_empty_query_drops_them() {
    let mut f = Fixture::new();
    f.open(None, Some("fox"));
    f.finish();

    let shown = f.search("asked");
    assert_eq!(shown.status.as_deref(), Some("searching…"));
    assert_eq!(
        (shown.query.as_str(), shown.found_query.as_str()),
        ("asked", "fox")
    );
    assert_eq!(shown.hits.len(), 2);
    assert_eq!(snippets(&f.finish()), ["a fox asked"]);

    let shown = f.search("");
    assert_eq!((shown.status, shown.hits), (None, Vec::new()));
    assert!(!f.page.searching());
}

#[test]
fn a_search_takes_a_step_per_session_and_shows_only_the_last() {
    let mut f = Fixture::new();
    f.open(None, Some("fox"));
    assert_eq!(f.steps().0, 2);

    let a = f.a;
    f.on(|page, modules, now| page.open(2, Some(a), None, modules, now));
    assert_eq!(f.steps().0, 1, "only the scope's session");

    // A query that finds nothing still ends.
    let shown = f.search("wolf");
    assert_eq!(shown.status.as_deref(), Some("searching…"));
    assert_eq!(f.finish().status.as_deref(), Some("no matches"));
}

#[test]
fn a_new_query_mid_search_starts_over() {
    let mut f = Fixture::new();
    f.open(None, Some("fox"));
    assert_eq!(f.step(), None, "a session is left");
    f.search("asked");
    let (steps, shown) = f.steps();
    assert_eq!(steps, 2, "every session again");
    assert_eq!(snippets(&shown), ["a fox asked"]);

    // An empty field drops the search under way.
    f.search("fox");
    f.search("");
    assert!(!f.page.searching());
}

#[test]
fn a_sync_leaves_the_search_under_way_and_stop_drops_it() {
    let mut f = Fixture::new();
    f.open(None, Some("fox"));
    assert_eq!(f.step(), None);
    let b = f.b;
    f.log(
        b,
        3,
        EventKind::AgentMessage {
            parent: None,
            text: "a third fox".into(),
            full: None,
        },
    );
    f.synced();
    assert_eq!(f.steps().0, 1, "it went on where it was");

    f.search("fox");
    f.page.stop();
    assert!(!f.page.searching());
}

#[test]
fn a_scope_is_searched_alone_until_it_is_dropped() {
    let mut f = Fixture::new();
    let a = f.a;
    let shown = f.open(Some(a), Some("fox"));
    assert_eq!(shown.scope.unwrap().session, a);
    assert_eq!(snippets(&f.finish()), ["a fox asked"]);

    let everywhere = |f: &mut Fixture| {
        f.on(|page, modules, now| page.search_everywhere(modules, now))
            .unwrap()
    };
    let shown = everywhere(&mut f);
    assert_eq!((shown.scope, shown.hits), (None, Vec::new()));
    assert_eq!(f.finish().hits.len(), 2);

    // A second tap finds no scope to drop.
    assert_eq!(everywhere(&mut f).hits.len(), 2);
    assert!(!f.page.searching());
}

#[test]
fn a_scope_whose_session_is_gone_becomes_every_session() {
    let mut f = Fixture::new();
    let a = f.a;
    f.open(Some(a), Some("fox"));
    f.finish();
    f.log(
        a,
        3,
        EventKind::SessionDeleted {
            by: DeviceId::new(),
        },
    );
    let shown = f.synced().unwrap();
    assert_eq!((shown.scope, shown.hits), (None, Vec::new()));
    assert_eq!(snippets(&f.finish()), ["the fox ran"]);

    // Opened on it, the page searches every session.
    let shown = f.on(|page, modules, now| page.open(2, Some(a), None, modules, now));
    assert_eq!(shown.scope, None);
    assert_eq!(f.steps().0, 1, "the one session left");
}

#[test]
fn the_query_outlives_a_close_and_its_hits_are_searched_anew() {
    let mut f = Fixture::new();
    f.open(None, Some("fox"));
    f.page.close(1);
    assert!(!f.page.searching(), "the close dropped it");

    let shown = f.on(|page, modules, now| page.open(2, None, None, modules, now));
    assert_eq!((shown.query.as_str(), shown.hits.len()), ("fox", 0));
    assert_eq!(f.finish().hits.len(), 2);
}

#[test]
fn a_late_close_changes_nothing_and_a_closed_page_answers_nothing() {
    let mut f = Fixture::new();
    f.open(None, None);
    f.on(|page, modules, now| page.open(2, None, None, modules, now));
    f.page.close(1);
    assert!(f.page.is_open());
    assert_eq!(f.synced(), None, "nothing changed");

    f.page.close(2);
    let closed = f.on(|page, modules, now| page.search("fox", modules, now));
    assert_eq!(closed, None);
    let closed = f.on(|page, modules, now| page.search_everywhere(modules, now));
    assert_eq!(closed, None);
    assert!(!f.page.searching());
}

#[test]
fn a_pasted_query_becomes_one_line() {
    let mut f = Fixture::new();
    let shown = f.open(None, Some("a\nfox\u{1b} asked"));
    assert_eq!(shown.query, "a fox asked");
}
