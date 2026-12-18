use crate::stats::StatsStore;

#[derive(Clone, Debug)]
pub struct ProcessedResults {
    pub track_bonuses: Vec<String>,
    pub stats: StatsStore,
}

#[derive(Clone, Debug, Default)]
pub enum ResultsJob {
    #[default]
    Idle,
    Queued,
    Requested,
    Processed(Box<ProcessedResults>),
    Taken,
}

impl ResultsJob {
    pub fn queue(&mut self) {
        if matches!(self, ResultsJob::Idle) {
            *self = ResultsJob::Queued;
        }
    }

    pub fn pass(&mut self, stats: &StatsStore) -> bool {
        match self {
            ResultsJob::Queued => {
                *self = ResultsJob::Requested;
                false
            }
            ResultsJob::Requested => {
                let processed = ProcessedResults { track_bonuses: stats.track_bonuses(), stats: stats.clone() };
                *self = ResultsJob::Processed(Box::new(processed));
                true
            }
            ResultsJob::Idle | ResultsJob::Processed(_) | ResultsJob::Taken => false,
        }
    }

    pub fn pending(&self) -> bool {
        matches!(self, ResultsJob::Queued | ResultsJob::Requested)
    }

    pub fn done(&self) -> bool {
        matches!(self, ResultsJob::Processed(_) | ResultsJob::Taken)
    }

    pub fn processed(&self) -> Option<&ProcessedResults> {
        match self {
            ResultsJob::Processed(p) => Some(p),
            _ => None,
        }
    }

    pub fn take_processed(&mut self) -> Option<ProcessedResults> {
        match std::mem::replace(self, ResultsJob::Taken) {
            ResultsJob::Processed(p) => Some(*p),
            other => {
                *self = other;
                None
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ssx_lua::game::objectives::fnv1;

    #[test]
    fn the_second_pass_after_the_results_processes_them() {
        let mut job = ResultsJob::default();
        let mut stats = StatsStore::default();
        assert!(!job.pass(&stats) && !job.pending(), "no results, nothing to do");
        job.queue();
        assert!(job.pending() && !job.done());
        assert!(!job.pass(&stats), "F + 1: the request sent");
        assert!(job.pending());
        stats.award("TrackBonus_12", 0);
        assert!(job.pass(&stats), "F + 2: the request completed");
        assert!(job.done() && !job.pending());
        stats.award("TrackBonus_1", 0);
        assert!(!job.pass(&stats), "processed once");
        assert_eq!(job.processed().map(|p| p.track_bonuses.clone()), Some(vec!["TrackBonus_12".to_string()]));
        let p = job.take_processed().expect("processed");
        assert_eq!(p.track_bonuses, ["TrackBonus_12"]);
        assert!(p.stats.awarded(fnv1(b"TrackBonus_12"), 0));
        assert!(!p.stats.awarded(fnv1(b"TrackBonus_1"), 0), "what the pass read, not what came after");
        assert!(job.take_processed().is_none() && job.done());
        job.queue();
        assert!(!job.pending(), "a run's results are processed once");
    }
}
