use super::{frame, observation_frame};
use crate::capture::quoted;
use crate::{TeachError, hex};
use ng_contract::Digest;
use ng_observe::Observation;
use std::str::FromStr;
use std::sync::{
    Arc, Condvar, Mutex,
    mpsc::{Receiver, SyncSender, sync_channel},
};
use std::time::{Duration, Instant};

const QUEUE_FRAMES: usize = 256;
const MAX_SUBSCRIBERS: usize = 16;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pace(f64);

impl Pace {
    pub const REAL_TIME: Self = Self(1.0);
    const PAUSED: Self = Self(0.0);
    const UNBOUNDED: Self = Self(f64::INFINITY);

    fn json(self) -> String {
        if self == Self::UNBOUNDED {
            r#""unbounded""#.to_string()
        } else {
            self.0.to_string()
        }
    }

    fn delay(self, span_ns: u64, elapsed: Duration) -> Option<Duration> {
        if self == Self::PAUSED {
            return None;
        }
        let due_s = span_ns as f64 / 1e9 / self.0;
        // A tiny positive pace can put the deadline beyond the platform clock. Controls wake this wait.
        Some(Duration::from_secs_f64(
            (due_s - elapsed.as_secs_f64()).clamp(0.0, 3600.0),
        ))
    }
}

impl FromStr for Pace {
    type Err = String;

    fn from_str(word: &str) -> Result<Self, String> {
        let mantissa = word.split_once(['e', 'E']).map_or(word, |(mantissa, _)| mantissa);
        match word {
            "pause" => Ok(Self::PAUSED),
            "unbounded" => Ok(Self::UNBOUNDED),
            _ => match word.parse::<f64>() {
                Ok(0.0) if mantissa.bytes().all(|b| matches!(b, b'0' | b'.')) => Ok(Self::PAUSED),
                Ok(rate) if rate.is_finite() && rate > 0.0 => Ok(Self(rate)),
                _ => Err(format!("invalid pace {word}")),
            },
        }
    }
}

pub(super) enum Change {
    Resume,
    Set(Pace),
}

impl FromStr for Change {
    type Err = String;

    fn from_str(word: &str) -> Result<Self, String> {
        match word {
            "resume" => Ok(Self::Resume),
            _ => word.parse().map(Self::Set),
        }
    }
}

struct State {
    time_ns: u64,
    base_ns: u64,
    base_wall: Instant,
    pace: Pace,
    resume: Pace,
    waiting_for_client: bool,
    finished: bool,
    clients: Vec<SyncSender<Arc<str>>>,
}

impl State {
    fn reset_origin(&mut self) {
        self.base_ns = self.time_ns;
        self.base_wall = Instant::now();
    }

    fn delay(&self, target_ns: u64) -> Option<Duration> {
        if self.waiting_for_client {
            return None;
        }
        self.pace
            .delay(target_ns - self.base_ns, self.base_wall.elapsed())
    }

    fn clock_fields(&self) -> String {
        format!(r#""time_ns":"{}","pace":{}"#, self.time_ns, self.pace.json())
    }

    fn broadcast(&mut self, frame: String) {
        let shared: Arc<str> = frame.into();
        self.clients
            .retain(|client| client.try_send(shared.clone()).is_ok());
    }
}

pub(super) struct Live {
    metadata: String,
    state: Mutex<State>,
    changed: Condvar,
}

pub(super) struct Subscription {
    pub header: String,
    pub frames: Receiver<Arc<str>>,
}

impl Live {
    pub fn new(metadata: String, time_ns: u64, pace: Pace, waiting_for_client: bool) -> Self {
        Self {
            metadata,
            state: Mutex::new(State {
                time_ns,
                base_ns: time_ns,
                base_wall: Instant::now(),
                pace,
                resume: if pace == Pace::PAUSED {
                    Pace::REAL_TIME
                } else {
                    pace
                },
                waiting_for_client,
                finished: false,
                clients: Vec::new(),
            }),
            changed: Condvar::new(),
        }
    }

    pub fn subscribe(&self) -> Option<Subscription> {
        let mut state = self.state.lock().unwrap();
        if state.finished || state.clients.len() >= MAX_SUBSCRIBERS {
            return None;
        }
        let (sender, frames) = sync_channel(QUEUE_FRAMES);
        let header = frame("header", &format!("{},{}", self.metadata, state.clock_fields()));
        state.clients.push(sender);
        if state.waiting_for_client {
            state.waiting_for_client = false;
            state.reset_origin();
            self.changed.notify_all();
        }
        Some(Subscription { header, frames })
    }

    pub fn set_pace(&self, change: Change) -> Option<String> {
        let mut state = self.state.lock().unwrap();
        if state.finished {
            return None;
        }
        let pace = match change {
            Change::Resume => state.resume,
            Change::Set(pace) => pace,
        };
        if state.pace != pace {
            state.reset_origin();
            state.pace = pace;
            if pace != Pace::PAUSED {
                state.resume = pace;
            }
            let changed = frame("heartbeat", &state.clock_fields());
            state.broadcast(changed);
            self.changed.notify_all();
        }
        Some(format!("{{{}}}", state.clock_fields()))
    }

