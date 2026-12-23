//! The search page's mapping: intents to calls of its controller, and its
//! screen to [`SearchShown`].

use std::convert::Infallible;

use skywave_pages::pages::search::{Hit, SearchModules, SearchPage, SearchScreen};
use skywave_present::sections::ItemKey;
use skywave_present::utf16::byte_ranges_to_utf16;
use skywave_replica::engine::search::SessionsFound;

use super::forward::PageIntent;
use super::{Clock, Out, Shared};
use crate::intents;
use crate::item_row::key_string;
use crate::search::utf16_range;
use crate::signals::{SearchHitRow, SearchIntent, SearchScopeView, SearchShown};

impl PageIntent for SearchIntent {
    fn opened_at(&self) -> Option<u32> {
        match self {
            SearchIntent::Open { epoch, .. } => Some(*epoch),
            SearchIntent::Close { .. }
            | SearchIntent::Search { .. }
            | SearchIntent::SearchEverywhere => None,
        }
    }
}

/// Answers one search intent with the page's screen, or its failure. Nothing
/// while the page is closed.
pub(crate) fn handle(
    shared: &Shared,
    page: &mut SearchPage,
    intent: SearchIntent,
    clock: Clock,
) -> Option<Out> {
    let modules = modules(shared);
    match intent {
        SearchIntent::Open {
            epoch: _,
            visit,
            session_id,
            query,
        } => {
            let scope = session_id.map(|id| intents::id("session", &id)).transpose();
            answer(scope.and_then(|scope| {
                at(clock, |now| {
                    Some(page.open(visit, scope, query.as_deref(), modules, now))
                })
            }))
        }
        SearchIntent::Close { visit } => {
            page.close(visit);
            None
        }
        SearchIntent::Search { query } => {
            answer(at(clock, |now| page.search(&query, modules, now)))
        }
        SearchIntent::SearchEverywhere => {
            answer(at(clock, |now| page.search_everywhere(modules, now)))
        }
    }
}

/// Takes the engine's answer to search `req`.
pub(crate) fn searched(
    shared: &Shared,
    page: &mut SearchPage,
    req: u64,
    result: Result<SessionsFound, String>,
    clock: Clock,
) -> Option<Out> {
    if !page.is_open() {
        return None;
    }
    answer(at(clock, |now| {
        page.searched(req, result, modules(shared), now)
    }))
}

/// The page if the replica's change, or the time passed, changed it. `None`
/// while closed.
pub(crate) fn refresh(shared: &Shared, page: &mut SearchPage, clock: Clock) -> Option<Out> {
    if !page.is_open() {
        return None;
    }
    answer(at(clock, |now| page.synced(modules(shared), now)))
}

fn modules(shared: &Shared) -> SearchModules<'_> {
    SearchModules { core: &shared.core }
}

/// Runs `op`, which can't fail, at the time the clock reads.
fn at<T>(clock: Clock, op: impl FnOnce(i64) -> T) -> Result<T, String> {
    clock.run(|now| Ok::<_, Infallible>(op(now)))
}

fn answer(screen: Result<Option<SearchScreen>, String>) -> Option<Out> {
    let shown = match screen {
        Ok(screen) => shown(screen?),
        Err(message) => SearchShown::Failed { message },
    };
    Some(Out::Search(shown))
}

fn shown(screen: SearchScreen) -> SearchShown {
    SearchShown::Hits {
        scope: screen.scope.map(|scope| SearchScopeView {
            session_id: scope.session.0.to_string(),
            title: scope.title,
        }),
        query: screen.query,
        status: screen.status,
        found_query: screen.found_query,
        hits: screen.hits.into_iter().map(hit_row).collect(),
    }
}

