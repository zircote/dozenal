//! The log: what it holds, and what never gets into it.

#[cfg(test)]
mod log {
    use std::io::{Error, Result, Write};
    use std::sync::{Arc, Mutex};
    use std::time::Duration;

    use jiff::Timestamp;
    use mcpref_core::LogError;
    use mcpref_core::log::{Event, Outcome, finish, start, subscriber};
    use serde_json::{Value, json};
    use tracing::level_filters::LevelFilter;

    #[derive(Clone, Default)]
    struct Out(Arc<Mutex<Vec<u8>>>);

    impl Write for Out {
        fn write(&mut self, bytes: &[u8]) -> Result<usize> {
            self.0.lock().unwrap().write(bytes)
        }

        fn flush(&mut self) -> Result<()> {
            Ok(())
        }
    }

    impl Out {
        fn text(&self) -> String {
            String::from_utf8(self.0.lock().unwrap().clone()).unwrap()
        }

        fn lines(&self) -> Vec<Value> {
            self.text()
                .lines()
                .map(|line| serde_json::from_str(line).unwrap())
                .collect()
        }
    }

    fn logged(level: LevelFilter, work: impl FnOnce()) -> Out {
        let out = Out::default();
        let receiver = subscriber(level, out.clone(), || Timestamp::UNIX_EPOCH);
        tracing::subscriber::with_default(receiver, work);
        out
    }

    #[test]
    fn an_event_is_one_json_object_with_only_the_fields_it_was_given() {
        let out = logged(LevelFilter::INFO, || {
            Event::new("tool_finished")
                .request(4)
                .method("tools/call")
                .subject("add")
                .outcome(Outcome::TimedOut)
                .took(Duration::from_millis(12))
                .count(2)
                .warn();
            Event::new("started").info();
        });
        assert_eq!(
            out.lines(),
            [
                json!({"at": "1970-01-01T00:00:00Z", "level": "warn", "event": "tool_finished",
                    "request": 4, "method": "tools/call", "subject": "add", "outcome": "timed_out",
                    "duration_ms": 12, "count": 2}),
                json!({"at": "1970-01-01T00:00:00Z", "level": "info", "event": "started"}),
            ]
        );
    }

    #[test]
    fn the_level_decides_what_is_written() {
        let out = logged(LevelFilter::WARN, || {
            Event::new("a").error();
            Event::new("b").warn();
            Event::new("c").info();
            Event::new("d").debug();
        });
        assert_eq!(out.lines().len(), 2);
    }

    #[test]
    fn free_text_and_events_from_libraries_are_dropped_at_every_level() {
        let out = logged(LevelFilter::TRACE, || {
            tracing::error!(secret = "planted-9f3c", "planted-9f3c");
            tracing::error!(target: "rmcp::service", "planted-9f3c");
            tracing::error!(target: "mcpref::event", secret = ?"planted-9f3c", "planted-9f3c");
        });
        assert!(!out.text().contains("planted-9f3c"), "{}", out.text());
    }

    #[test]
    fn a_log_that_cannot_be_written_is_ignored() {
        struct Full;
        impl Write for Full {
            fn write(&mut self, _: &[u8]) -> Result<usize> {
                Err(Error::other("the disk is full"))
            }

            fn flush(&mut self) -> Result<()> {
                Ok(())
            }
        }
        let receiver = subscriber(LevelFilter::INFO, Full, Timestamp::now);
        tracing::subscriber::with_default(receiver, || Event::new("a").info());
    }

    /// One test, because both parts change the whole program.
    #[test]
    fn a_panic_is_logged_without_its_message_and_logging_starts_once() {
        let out = Out::default();
        start(LevelFilter::INFO, out.clone(), Timestamp::now).unwrap();
        assert_eq!(
            start(LevelFilter::INFO, Out::default(), Timestamp::now),
            Err(LogError::AlreadyStarted)
        );
        let ended = std::thread::spawn(|| "x".parse::<u8>().expect("planted-9f3c")).join();
        assert!(ended.is_err());
        finish();
        let line = out
            .lines()
            .into_iter()
            .find(|line| line["event"] == "panic")
            .unwrap();
        assert_eq!(line["file"], "log.rs");
        assert!(line["line"].is_u64());
        assert!(!out.text().contains("planted-9f3c"));
    }

    /// Fails once, after half of the line.
    struct FullOnce(Out, bool);

    impl Write for FullOnce {
        fn write(&mut self, bytes: &[u8]) -> Result<usize> {
            if self.1 {
                return self.0.write(bytes);
            }
            self.1 = true;
            self.0.write(&bytes[..bytes.len() / 2])?;
            Err(Error::other("the disk is full"))
        }

        fn flush(&mut self) -> Result<()> {
            Ok(())
        }
    }

    #[test]
    fn half_a_line_does_not_spoil_the_next_one() {
        let out = Out::default();
        let disk = FullOnce(out.clone(), false);
        let receiver = subscriber(LevelFilter::INFO, disk, || Timestamp::UNIX_EPOCH);
        tracing::subscriber::with_default(receiver, || {
            Event::new("lost").info();
            Event::new("kept").info();
        });
        let text = out.text();
        let last: Value = serde_json::from_str(text.lines().last().unwrap()).unwrap();
        assert_eq!(last["event"], "kept");
        assert_eq!(text.lines().count(), 2);
    }
}
