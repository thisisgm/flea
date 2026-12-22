//! A model of the real clipboard: one history, two watchers that name it in order but late, and two backends whose writes run and answer in order but late, with each read beside them at any time. Whatever a press trusts unread is the newest selection the window was told of, and never a cut it already spent.
use super::harness::english;
use super::{Clip, PendingPaste, ReadOut, Session};
use crate::i18n::I18n;
use spends::{Moving, Name};
use std::collections::VecDeque;

mod spends;

const SEEDS: std::ops::Range<u64> = 0..20_000;

// One selection the clipboard held; a token names one publish for good.
fn clip(moving: bool, path: &str, token: &str) -> Clip {
    Clip {
        paths: vec![path.into()],
        moving,
        token: token.into(),
    }
}

fn op(clip: &Clip) -> &'static str {
    if clip.is_empty() {
        "none"
    } else {
        clip.file_op()
    }
}

#[derive(Clone, Copy, PartialEq)]
enum State {
    Pending,
    Answered,
    // Its backend ended before it answered.
    Lost,
}

struct Copy {
    clip: Clip,
    side: usize,
    state: State,
}

enum Write {
    Set(usize),
    // A moved cut is cleared where the clipboard still holds it: by its token, or as any cut of its files where none was known.
    Clear(Clip),
}

// A read runs on its own thread, so nothing orders it with the writes.
enum Read {
    Asked,
    Saw(usize),
}

#[derive(Default)]
struct Side {
    writes: VecDeque<Write>,
    // Each answered copy, and the history entry it became; None where it was refused.
    answers: VecDeque<(usize, Option<usize>)>,
    read: Option<Read>,
    // The next history entry this watcher names, and whether it still runs.
    next: usize,
    ended: bool,
}

struct World {
    session: Session,
    history: Vec<Clip>,
    copies: Vec<Copy>,
    sides: [Side; 2],
    // The newest history entry any report or answer has named so far.
    told: usize,
    // What was named since the newest copy that may have replaced it.
    rivals: Vec<usize>,
    moves: Vec<Moving>,
    // Every cut a finished paste used up.
    spent: Vec<Name>,
    seed: u64,
    log: Vec<String>,
}

impl World {
    fn new(seed: u64) -> Self {
        let mut world = Self {
            session: Session::new(),
            history: vec![Clip::empty()],
            copies: Vec::new(),
            sides: Default::default(),
            told: 0,
            rivals: Vec::new(),
            moves: Vec::new(),
            spent: Vec::new(),
            seed: seed.wrapping_mul(0x9e37_79b9_7f4a_7c15) | 1,
            log: Vec::new(),
        };
        world.fail(0, "unwatched");
        world.fail(1, "unwatched");
        world
    }

    fn roll(&mut self, below: usize) -> usize {
        self.seed ^= self.seed << 13;
        self.seed ^= self.seed >> 7;
        self.seed ^= self.seed << 17;
        (self.seed >> 33) as usize % below
    }

    // The newest place in the history that holds this selection.
    fn place(&self, clip: &Clip) -> Option<usize> {
        self.history.iter().rposition(|held| held == clip)
    }

    fn land(&mut self, clip: Clip) -> usize {
        let place = self.history.len();
        self.log.push(format!("{} is {place}", clip.token));
        self.history.push(clip);
        place
    }

    fn tell(&mut self, place: usize) {
        self.told = self.told.max(place);
        if !self.history[place].token.starts_with("own") {
            self.rivals.push(place);
        }
    }

    fn fail(&mut self, at: usize, error: &str) {
        self.log.push(format!("{at} {error}"));
        self.session
            .on_changed(at as u64, "none", Vec::new(), String::new(), error);
    }

    fn step(&mut self, en: &I18n) {
        let at = self.roll(2);
        match self.roll(14) {
            0 => self.foreign(),
            1 if self.copies.len() < 4 => self.copy(at),
            2 | 3 => self.work(at),
            4 | 5 => self.answer(en, at),
            6..=8 => self.watch(at),
            9 if self.roll(6) == 0 => {
                self.sides[at].ended = true;
                self.fail(at, "ended");
            }
            9 if self.roll(6) == 0 => self.restart(at),
            10 | 11 => self.finish(),
            _ => self.press(en, at),
        }
    }

    fn foreign(&mut self) {
        let name = self.history.len();
        let moving = self.roll(2) == 0;
        // Another Flea window names its copy with a token, and any other program with none.
        let token = format!("foreign-{name}");
        let files = match self.roll(8) {
            0 => Clip::empty(),
            // It may offer the very files this window copied.
            1 if !self.copies.is_empty() => {
                let same = self.roll(self.copies.len());
                let same = &self.copies[same].clip;
                clip(same.moving, &same.paths[0], &token)
            }
            1..=4 => clip(moving, "/other/flea", &token),
            // Or the same files again, which no token tells apart.
            5 => clip(moving, "/other/any", ""),
            _ => clip(moving, &format!("/other/{name}"), ""),
        };
        self.land(files);
    }

    fn copy(&mut self, side: usize) {
        let name = self.copies.len();
        // Two copies in a row may name the same files.
        let clip = clip(
            name.is_multiple_of(2),
            &format!("/files/{}", name / 2 * 2),
            "",
        );
        self.session
            .set(side as u64, clip.paths.clone(), clip.moving);
        self.copies.push(Copy {
            clip,
            side,
            state: State::Pending,
        });
        self.rivals.clear();
        self.sides[side].writes.push_back(Write::Set(name));
        self.log.push(format!("{side} copies own-{name}"));
    }

    fn publish(&mut self, name: usize) -> usize {
        let mut own = self.copies[name].clip.clone();
        own.token = format!("own-{name}");
        self.land(own)
    }