    pub fn publish_at(&self, time_ns: u64, rows: &[Observation]) {
        let mut state = self.state.lock().unwrap();
        loop {
            match state.delay(time_ns) {
                Some(Duration::ZERO) => break,
                Some(delay) => state = self.changed.wait_timeout(state, delay).unwrap().0,
                None => state = self.changed.wait(state).unwrap(),
            }
        }
        state.time_ns = time_ns;
        for row in rows {
            if state.clients.is_empty() {
                break;
            }
            state.broadcast(observation_frame(time_ns, row));
        }
    }

    pub fn heartbeats(&self) {
        let mut state = self.state.lock().unwrap();
        loop {
            state = self
                .changed
                .wait_timeout_while(state, Duration::from_millis(250), |s| !s.finished)
                .unwrap()
                .0;
            if state.finished {
                return;
            }
            let heartbeat = frame("heartbeat", &state.clock_fields());
            state.broadcast(heartbeat);
        }
    }

    pub fn finished(&self) -> bool {
        self.state.lock().unwrap().finished
    }

    pub fn finish(&self, result: &Result<Digest, TeachError>) {
        let mut state = self.state.lock().unwrap();
        let clock = state.clock_fields();
        let last = match result {
            Err(reason) => frame(
                "fault",
                &format!(r#"{clock},"reason":{}"#, quoted(&reason.to_string())),
            ),
            Ok(seal) => frame("end", &format!(r#"{clock},"seal":"{}""#, hex(seal))),
        };
        state.broadcast(last);
        state.clients.clear();
        state.finished = true;
        self.changed.notify_all();
    }
}

#[cfg(test)]
mod tests {
    use super::{Change, Live, Pace, QUEUE_FRAMES};
    use crate::TeachError;
    use ng_contract::Digest;
    use std::io;
    use std::time::Duration;

    #[test]
    fn only_pause_and_an_unsigned_zero_decimal_stop_the_clock() {
        for word in ["pause", "0", "0.0", "0e0", ".00E-400"] {
            assert_eq!(word.parse(), Ok(Pace::PAUSED), "{word}");
        }
        for word in ["-1e-324", "1e-400", "-0", "-0.0", "+0", "NaN", "inf", "-1"] {
            assert!(word.parse::<Pace>().is_err(), "{word}");
        }
        assert_eq!("5e-324".parse(), Ok(Pace(f64::from_bits(1))));
    }

    #[test]
    fn a_rate_schedules_against_elapsed_time_including_time_spent_stepping() {
        let elapsed = Duration::from_millis(100);
        for (word, remaining_ms) in [
            ("0", None),
            ("1", Some(900)),
            ("4", Some(150)),
            ("unbounded", Some(0)),
        ] {
            let pace = word.parse::<Pace>().unwrap();
            assert_eq!(
                pace.delay(1_000_000_000, elapsed),
                remaining_ms.map(Duration::from_millis)
            );
        }
    }

    #[test]
    fn a_full_subscriber_queue_closes_after_its_last_contiguous_frame() {
        let live = Live::new(String::new(), 0, Pace::REAL_TIME, false);
        let slow = live.subscribe().unwrap();
        let reading = live.subscribe().unwrap();
        for n in 0..QUEUE_FRAMES + 2 {
            let row = n.to_string();
            live.state.lock().unwrap().broadcast(row.clone());
            assert_eq!(&*reading.frames.try_recv().unwrap(), row);
        }
        live.finish(&Ok(Digest::of_canonical(b"synthetic end")));
        assert!(reading.frames.recv().unwrap().starts_with("event: end\n"));
        assert!(reading.frames.recv().is_err());
        for n in 0..QUEUE_FRAMES {
            assert_eq!(&*slow.frames.try_recv().unwrap(), n.to_string());
        }
        assert_eq!(
            slow.frames.try_recv(),
            Err(std::sync::mpsc::TryRecvError::Disconnected)
        );
    }

    #[test]
    fn reissuing_the_current_rate_preserves_the_deadline_for_the_in_flight_head() {
        let live = Live::new(String::new(), 0, Pace::REAL_TIME, false);
        live.set_pace(Change::Set("4".parse().unwrap())).unwrap();
        live.publish_at(1_000_000, &[]);
        let origin = live.state.lock().unwrap().base_wall;
        for word in ["4", "4.0", "resume"] {
            live.set_pace(word.parse().unwrap()).unwrap();
            let state = live.state.lock().unwrap();
            assert_eq!(state.base_wall, origin);
            assert_eq!(state.base_ns, 0);
        }
    }

    #[test]
    fn a_fault_with_line_breaks_occupies_one_event() {
        let live = Live::new(String::new(), 5, Pace::REAL_TIME, false);
        let client = live.subscribe().unwrap();
        live.finish(&Err(TeachError::Io(io::Error::other("one\r\ntwo"))));
        assert_eq!(
            &*client.frames.recv().unwrap(),
            concat!(
                "event: fault\n",
                r#"data: {"time_ns":"5","pace":1,"reason":"one\u000d\u000atwo"}"#,
                "\n\n"
            )
        );
        assert!(client.frames.recv().is_err());
    }
}