fn hit_row(hit: Hit) -> SearchHitRow {
    let matched = byte_ranges_to_utf16(&hit.snippet, &hit.matched)
        .into_iter()
        .map(utf16_range)
        .collect();
    SearchHitRow {
        session_id: hit.session.0.to_string(),
        at: hit.at.map(|seq| key_string(ItemKey::Logged(seq))),
        session_title: hit.title,
        kind_label: hit.kind,
        time_label: hit.time,
        snippet: hit.snippet,
        matched,
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use skywave_proto::{Event, EventBatch, EventKind};
    use skywave_replica::{
        ContextId, DeviceId, LinkReport, PageAnswer, Request as CoreRequest, Seq, SessionId,
        SyncReport,
    };

    use super::super::tests::{Replica, Synced, hello, linked};
    use super::super::{ClockError, Request};
    use super::*;
    use crate::signals::{ListKindView, SessionsIntent, Utf16Range};

    fn open(session_id: Option<String>, query: &str) -> SearchIntent {
        SearchIntent::Open {
            epoch: 0,
            visit: 1,
            session_id,
            query: Some(query.into()),
        }
    }

    fn answer(synced: &mut Synced, intent: SearchIntent) -> Vec<Out> {
        synced.worker.answer(Request::Search(intent))
    }

    fn logged(session: SessionId, seq: u64, kind: EventKind) -> LinkReport {
        LinkReport::Batch(EventBatch {
            from: Seq(seq),
            events: vec![Event {
                session_id: session,
                at: chrono::Utc::now(),
                command_id: None,
                context: ContextId::first_of(session),
                kind,
            }],
        })
    }

    /// A worker with one session, `/srv/a`, whose agent said "é fox", and no
    /// page open.
    fn told() -> (Synced, SessionId) {
        let mut synced = Synced::new();
        synced.report(LinkReport::Hello(hello()));
        let session = SessionId::new();
        let created = EventKind::SessionCreated {
            workdir: "/srv/a".into(),
            context_name: "start".into(),
            from: None,
            worktree: None,
        };
        let said = EventKind::AgentMessage {
            parent: None,
            text: "é fox".into(),
            full: None,
        };
        synced.report(logged(session, 1, created));
        synced.report(logged(session, 2, said));
        synced.requests.try_iter().for_each(drop);
        (synced, session)
    }

    /// The engine's answer to the one search asked for since the last look.
    fn found(synced: &Synced) -> Request {
        let asked: Vec<_> = synced
            .requests
            .try_iter()
            .filter(|request| matches!(request, CoreRequest::Search { .. }))
            .collect();
        let [CoreRequest::Search { req, query, scope }] = &asked[..] else {
            panic!("expected one search, got {asked:?}");
        };
        let searcher = synced.replica.core.searcher();
        let result = searcher.search(query, *scope).unwrap();
        Request::Sync(SyncReport::Answer {
            req: *req,
            answer: PageAnswer::Searched(Ok(result)),
        })
    }

    fn hits(outs: &[Out]) -> (Option<&str>, &[SearchHitRow]) {
        let [Out::Search(SearchShown::Hits { status, hits, .. })] = outs else {
            panic!("expected the page, got {outs:?}");
        };
        (status.as_deref(), hits)
    }

    #[test]
    fn a_search_shows_its_hits_once_the_engine_answers() {
        let (mut synced, session) = told();
        let outs = answer(&mut synced, open(None, "fox"));
        assert_eq!(hits(&outs), (Some("searching…"), &[][..]));

        let answered = found(&synced);
        let outs = synced.worker.answer(answered);
        let (status, rows) = hits(&outs);
        assert_eq!(status, Some("1 match"));
        let [row] = rows else {
            panic!("expected one hit, got {rows:?}");
        };
        assert_eq!(row.session_id, session.0.to_string());
        assert_eq!(row.at.as_deref(), Some("s:2"));
        assert_eq!(row.snippet, "é fox");
        let fox = Utf16Range { start: 2, end: 5 };
        assert_eq!(row.matched, [fox], "in UTF-16 units, not bytes");
    }

    #[test]
    fn it_searches_anew_for_what_is_typed_and_for_every_session() {
        let (mut synced, session) = told();
        let outs = answer(&mut synced, open(Some(session.0.to_string()), "fox"));
        let [Out::Search(SearchShown::Hits { scope, .. })] = &outs[..] else {
            panic!("expected the page, got {outs:?}");
        };
        assert_eq!(scope.as_ref().unwrap().session_id, session.0.to_string());
        let typed = SearchIntent::Search {
            query: "cat".into(),
        };
        let stale = found(&synced);
        assert_eq!(hits(&answer(&mut synced, typed)).0, Some("searching…"));
        assert_eq!(synced.worker.answer(stale), [], "to an older search");
        let answered = found(&synced);
        assert_eq!(hits(&synced.worker.answer(answered)).0, Some("no matches"));

        let outs = answer(&mut synced, SearchIntent::SearchEverywhere);
        let [Out::Search(SearchShown::Hits { scope: None, .. })] = &outs[..] else {
            panic!("expected no scope, got {outs:?}");
        };
        found(&synced);
    }

    #[test]
    fn a_rename_and_sync_reach_the_scope() {
        let (mut synced, session) = told();
        let id = session.0.to_string();
        answer(&mut synced, open(Some(id.clone()), ""));
        let list = SessionsIntent::Open {
            epoch: 0,
            visit: 1,
            list: ListKindView::Active,
        };
        synced.worker.answer(Request::Sessions(list));
        let rename = SessionsIntent::Rename {
            session_id: id,
            name: "Foxes".into(),
        };
        let outs = synced.worker.answer(Request::Sessions(rename));
        let title = outs.iter().find_map(|out| match out {
            Out::Search(SearchShown::Hits { scope, .. }) => scope.as_ref(),
            _ => None,
        });
        assert_eq!(title.map(|scope| scope.title.as_str()), Some("Foxes"));

        let deleted = logged(
            session,
            3,
            EventKind::SessionDeleted {
                by: DeviceId::new(),
            },
        );
        let outs = synced.worker.answer(linked(deleted));
        assert!(
            outs.iter()
                .any(|out| matches!(out, Out::Search(SearchShown::Hits { scope: None, .. }))),
            "{outs:?}"
        );
    }

    #[test]
    fn a_failure_is_the_pages_own_and_a_closed_page_answers_nothing() {
        let (mut synced, _) = told();
        let outs = answer(&mut synced, open(Some("s1".into()), "fox"));
        let message = "not a session id: \"s1\"".into();
        assert_eq!(outs, [Out::Search(SearchShown::Failed { message })]);

        answer(&mut synced, open(None, "fox"));
        let late = found(&synced);
        assert_eq!(answer(&mut synced, SearchIntent::Close { visit: 1 }), []);
        assert_eq!(answer(&mut synced, SearchIntent::SearchEverywhere), []);
        assert_eq!(synced.worker.answer(late), []);

        let mut worker = Replica::new().worker(Clock(|| Err(ClockError)));
        let message = ClockError.to_string();
        assert_eq!(
            worker.answer(Request::Search(open(None, ""))),
            [Out::Search(SearchShown::Failed { message })]
        );
    }
}
