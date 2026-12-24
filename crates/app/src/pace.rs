//! Velocidade e tempo restante, medidos pelo avanço do que foi baixado.

use std::collections::{HashMap, VecDeque};
use std::time::{Duration, Instant};

use fetchrush_engine::Span;
use fetchrush_engine::domain::state::{Download, Status};

/// Média dos últimos segundos. Menos que isso, o número treme; mais, demora a mostrar uma queda.
const WINDOW: Duration = Duration::from_secs(3);
/// Antes disto a conta não diz nada.
const MINIMUM: Duration = Duration::from_millis(500);

/// Bytes por segundo de um download que está andando.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Pace {
    pub speed: u64,
    pub remaining: Option<Duration>,
    /// De cada trecho, pelo início dele, que não muda quando ele é dividido.
    pub segments: HashMap<u64, u64>,
}

struct Sample {
    when: Instant,
    downloaded: u64,
    segments: Vec<Span>,
}

#[derive(Default)]
pub struct Meter {
    samples: HashMap<u64, VecDeque<Sample>>,
}

impl Meter {
    pub fn measure(&mut self, downloads: &[Download], now: Instant) -> HashMap<u64, Pace> {
        let running = || downloads.iter().filter(|download| download.status == Status::Downloading);
        let ids: Vec<u64> = running().map(|download| download.id).collect();
        self.samples.retain(|id, _| ids.contains(id));
        running().filter_map(|download| Some((download.id, self.measure_one(download, now)?))).collect()
    }

    fn measure_one(&mut self, download: &Download, now: Instant) -> Option<Pace> {
        let samples = self.samples.entry(download.id).or_default();
        // Voltou atrás: o download recomeçou, e o que veio antes não conta.
        if samples.back().is_some_and(|last| last.downloaded > download.downloaded) {
            samples.clear();
        }
        samples.push_back(Sample { when: now, downloaded: download.downloaded, segments: download.segments.clone() });
        while samples.get(1).is_some_and(|second| now - second.when >= WINDOW) {
            samples.pop_front();
        }
        let oldest = samples.front().filter(|oldest| now - oldest.when >= MINIMUM)?;
        let seconds = (now - oldest.when).as_secs_f64();
        let per_second = |bytes: u64| (bytes as f64 / seconds) as u64;
        let speed = per_second(download.downloaded - oldest.downloaded);
        let missing = download.total.map(|total| total.saturating_sub(download.downloaded));
        let remaining = missing.filter(|_| speed > 0).map(|missing| Duration::from_secs(missing.div_ceil(speed)));
        let of_segment = |span: &Span| {
            let before = oldest.segments.iter().find(|before| before.start == span.start);
            let position = before.map_or(span.start, |before| before.position);
            (span.start, per_second(span.position.saturating_sub(position)))
        };
        Some(Pace { speed, remaining, segments: download.segments.iter().map(of_segment).collect() })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::samples::download;

    fn running(downloaded: u64, segments: &[(u64, u64, u64)]) -> Download {
        let spans = segments.iter().map(|&(start, position, end)| Span { start, position, end });
        Download {
            total: Some(1000),
            downloaded,
            segments: spans.collect(),
            ..download(1, "a.iso", Status::Downloading)
        }
    }

    #[test]
    fn measures_the_download_and_each_segment_and_predicts_the_end() {
        let mut meter = Meter::default();
        let began = Instant::now();
        assert!(meter.measure(&[running(100, &[(0, 100, 1000)])], began).is_empty());

        // O trecho foi dividido no 600, e o novo já recebeu 50.
        let after = running(350, &[(0, 300, 600), (600, 650, 1000)]);
        let pace = &meter.measure(&[after], began + Duration::from_secs(1))[&1];
        assert_eq!(pace.speed, 250);
        assert_eq!(pace.remaining, Some(Duration::from_secs(3)));
        assert_eq!(pace.segments, HashMap::from([(0, 200), (600, 50)]));
    }

    #[test]
    fn restart_resets_the_count_and_a_stall_becomes_zero_without_estimate() {
        let mut meter = Meter::default();
        let began = Instant::now();
        let at = |seconds| began + Duration::from_secs(seconds);
        meter.measure(&[running(900, &[])], began);
        assert!(meter.measure(&[running(10, &[])], at(1)).is_empty(), "o recomeço não é velocidade negativa");
        let idle = meter.measure(&[running(10, &[])], at(2));
        assert_eq!((idle[&1].speed, idle[&1].remaining), (0, None));
        assert!(meter.measure(&[], at(3)).is_empty());
    }
}
