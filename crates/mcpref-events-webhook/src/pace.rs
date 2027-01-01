//! Limits how often something may happen in a minute.

use std::collections::BTreeMap;
use std::time::Duration;

use tokio::time::Instant;

const MINUTE: Duration = Duration::from_secs(60);

/// What happened in the last minute.
#[derive(Default)]
pub struct Pace(BTreeMap<String, (Instant, usize)>);

impl Pace {
    /// Counts one more for each of these, unless one of them has had its number in this minute.
    pub fn take(&mut self, all: &[(String, usize)]) -> Result<(), usize> {
        self.0.retain(|_, (since, _)| since.elapsed() < MINUTE);
        let had = |key: &String| self.0.get(key).map_or(0, |(_, count)| *count);
        if let Some((_, most)) = all.iter().find(|(key, most)| had(key) >= *most) {
            return Err(*most);
        }
        for (key, _) in all {
            let (_, count) = self
                .0
                .entry(key.clone())
                .or_insert_with(|| (Instant::now(), 0));
            *count = count.saturating_add(1);
        }
        Ok(())
    }
}
