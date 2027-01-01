use serde::Serialize;
use std::{collections::VecDeque, time::Instant};

const CAP: usize = 512;

#[derive(Serialize)]
struct TraceEvent {
    name: &'static str,
    cat: &'static str,
    ts_us: u64,
    dur_us: u64,
}

#[derive(Default, Serialize)]
pub struct Stats {
    pub registry_open_ms: f64,
    pub translations_ms: f64,
    pub hd_scan_ms: f64,
    pub session_new_ms: f64,
    pub boot_total_ms: f64,
    dispatch_count: u64,
    dispatch_last_ms: f64,
    dispatch_max_ms: f64,
    dispatch_total_ms: f64,
    sprite_hits: u64,
    sprite_misses: u64,
    sprite_last_ms: f64,
    sprite_total_ms: f64,
    audio_hits: u64,
    audio_misses: u64,
    audio_last_ms: f64,
    audio_total_ms: f64,
}

pub struct Profiler {
    start: Instant,
    pub stats: Stats,
    events: VecDeque<TraceEvent>,
}
impl Profiler {
    pub fn new(start: Instant) -> Self {
        Self {
            start,
            stats: Stats::default(),
            events: VecDeque::with_capacity(CAP),
        }
    }
    fn record(&mut self, name: &'static str, cat: &'static str, start: Instant) -> f64 {
        let elapsed = start.elapsed();
        if self.events.len() == CAP {
            self.events.pop_front();
        }
        self.events.push_back(TraceEvent {
            name,
            cat,
            ts_us: start.duration_since(self.start).as_micros() as u64,
            dur_us: elapsed.as_micros() as u64,
        });
        elapsed.as_secs_f64() * 1000.
    }
    pub fn boot(&mut self, name: &'static str, start: Instant) -> f64 {
        self.record(name, "boot", start)
    }
    pub fn dispatch(&mut self, start: Instant) {
        let ms = self.record("dispatch", "session", start);
        let s = &mut self.stats;
        s.dispatch_count += 1;
        s.dispatch_last_ms = ms;
        s.dispatch_max_ms = s.dispatch_max_ms.max(ms);
        s.dispatch_total_ms += ms;
    }
    pub fn sprite(&mut self, name: &'static str, start: Instant, hit: bool) {
        let ms = self.record(name, "sprite", start);
        let s = &mut self.stats;
        if hit {
            s.sprite_hits += 1;
        } else {
            s.sprite_misses += 1;
        }
        s.sprite_last_ms = ms;
        s.sprite_total_ms += ms;
    }
    pub fn audio(&mut self, start: Instant, hit: bool) {
        let ms = self.record("load_audio", "audio", start);
        let s = &mut self.stats;
        if hit {
            s.audio_hits += 1;
        } else {
            s.audio_misses += 1;
        }
        s.audio_last_ms = ms;
        s.audio_total_ms += ms;
    }
    pub fn trace(&self) -> String {
        let events: Vec<_> = self
            .events
            .iter()
            .map(|e| {
                serde_json::json!({
                    "name":e.name,"cat":e.cat,"ph":"X","ts":e.ts_us,"dur":e.dur_us,"pid":1,"tid":1
                })
            })
            .collect();
        serde_json::to_string(&events).unwrap()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn bounded_trace_and_totals() {
        let mut p = Profiler::new(Instant::now());
        p.boot("open", Instant::now());
        for _ in 0..CAP - 2 {
            p.dispatch(Instant::now());
        }
        p.sprite("load_sprite", Instant::now(), true);
        p.audio(Instant::now(), false);
        let events: Vec<serde_json::Value> = serde_json::from_str(&p.trace()).unwrap();
        assert_eq!(events.len(), CAP);
        assert_eq!(events[0]["name"], "dispatch");
        assert_eq!(events[CAP - 1]["ph"], "X");
        assert_eq!(p.stats.dispatch_count, CAP as u64 - 2);
        assert_eq!((p.stats.sprite_hits, p.stats.audio_misses), (1, 1));
    }
}
