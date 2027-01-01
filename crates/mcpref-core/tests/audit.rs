//! The audit log, with a place to write that can fail.

#[cfg(test)]
mod audit {
    use std::fs::File;
    use std::io::{Error, Result};
    use std::sync::{Arc, Mutex};

    use jiff::Timestamp;
    use mcpref_core::Caller;
    use mcpref_core::audit::{AuditLog, Sink};
    use mcpref_core::log::Outcome;
    use serde_json::Value;

    /// Keeps what was written, and fails while `full` is true, after half of the line.
    #[derive(Clone, Default)]
    struct Disk(Arc<Mutex<(Vec<u8>, bool)>>);

    impl Sink for Disk {
        fn append(&mut self, line: &[u8]) -> Result<()> {
            let mut disk = self.0.lock().unwrap();
            if disk.1 {
                disk.0.extend_from_slice(&line[..line.len() / 2]);
                return Err(Error::other("the disk is full"));
            }
            disk.0.extend_from_slice(line);
            drop(disk);
            Ok(())
        }
    }

    /// Fails once after the whole line was written.
    struct Sync(Disk, bool);

    impl Sink for Sync {
        fn append(&mut self, line: &[u8]) -> Result<()> {
            self.0.append(line)?;
            if !std::mem::take(&mut self.1) {
                return Ok(());
            }
            Err(Error::other("the disk cannot keep it"))
        }
    }

    impl Disk {
        fn fill(&self, full: bool) {
            self.0.lock().unwrap().1 = full;
        }

        /// The whole records, without the halves that a failed write left.
        fn records(&self) -> Vec<Value> {
            let text = String::from_utf8(self.0.lock().unwrap().0.clone()).unwrap();
            text.lines()
                .filter_map(|line| serde_json::from_str(line).ok())
                .collect()
        }
    }

    fn log() -> (Disk, AuditLog) {
        let disk = Disk::default();
        (disk.clone(), AuditLog::new(disk, || Timestamp::UNIX_EPOCH))
    }

    #[test]
    fn a_change_has_a_record_before_and_after() {
        let (disk, log) = log();
        let change = log
            .begin(7, &Caller::verified("ana"), "delete_note", "note 3")
            .unwrap();
        let started = disk.records();
        assert_eq!(started.len(), 1);
        assert_eq!(started[0]["at"], "1970-01-01T00:00:00Z");
        assert_eq!(started[0]["request"], 7);
        assert_eq!(started[0]["client"], "ana");
        assert_eq!(started[0]["client_verified"], true);
        assert_eq!(started[0]["action"], "delete_note");
        assert_eq!(started[0]["target"], "note 3");
        change.finish(Outcome::Ok);
        let ended = &disk.records()[1];
        assert_eq!(ended["record"], "ended");
        assert_eq!(ended["request"], 7);
        assert_eq!(ended["outcome"], "ok");
        assert_eq!(ended["run"], started[0]["run"]);
    }

    #[test]
    fn a_change_that_is_dropped_is_recorded_as_aborted() {
        let (disk, log) = log();
        drop(log.begin(1, &Caller::claimed("x"), "a", "b").unwrap());
        assert_eq!(disk.records()[1]["outcome"], "aborted");
        let mut change = log.begin(2, &Caller::claimed("x"), "a", "b").unwrap();
        change.if_dropped(Outcome::Refused);
        drop(change);
        assert_eq!(disk.records()[3]["outcome"], "refused");
        assert_eq!(disk.records().len(), 4);
    }

    #[test]
    fn a_change_is_refused_when_its_first_record_fails() {
        let (disk, log) = log();
        disk.fill(true);
        let Err(error) = log.begin(1, &Caller::claimed("x"), "a", "b") else {
            unreachable!("the change was allowed")
        };
        assert!(error.to_string().contains("nothing was changed"));
        disk.fill(false);
        log.begin(2, &Caller::claimed("x"), "a", "b")
            .unwrap()
            .finish(Outcome::Ok);
        let seen = disk.records();
        assert_eq!(seen.len(), 3);
        assert_eq!(
            (&seen[0]["request"], &seen[0]["outcome"]),
            (&1.into(), &"refused".into())
        );
    }

    #[test]
    fn a_change_refused_after_its_record_was_written_does_not_look_like_one_that_was_made() {
        let disk = Disk::default();
        let log = AuditLog::new(Sync(disk.clone(), true), || Timestamp::UNIX_EPOCH);
        assert!(log.begin(1, &Caller::claimed("x"), "a", "b").is_err());
        let next = log.begin(2, &Caller::claimed("x"), "a", "b");
        next.unwrap().finish(Outcome::Ok);
        let seen = disk.records();
        assert_eq!(
            (&seen[0]["request"], &seen[0]["record"]),
            (&1.into(), &"started".into())
        );
        assert_eq!(
            (&seen[1]["request"], &seen[1]["outcome"]),
            (&1.into(), &"refused".into())
        );
        assert_eq!(seen.len(), 4);
    }

    /// A platform can collect the records from a device or a pipe, which cannot be told to keep them.
    #[cfg(unix)]
    #[test]
    fn a_device_takes_records_too() {
        let mut device = File::options().append(true).open("/dev/null").unwrap();
        device.append(b"one\n").unwrap();
    }

    #[test]
    fn a_failed_second_record_stops_changes_until_it_is_written() {
        let (disk, log) = log();
        let change = log.begin(1, &Caller::claimed("x"), "a", "b").unwrap();
        disk.fill(true);
        change.finish(Outcome::Error);
        assert!(log.begin(2, &Caller::claimed("x"), "a", "b").is_err());
        disk.fill(false);
        log.begin(3, &Caller::claimed("x"), "a", "b")
            .unwrap()
            .finish(Outcome::Ok);
        let seen: Vec<_> = disk
            .records()
            .iter()
            .map(|line| (line["request"].as_u64().unwrap(), line["record"].clone()))
            .collect();
        assert_eq!(
            seen,
            [
                (1, "started".into()),
                (1, "ended".into()),
                (3, "started".into()),
                (3, "ended".into())
            ]
        );
    }

    #[test]
    fn a_line_break_in_a_target_cannot_forge_a_record() {
        let (disk, log) = log();
        let target = "b\n{\"record\":\"ended\"}";
        log.begin(1, &Caller::claimed("x"), "a", target)
            .unwrap()
            .finish(Outcome::Ok);
        assert_eq!(disk.records().len(), 2);
        assert_eq!(disk.records()[0]["target"], target);
    }

    #[test]
    fn records_go_to_a_file() {
        let path = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join("audit.jsonl");
        let file = std::fs::File::create(&path).unwrap();
        AuditLog::new(file, Timestamp::now)
            .begin(1, &Caller::claimed("x"), "a", "b")
            .unwrap()
            .finish(Outcome::Ok);
        assert_eq!(std::fs::read_to_string(path).unwrap().lines().count(), 2);
    }
}
