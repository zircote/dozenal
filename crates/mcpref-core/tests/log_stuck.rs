//! A log that nobody reads. It has a program of its own, because logging starts once.

#[cfg(test)]
mod log_stuck {
    use std::io::{Result, Write};
    use std::sync::mpsc::channel;
    use std::thread::{park, spawn};
    use std::time::Duration;

    use jiff::Timestamp;
    use mcpref_core::log::{Event, finish, start};
    use tracing::level_filters::LevelFilter;

    /// Like a full pipe: it takes a line and never comes back.
    struct Stuck;

    impl Write for Stuck {
        fn write(&mut self, _: &[u8]) -> Result<usize> {
            loop {
                park();
            }
        }

        fn flush(&mut self) -> Result<()> {
            Ok(())
        }
    }

    #[test]
    fn a_log_that_nobody_reads_does_not_hold_up_the_server() {
        start(LevelFilter::INFO, Stuck, Timestamp::now).unwrap();
        let (done, wait) = channel();
        spawn(move || {
            for _ in 0..5000 {
                Event::new("request_finished").info();
            }
            finish();
            done.send(())
        });
        let ended = wait.recv_timeout(Duration::from_secs(20));
        ended.expect("the log holds up the program");
    }
}
