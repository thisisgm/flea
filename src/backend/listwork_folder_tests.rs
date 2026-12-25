use super::super::{self as listwork, ForSession, Gate, Landed, Started};
use super::*;
use crate::backend::{
    events, searchreq, searchsession::Session, state::Tables, testdir::TestDir, thumbs::Pool,
    watch::Watch, watchpoll::Poller,
};
use flea::bytename::ExactText as _;

struct Fixture {
    dir: TestDir,
    st: State,
    events: events::Sender<events::Event>,
    tb: Tables,
    pool: Pool,
    watch: Watch,
    gate: Gate,
    poller: Poller,
}

impl Fixture {
    fn new() -> Self {
        let dir = TestDir::new("search-reset");
        let (events, _) = events::channel();
        let tb = Tables::load();
        let pool = Pool::lazy(|| 1, &tb, dir.join("cache"), events.clone());
        Self {
            dir,
            st: State::new(crate::backend::dirsizeworker::Worker::new(events.clone())),
            pool,
            watch: Watch::start(events.clone()),
            gate: Gate::new(events.clone()),
            poller: Poller::new(events.clone()),
            events,
            tb,
        }
    }

    fn run(
        &mut self,
        first: usize,
        hidden: bool,
        line: &str,
        session: Option<ForSession>,
    ) -> Landed {
        let path = self.dir.join("folder").exact_text().into_owned();
        match listwork::start(
            &mut Vec::new(),
            &mut self.st,
            &self.pool,
            &mut self.watch,
            &mut self.gate,
            Job {
                path,
                first,
                line: line.into(),
                hidden,
                want_changed: false,
                session,
                own_writes: 0,
            },
            Arc::clone(&self.tb.mime),
        ) {
            Started::Inline(landed) => *landed,
            Started::Remote => panic!("the test folder is local"),
        }
    }

    fn list(&mut self, hidden: bool, line: &str) {
        let landed = self.run(0, hidden, line, None);
        assert!(listwork::finish(
            &mut Vec::new(),
            &mut self.st,
            &self.tb,
            &self.pool,
            &mut self.watch,
            &self.poller,
            landed,
        ));
    }

    fn open(&mut self, hidden: bool) {
        let path = self.dir.join("folder");
        let path = path.exact_text();
        self.st.search_session = Some(Session::open_sync(&path, &path, hidden));
    }

    fn search(&mut self, r#gen: usize, count: usize) -> String {
        let answer = self
            .st
            .search_session
            .as_mut()
            .unwrap()
            .ask(r#gen, "render", count, &self.events)
            .unwrap();
        let mut out = Vec::new();
        searchreq::emit_session_answer(&mut out, &mut self.st, &self.tb, &self.pool, &answer);
        String::from_utf8(out).unwrap()
    }

    fn reset(&mut self, r#gen: usize, hidden: bool, line: &str) -> Landed {
        assert!(self
            .st
            .search_session
            .as_mut()
            .unwrap()
            .claim_gen(r#gen, "", 64));
        self.run(
            64,
            hidden,
            line,
            Some(ForSession {
                r#gen,
                walking: false,
            }),
        )
    }

    fn land_reset(&mut self, landed: Landed) {
        let scan = landed.job.session.unwrap();
        listwork::finish_session(
            &mut Vec::new(),
            &mut self.st,
            &self.tb,
            &self.pool,
            &mut self.watch,
            landed,
            scan,
        );
    }
}

#[test]
fn search_reset_moves_the_sorted_arena_and_honors_explicit_windows() {
    let mut f = Fixture::new();
    f.dir.dir("folder");
    for row in (0..400).rev() {
        f.dir
            .isolated_file(&format!("folder/render-{row:04}.txt"), "");
    }
    let order = r#"{"by":"name","desc":true}"#;
    f.list(false, order);
    let address = f.st.listing.names.as_ptr();
    f.open(false);
    let text = f.search(1, 350);
    let rows = flea::protocol::parse_reply(text.lines().nth(1).unwrap()).unwrap();
    assert!(matches!(rows, flea::protocol::Reply::Rows { rows, .. } if rows.len() == 350));
    assert!(crate::backend::run::extend_search_listing(&mut f.st, 400));
    assert_eq!(f.st.listing.len(), 400);

    let landed = f.reset(2, false, order);
    let listing = landed.done.result.as_ref().unwrap();
    assert_eq!(
        listing.listing.names.as_ptr(),
        address,
        "same arena, no readdir or sort"
    );
    assert_eq!(listing.read_ms, 0.);
    assert_eq!(listing.sort_ms, 0.);
    assert_eq!(listing.first_metas.len(), 64);
    assert_eq!(listing.listing.name(0), "render-0399.txt");
    assert_eq!(listing.listing.name(399), "render-0000.txt");
    f.land_reset(landed);
    let again = f.reset(3, false, order);
    assert_eq!(again.done.result.unwrap().listing.names.as_ptr(), address);
}

#[test]
fn take_requires_matching_hidden_options() {
    for hidden in [true, false] {
        let mut f = Fixture::new();
        f.dir.dir("folder");
        f.list(false, "{}");
        assert!(f.st.listing.search_reset.is_some());
        f.open(hidden);

        assert_eq!(
            take(&mut f.st).is_some(),
            !hidden,
            "session hidden={hidden}"
        );
    }
}

#[test]
fn search_reset_discards_stale_options_mutations_and_closed_sessions() {
    let mut f = Fixture::new();
    f.dir.dir("folder");
    f.dir.isolated_file("folder/render.txt", "");
    f.dir.isolated_file("folder/.secret", "");
    f.list(false, "{}");
    f.open(false);
    f.search(1, 64);

    f.dir.isolated_file("folder/added.txt", "");
    let landed = f.reset(2, false, "{}");
    assert!(landed.done.result.as_ref().unwrap().read_ms > 0.);
    assert_eq!(
        landed.done.result.as_ref().unwrap().listing.name(0),
        "added.txt"
    );
    f.land_reset(landed);

    let landed = f.reset(3, false, r#"{"desc":true,"groupByKind":true}"#);
    assert!(landed.done.result.as_ref().unwrap().read_ms > 0.);
    assert_eq!(
        landed.done.result.as_ref().unwrap().listing.name(0),
        "render.txt"
    );
    f.land_reset(landed);

    f.search(4, 64);
    let guard = Arc::downgrade(
        &f.st
            .search_session
            .as_ref()
            .unwrap()
            .folder_listing
            .as_ref()
            .unwrap()
            .stamp
            .guard,
    );
    crate::backend::run::close_search_session(&mut f.st);
    assert!(
        guard.upgrade().is_none(),
        "close releases the saved folder watch"
    );
    assert!(f.st.listing.search_reset.is_none());
    f.open(false);
    let landed = f.reset(1, false, r#"{"desc":true,"groupByKind":true}"#);
    assert!(landed.done.result.as_ref().unwrap().read_ms > 0.);
    f.land_reset(landed);

    crate::backend::run::close_search_session(&mut f.st);
    f.list(false, "{}");
    f.open(true);
    let landed = f.reset(1, true, "{}");
    assert!(landed.done.result.as_ref().unwrap().read_ms > 0.);
    assert_eq!(landed.done.result.as_ref().unwrap().listing.len(), 3);
}
