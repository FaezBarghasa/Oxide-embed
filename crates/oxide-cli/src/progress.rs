use std::io::{IsTerminal, Write};
use std::time::{Duration, Instant};

pub struct ProgressBar {
    label: String,
    total: usize,
    current: usize,
    start: Instant,
    last_draw: Instant,
    is_tty: bool,
}

impl ProgressBar {
    pub fn new(label: impl Into<String>, total: usize) -> Self {
        let now = Instant::now();
        let pb = Self {
            label: label.into(),
            total: total.max(1),
            current: 0,
            start: now,
            last_draw: now - Duration::from_secs(10),
            is_tty: std::io::stdout().is_terminal(),
        };
        pb.draw(true);
        pb
    }

    pub fn set(&mut self, current: usize) {
        self.current = current.min(self.total);
        if self.last_draw.elapsed() >= Duration::from_millis(80) || self.current == self.total {
            self.draw(false);
            self.last_draw = Instant::now();
        }
    }

    pub fn inc(&mut self, delta: usize) {
        self.set(self.current + delta);
    }

    pub fn finish(&mut self) {
        self.current = self.total;
        self.draw(true);
        if self.is_tty {
            println!();
        }
    }

    fn draw(&self, force: bool) {
        if !self.is_tty && !force && self.current < self.total {
            return;
        }
        let elapsed = self.start.elapsed().as_secs_f64();
        let pct = (self.current * 100) / self.total;
        let width = 24usize;
        let filled = (self.current * width) / self.total;
        let empty = width.saturating_sub(filled);

        let rate = if elapsed > 0.05 && self.current > 0 {
            self.current as f64 / elapsed
        } else {
            0.0
        };
        let eta_str = if rate > 0.0 && self.current < self.total {
            let rem = ((self.total - self.current) as f64 / rate).ceil() as u64;
            format_secs(rem)
        } else if self.current >= self.total {
            "00:00".to_string()
        } else {
            "--:--".to_string()
        };
        let elapsed_str = format_secs(elapsed as u64);

        let line = format!(
            "  {:<10} [{}{}] {:>3}% ({}/{}) | {:.1}/s | elapsed {} | ETA ~{}",
            self.label,
            "█".repeat(filled),
            "░".repeat(empty),
            pct,
            self.current,
            self.total,
            rate,
            elapsed_str,
            eta_str
        );

        if self.is_tty {
            print!("\r{line}\x1b[K");
            let _ = std::io::stdout().flush();
        } else {
            println!("{line}");
        }
    }
}

fn format_secs(secs: u64) -> String {
    let mins = secs / 60;
    let rem = secs % 60;
    format!("{mins:02}:{rem:02}")
}