    fn work(&mut self, at: usize) {
        if self.roll(2) == 0 {
            if let Some(read @ Read::Asked) = &mut self.sides[at].read {
                *read = Read::Saw(self.history.len() - 1);
                self.log.push(format!("{at} reads"));
            }
            return;
        }
        match self.sides[at].writes.pop_front() {
            None => {}
            // The owner may take its time to end, whatever the backend writes meanwhile.
            Some(clear @ Write::Clear(_)) if self.roll(3) == 0 => {
                self.sides[at].writes.push_back(clear);
            }
            Some(Write::Clear(cut)) => {
                let held = &self.history[self.history.len() - 1];
                let files = cut.token.is_empty() && held.moving && held.paths == cut.paths;
                if files || (!cut.token.is_empty() && held.token == cut.token) {
                    self.land(Clip::empty());
                }
            }
            Some(Write::Set(name)) => {
                let landed = (self.roll(5) != 0).then(|| self.publish(name));
                self.sides[at].answers.push_back((name, landed));
            }
        }
    }

    fn answer(&mut self, en: &I18n, at: usize) {
        let side = at as u64;
        if self.roll(2) == 0 {
            if let Some(Read::Saw(read)) = self.sides[at].read {
                self.sides[at].read = None;
                self.log.push(format!("{at} answers get {read}"));
                let ok = self.roll(6) != 0;
                if ok {
                    self.tell(read);
                }
                let held = self.history[read].clone();
                let op = op(&held);
                let seen = held.clone();
                let (_, pendings) = self.session.on_get(side, ok, op, held.paths, held.token);
                assert_eq!(pendings.len(), 1);
                // The waiting paste fires now, and only a read that names a spent cut moves it.
                if !ok || seen != *self.session.current() {
                    self.unspent();
                }
                self.paste(at);
            }
            return;
        }
        let Some((name, landed)) = self.sides[at].answers.pop_front() else {
            return;
        };
        self.log.push(format!("{at} answers own-{name} {landed:?}"));
        self.copies[name].state = State::Answered;
        if let Some(place) = landed {
            self.told = self.told.max(place);
            // The two backends work in no known order.
            if self.copies.last().is_some_and(|newest| newest.side != at) {
                self.rivals.push(place);
            }
        }
        let token = landed.map_or(String::new(), |_| format!("own-{name}"));
        self.session
            .on_set(en, side, landed.is_some(), &token, "refused");
    }

    fn watch(&mut self, at: usize) {
        let next = self.sides[at].next;
        if self.sides[at].ended || next == self.history.len() {
            return;
        }
        self.sides[at].next += 1;
        if self.roll(12) == 0 {
            // One selection it cannot read; the next one brings it back.
            return self.fail(at, "over the cap");
        }
        self.tell(next);
        self.log.push(format!("{at} names {next}"));
        let named = self.history[next].clone();
        let op = op(&named);
        self.session
            .on_changed(at as u64, op, named.paths, named.token, "");
    }

    // The backend ends, perhaps right after a publish it never answers, and another takes its place.
    fn restart(&mut self, at: usize) {
        if let Some(Write::Set(name)) = self.sides[at].writes.pop_front()
            && self.roll(2) == 0
        {
            self.publish(name);
        }
        self.sides[at] = Side {
            next: self.history.len() - 1,
            ..Side::default()
        };
        for copy in self.copies.iter_mut().filter(|copy| copy.side == at) {
            if copy.state == State::Pending {
                copy.state = State::Lost;
            }
        }
        self.session.disconnected(at as u64);
        self.fail(at, "restarts");
    }

    // The window's newest copy, unanswered or refused, falls only to what may have come after it.
    fn stands(&self, newest: usize) -> bool {
        let place = self.place(&Clip {
            token: format!("own-{newest}"),
            ..self.copies[newest].clip.clone()
        });
        // Until a copy of the same files is answered, a report of them may be that copy.
        let awaited = |rival: &Clip| {
            self.copies.iter().any(|copy| {
                copy.state == State::Pending
                    && copy.clip.moving == rival.moving
                    && copy.clip.paths == rival.paths
            })
        };
        self.copies[newest].state != State::Lost
            && self.rivals.iter().all(|rival| {
                place.is_some_and(|place| place >= *rival) || awaited(&self.history[*rival])
            })
    }

    fn press(&mut self, en: &I18n, at: usize) {
        let pending = PendingPaste::transfer("/dest");
        let (_, read) = self.session.read_for_paste(en, at as u64, pending);
        self.log.push(format!("{at} presses: {read:?}"));
        if read == ReadOut::Wait {
            self.sides[at].read = Some(Read::Asked);
        }
        if read != ReadOut::Now {
            return;
        }
        self.unspent();
        let current = self.session.current();
        let newest = self.copies.len().checked_sub(1);
        let known = match newest.filter(|newest| self.copies[*newest].clip == *current) {
            Some(newest) => self.stands(newest),
            None => self.place(current) >= Some(self.told),
        };
        assert!(
            known,
            "trusts {current:?}, told of {}: {:#?}",
            self.told, self.log
        );
        self.paste(at);
    }
}

#[test]
fn nothing_older_than_the_window_was_told_of_is_ever_pasted_unread() {
    let en = english();
    let mut trusted = 0;
    for seed in SEEDS {
        let mut world = World::new(seed);
        for _ in 0..60 {
            world.step(&en);
        }
        trusted += world
            .log
            .iter()
            .filter(|line| line.ends_with("Now"))
            .count();
    }
    // The model presses enough on a known clipboard to mean something.
    assert!(trusted > SEEDS.count(), "{trusted}");
}
