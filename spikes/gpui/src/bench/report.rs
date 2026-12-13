//! GPUI's frame trace summarised as draw-cost percentiles.

use std::time::Duration;

use gpui_kit::profiler::FrameEvent;

pub struct Report {
    frames: usize,
    fps: f64,
    p50: f64,
    p95: f64,
    p99: f64,
    max: f64,
}

impl Report {
    pub fn from_events(events: &[FrameEvent], elapsed: Duration) -> Self {
        let mut draws: Vec<f64> = events
            .iter()
            .filter_map(|event| match event {
                FrameEvent::Draw(timing) => Some(timing.draw_duration().as_secs_f64() * 1000.0),
                FrameEvent::Present(_) => None,
            })
            .collect();
        draws.sort_by(f64::total_cmp);
        let at = |q: f64| {
            draws
                .get(((draws.len() as f64 - 1.0) * q).round() as usize)
                .copied()
                .unwrap_or(0.0)
        };
        let presented = events
            .iter()
            .filter(|e| matches!(e, FrameEvent::Present(_)))
            .count();
        Self {
            frames: draws.len(),
            fps: presented as f64 / elapsed.as_secs_f64(),
            p50: at(0.50),
            p95: at(0.95),
            p99: at(0.99),
            max: draws.last().copied().unwrap_or(0.0),
        }
    }
}

impl std::fmt::Display for Report {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "frames={} presented_fps={:.1} draw_ms_p50={:.2} p95={:.2} p99={:.2} max={:.2}",
            self.frames, self.fps, self.p50, self.p95, self.p99, self.max
        )
    }
}

/// Resident memory of this process, from `/proc` (Linux only; 0 elsewhere).
pub fn rss_mb() -> f64 {
    std::fs::read_to_string("/proc/self/status")
        .ok()
        .and_then(|status| {
            status
                .lines()
                .find_map(|line| line.strip_prefix("VmRSS:"))
                .and_then(|value| {
                    value
                        .trim()
                        .trim_end_matches("kB")
                        .trim()
                        .parse::<f64>()
                        .ok()
                })
        })
        .map_or(0.0, |kb| kb / 1024.0)
}
