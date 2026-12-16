//! Nexon's clock: how far this PC's clock is off it, learned from the time Nexon's servers
//! state as they answer.
//!
//! The hours of a maintenance are Nexon's, and the clock of a PC is whatever it was last
//! set to: minutes off in a PC room, drifting at home. What the maintenance watch holds
//! against those hours is this PC's clock set right by Nexon's. Nothing that is written to
//! a file goes by it.

use std::collections::VecDeque;
use std::time::{SystemTime, UNIX_EPOCH};

use mfp_kms::notice::{KOREA_AHEAD, Seconds};

/// A stated time that is further from this PC's clock than this is taken for a mistake:
/// with a clock a day off, no secure connection to Nexon comes about in the first place.
const ABSURD: i64 = 24 * 3600 * 1000;
/// An answer that took longer than this says too little of when it was written.
const SLOW: i64 = 5_000;
/// How many of the last answers the clock goes by.
const KEPT: usize = 5;
/// What one answer can tell: the server states whole seconds. A PC whose clock is no
/// further off than this is left as it is, since setting it by less would be setting it by
/// the noise.
const TELLS: i64 = 1_000;

/// How far Nexon's clock is ahead of this PC's, as the last answers show it.
#[derive(Debug, Default)]
pub(crate) struct Clock {
    /// By how many milliseconds each of them showed Nexon's clock to be ahead.
    ahead: VecDeque<i64>,
    /// By how many milliseconds it is taken to be ahead for a moment the page counts down to;
    /// see [`Clock::on_this_pc`].
    settled: i64,
}

impl Clock {
    /// Takes in the time a server stated (whole seconds, Korean time) in an answer to a
    /// question that was sent at `sent` and had arrived at `received`, by this PC's clock
    /// in Korean milliseconds.
    ///
    /// The server wrote down the second it was in while the question was on its way there
    /// and the answer on its way back: on average half a second into it, in the middle of
    /// the two moments. That is good to about a second and half the time the answer took.
    pub(crate) fn learn(&mut self, sent: i64, received: i64, stated: Seconds) {
        let took = received - sent;
        let ahead = stated * 1000 + 500 - (sent + took / 2);
        if !(0..=SLOW).contains(&took) || ahead.abs() > ABSURD {
            return;
        }
        if self.ahead.len() == KEPT {
            self.ahead.pop_front();
        }
        self.ahead.push_back(ahead);
        let middle = self.middle();
        if (middle - self.settled).abs() > TELLS {
            self.settled = middle;
        }
    }

    /// By how many milliseconds the last answers show Nexon's clock to be ahead of this PC's:
    /// the middle one of them, so that one answer with a wrong time moves nothing. Of two that
    /// is the one nearer to this PC's clock.
    fn middle(&self) -> i64 {
        let mut shown: Vec<i64> = self.ahead.iter().copied().collect();
        shown.sort_unstable();
        match shown.as_slice() {
            [] => 0,
            [only] => *only,
            [one, other] => *if one.abs() <= other.abs() { one } else { other },
            more => more[more.len() / 2],
        }
    }

    /// By how many milliseconds Nexon's clock is ahead of this PC's: nothing until an answer
    /// has shown it, and nothing while the two agree as far as an answer can tell.
    fn ahead(&self) -> i64 {
        let ahead = self.middle();
        if ahead.abs() <= TELLS { 0 } else { ahead }
    }

    /// The moment `pc` of this PC's clock, by Nexon's.
    pub(crate) fn corrected(&self, pc: i64) -> i64 {
        pc + self.ahead()
    }

    /// When this PC's clock shows the moment `at` of Nexon's, in milliseconds since 1970: for
    /// the page, which counts down to that moment by this PC's clock.
    ///
    /// Every answer shows the two clocks a little further apart or closer together. A moment
    /// that moved with each of them would make the seconds on the screen jump. So it stays
    /// where it is until the answers put it further off than an answer can be mistaken.
    pub(crate) fn on_this_pc(&self, at: Seconds) -> i64 {
        (at - KOREA_AHEAD) * 1000 - self.settled
    }
}

