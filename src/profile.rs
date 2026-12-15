use std::{
    collections::HashMap,
    sync::{OnceLock, mpsc},
    time::{Duration, Instant},
};

type Sample = (&'static str, u64);
static SAMPLES: OnceLock<Option<mpsc::SyncSender<Sample>>> = OnceLock::new();

fn sink() -> Option<&'static mpsc::SyncSender<Sample>> {
    SAMPLES.get_or_init(|| {
        if !["RUSTWISP_PROFILE", "RUSTWISP_PROFILE_MEMORY", "RUSTWISP_PROFILE_RENDER"]
            .iter().any(|key| std::env::var(key).is_ok_and(|v| !v.is_empty() && v != "0")) {
            return None;
        }
        let (tx, rx) = mpsc::sync_channel::<Sample>(1024);
        std::thread::Builder::new().name("profile".into()).spawn(move || {
            let mut metrics: HashMap<&'static str, (usize, Vec<u64>)> = HashMap::new();
            while let Ok(first) = rx.recv() {
                let deadline = Instant::now() + Duration::from_secs(5);
                let mut next = Some(first);
                while let Some((name, value)) = next {
                    let (count, samples) = metrics.entry(name).or_default();
                    *count += 1;
                    if samples.len() < 2048 { samples.push(value); }
                    let Some(remaining) = deadline.checked_duration_since(Instant::now()) else { break };
                    next = rx.recv_timeout(remaining).ok();
                }
                for (name, (count, mut values)) in metrics.drain() {
                    values.sort_unstable();
                    let p = |n: usize| values[(values.len() - 1) * n / 100];
                    let unit = if name.ends_with("_bytes") { "bytes" } else { "us" };
                    eprintln!("[profile] {name} n={count} {unit} p50={} p95={} p99={} max={}", p(50), p(95), p(99), p(100));
                }
            }
        }).ok()?;
        Some(tx)
    }).as_ref()
}

pub fn gauge(name: &'static str, value: usize) {
    if let Some(tx) = sink() { let _ = tx.try_send((name, value as u64)); }
}

pub struct Timer(&'static str, Option<Instant>);
impl Timer {
    pub fn new(name: &'static str) -> Self { Self(name, sink().map(|_| Instant::now())) }
}
impl Drop for Timer {
    fn drop(&mut self) {
        if let Some(start) = self.1 { gauge(self.0, start.elapsed().as_micros() as usize); }
    }
}
