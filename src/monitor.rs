use crate::{App, Event, Sample, Traffic};
use chrono::Local;
use std::collections::VecDeque;

use std::io::{BufRead, BufReader, Read};
use std::sync::Mutex;

static PENDING: Mutex<VecDeque<String>> = Mutex::new(VecDeque::new());

pub fn capture(stream: impl Read + Send + 'static) -> std::thread::JoinHandle<()> {
    std::thread::spawn(move || {
        for line in BufReader::new(stream).lines().map_while(Result::ok) {
            let mut queue = PENDING.lock().unwrap();
            queue.push_back(line.chars().take(2048).collect());
            if queue.len() > 500 {
                queue.pop_front();
            }
        }
    })
}

#[derive(Default)]
pub struct Journal {
    app: VecDeque<Event>,
    core: VecDeque<Event>,
}
impl Journal {
    fn record(rows: &mut VecDeque<Event>, level: i32, msg: &str) {
        rows.push_front(Event {
            stamp: Local::now().format("%d.%m.%Y  %H:%M:%S").to_string().into(),
            message: msg.into(),
            level,
        });
        rows.truncate(500);
    }
    pub fn push(&mut self, w: &App, level: i32, msg: &str) {
        Self::record(&mut self.app, level, msg);
        if w.get_log_level() != 4 {
            self.filter(w);
        }
    }
    pub fn drain_core(&mut self, w: &App) {
        let lines = std::mem::take(&mut *PENDING.lock().unwrap());
        if lines.is_empty() {
            return;
        }
        for line in lines {
            Self::record(&mut self.core, 4, &line);
        }
        if w.get_log_level() == 4 {
            self.filter(w);
        }
    }
    pub fn clear(&mut self, w: &App) {
        if w.get_log_level() == 4 {
            PENDING.lock().unwrap().clear();
            self.core.clear();
        } else {
            self.app.clear();
        }
        self.filter(w);
    }
    pub fn filter(&self, w: &App) {
        let filter = w.get_log_level();
        let q = w.get_log_query().trim().to_lowercase();
        let source = if filter == 4 { &self.core } else { &self.app };
        let rows = source
            .iter()
            .filter(|e| {
                (filter == 0 || filter == e.level)
                    && (e.message.to_lowercase().contains(&q) || e.stamp.contains(&q))
            })
            .cloned()
            .collect::<Vec<_>>();
        w.set_events(rows.as_slice().into());
    }
}
fn amount(x: f64) -> String {
    let mut value = x;
    for unit in ["Б", "КБ", "МБ", "ГБ", "ТБ"] {
        if value < 1024. || unit == "ТБ" {
            return if value >= 100. || unit == "Б" {
                format!("{value:.0} {unit}")
            } else {
                format!("{value:.1} {unit}")
            };
        }
        value /= 1024.;
    }
    unreachable!()
}
fn rate(x: f64) -> slint::SharedString {
    format!("{}/с", amount(x)).into()
}
#[derive(Default)]
pub struct History {
    samples: VecDeque<(u64, [f64; 2])>,
    peak: [f64; 2],
    total: [u64; 2],
}
impl History {
    pub fn reset(&mut self, w: &App) {
        *self = Self::default();
        w.set_started(Local::now().format("%d.%m.%Y  %H:%M:%S").to_string().into());
        self.render(w, 0, [0., 0.]);
    }
    pub fn update(&mut self, w: &App, elapsed: u64, dt: f64, bytes: [u64; 2]) {
        let mut speed = [0.; 2];
        for i in 0..2 {
            speed[i] = bytes[i].saturating_sub(self.total[i]) as f64 / dt.max(0.01);
            self.peak[i] = self.peak[i].max(speed[i]);
        }
        self.total = bytes;
        self.samples.push_back((elapsed, speed));
        while self
            .samples
            .front()
            .is_some_and(|s| elapsed.saturating_sub(s.0) >= 60)
        {
            self.samples.pop_front();
        }
        self.render(w, elapsed, speed);
    }
    fn render(&self, w: &App, elapsed: u64, speed: [f64; 2]) {
        w.set_duration(
            format!(
                "{:02}:{:02}:{:02}",
                elapsed / 3600,
                elapsed / 60 % 60,
                elapsed % 60
            )
            .into(),
        );
        w.set_down(rate(speed[0]));
        w.set_up(rate(speed[1]));
        let max = self
            .samples
            .iter()
            .flat_map(|(_, s)| s)
            .copied()
            .fold(1., f64::max);
        let mut samples = vec![Sample::default(); 60];
        for &(t, s) in &self.samples {
            let slot = 59 - elapsed.saturating_sub(t) as usize;
            samples[slot] = Sample {
                rx: (s[0] / max) as f32,
                tx: (s[1] / max) as f32,
            };
        }
        w.set_samples(samples.as_slice().into());
        w.set_scale(rate(max));
        let values = [0, 1].map(|i| Traffic {
            total: amount(self.total[i] as f64).into(),
            peak: rate(self.peak[i]),
            avg: rate(self.total[i] as f64 / elapsed.max(1) as f64),
        });
        w.set_traffic(values.as_slice().into());
    }
}
#[test]
fn units() {
    assert_eq!(amount(1024.), "1.0 КБ");
    assert_eq!(amount(1572864.), "1.5 МБ");
}