/// Now by this PC's clock, in Korean time, in milliseconds since 1970.
pub(crate) fn pc_now() -> i64 {
    let since = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default();
    i64::try_from(since.as_millis()).unwrap_or(i64::MAX) + KOREA_AHEAD * 1000
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A moment of the tests' own, in Korean seconds.
    const NOON: i64 = 1_800_000_000;

    /// An answer that took 40 ms, to a PC whose clock is `fast` milliseconds ahead of
    /// Nexon's, when Nexon's clock stood `into` milliseconds into its second.
    fn answer(clock: &mut Clock, fast: i64, into: i64) {
        let sent = NOON * 1000 + into - 20 + fast;
        clock.learn(sent, sent + 40, NOON);
    }

    #[test]
    fn a_clock_that_is_minutes_off_is_set_right_by_what_nexon_states() {
        for fast in [120_000, -120_000, 7_000, -3_600_000] {
            let mut clock = Clock::default();
            // Until an answer has come, this PC's clock is all there is.
            assert_eq!(clock.corrected(NOON * 1000), NOON * 1000);
            for into in [0, 250, 500, 750, 999] {
                answer(&mut clock, fast, into);
            }
            // Good to the half second the stated time leaves open.
            let off = clock.corrected(NOON * 1000 + fast) - NOON * 1000;
            assert!(off.abs() <= 500, "{fast}: {off}");
        }
    }

    #[test]
    fn a_clock_that_agrees_as_far_as_an_answer_can_tell_is_left_alone() {
        for fast in [0, 300, -400] {
            let mut clock = Clock::default();
            for into in [0, 250, 500, 750, 999] {
                answer(&mut clock, fast, into);
            }
            assert_eq!(clock.ahead(), 0, "{fast}");
        }
    }

    /// The seconds on the screen run by this: whatever each answer says within the second it
    /// leaves open, the moment they run to is the one it was.
    #[test]
    fn a_moment_the_page_counts_down_to_stays_where_it_is_while_the_clocks_do() {
        let by_this_pc = |fast: i64| (NOON - KOREA_AHEAD) * 1000 + fast;
        // Where in its second Nexon's clock stood at each answer, the furthest apart first.
        let moments = [0, 999, 999, 999, 0, 0, 0, 500, 999, 0, 250, 750, 999, 999, 1, 1, 1, 998];
        for fast in [0, 300, -400, 900, 1_000, -1_000, 1_300, 1_600, 120_000, -3_600_000] {
            let mut clock = Clock::default();
            assert_eq!(clock.on_this_pc(NOON), by_this_pc(0));
            let mut told = Vec::new();
            for into in moments {
                answer(&mut clock, fast, into);
                told.push(clock.on_this_pc(NOON));
            }
            let off = told[0] - by_this_pc(fast);
            assert!(off.abs() <= 1_500, "{fast}: {off}");
            // It moves once at the most: from this PC's own clock to Nexon's.
            told.dedup();
            assert!(told.len() <= 2, "{fast}: {told:?}");
            let off = told[told.len() - 1] - by_this_pc(fast);
            assert!(off.abs() <= 1_500, "{fast}: {off}");
        }
        // This PC's clock is set right while the app is open: the moment follows, as soon as
        // most of the last answers were given to the new one.
        let mut clock = Clock::default();
        for into in [100, 300, 500, 700, 900] {
            answer(&mut clock, 120_000, into);
        }
        assert!((clock.on_this_pc(NOON) - by_this_pc(120_000)).abs() <= 500);
        for into in [100, 500, 900] {
            answer(&mut clock, 0, into);
        }
        assert!((clock.on_this_pc(NOON) - by_this_pc(0)).abs() <= 500);
    }

    #[test]
    fn one_answer_with_a_wrong_time_moves_nothing() {
        // Among answers that agree.
        let mut clock = Clock::default();
        for into in [100, 500, 900] {
            answer(&mut clock, 120_000, into);
        }
        let before = clock.ahead();
        clock.learn(NOON * 1000, NOON * 1000 + 40, NOON + 3_000);
        // The middle one is another of those that agree, at most.
        assert!((clock.ahead() - before).abs() <= 500, "{} after {before}", clock.ahead());
        // As the second answer there is: the one nearer to this PC's clock holds.
        let mut clock = Clock::default();
        answer(&mut clock, 0, 500);
        clock.learn(NOON * 1000, NOON * 1000 + 40, NOON + 3_000);
        assert_eq!(clock.ahead(), 0);
        // And it is gone once five answers have come after it.
        let mut clock = Clock::default();
        clock.learn(NOON * 1000, NOON * 1000 + 40, NOON + 3_000);
        assert_eq!(clock.ahead(), 3_000_480);
        for into in [100, 300, 500, 700, 900] {
            answer(&mut clock, 0, into);
        }
        assert_eq!(clock.ahead(), 0);
    }

    #[test]
    fn a_time_that_cannot_be_right_and_an_answer_that_took_too_long_are_not_gone_by() {
        let mut clock = Clock::default();
        // More than a day off.
        clock.learn(NOON * 1000, NOON * 1000 + 40, NOON + 2 * 86_400);
        clock.learn(NOON * 1000, NOON * 1000 + 40, NOON - 2 * 86_400);
        // Six seconds on its way, and one that came back before it was sent.
        clock.learn(NOON * 1000, NOON * 1000 + 6_000, NOON + 120);
        clock.learn(NOON * 1000, NOON * 1000 - 1, NOON + 120);
        assert_eq!(clock.ahead(), 0);
        assert!(clock.ahead.is_empty());
    }
}
