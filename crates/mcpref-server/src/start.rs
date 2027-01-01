//! Starts the server and stops it cleanly.

use std::fs::{File, OpenOptions};
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::time::Duration;

use clap::{ArgMatches, FromArgMatches};
use jiff::Timestamp;
use mcpref_core::log::{self, Event, Outcome};
use mcpref_core::{Identity, Server, ServerBuilder};
use tokio::runtime::Builder;
use tokio_util::sync::CancellationToken;
use tracing::level_filters::LevelFilter;

use crate::cli::LogOptions;
use crate::features::TRANSPORTS;
use crate::place::{Place, is_between_messages};
use crate::{App, BadFile, StartError, Transport};

/// How long calls that are still running may take to stop.
const LAST_MOMENT: Duration = Duration::from_secs(1);

/// Runs the server until the client leaves or the system asks it to stop.
pub(crate) fn run(app: &App, matches: &ArgMatches) -> Result<(), StartError> {
    let (name, matches) = matches.subcommand().ok_or(StartError::NoTransport)?;
    let mut transports = TRANSPORTS.iter();
    let transport = transports
        .find(|known| known.name() == name)
        .ok_or(StartError::NoTransport)?;
    let options = LogOptions::from_arg_matches(matches).map_err(StartError::parts)?;
    let file = options.log_file.as_deref();
    let writes = options.log_level != LevelFilter::OFF;
    if writes
        && transport.owns_output()
        && is_between_messages(file.map_or(Place::Error, Place::Path))
    {
        let path = file.unwrap_or_else(|| Path::new("/dev/stderr")).to_owned();
        return Err(StartError::OnOutput { path });
    }
    match &options.log_file {
        Some(path) => log::start(
            options.log_level,
            append(path, OpenOptions::new())?,
            Timestamp::now,
        )?,
        None => log::start(options.log_level, io::stderr(), Timestamp::now)?,
    }
    // Also when the program ends with a panic.
    let _last_lines = LastLines;
    let result = serve(app, matches, *transport);
    let stopped = Event::new("server_stopped");
    match &result {
        Ok(()) => stopped.info(),
        Err(_) => stopped.outcome(Outcome::Error).error(),
    }
    result
}

/// Writes what is left of the log when it is dropped.
struct LastLines;

impl Drop for LastLines {
    fn drop(&mut self) {
        log::finish();
    }
}

fn serve(app: &App, matches: &ArgMatches, transport: &dyn Transport) -> Result<(), StartError> {
    let server = server(app, matches, transport)?;
    let runtime = Builder::new_multi_thread()
        .enable_all()
        .build()
        .map_err(|source| StartError::Runtime { source })?;
    let result = runtime.block_on(async {
        let stop = CancellationToken::new();
        // From here on a signal is heard, so it cannot be lost before the task below runs.
        let signal = signal().map_err(|source| StartError::Runtime { source })?;
        tokio::spawn({
            let stop = stop.clone();
            async move {
                signal.await;
                stop.cancel();
            }
        });
        Event::new("server_started").method(transport.name()).info();
        transport.serve(matches, server, stop).await
    });
    // Standard input cannot be interrupted, so do not wait for it for ever.
    runtime.shutdown_timeout(LAST_MOMENT);
    result
}

fn server(
    app: &App,
    matches: &ArgMatches,
    transport: &dyn Transport,
) -> Result<Server, StartError> {
    let identity = Identity::new(
        app.namespace(),
        app.name(),
        app.version(),
        app.description(),
    )
    .map_err(StartError::parts)?;
    let mut builder = ServerBuilder::new(identity);
    let mut bad: Option<(PathBuf, Vec<BadFile>)> = None;
    let mut other = None;
    // only: content-oci
    let mut mounted: Vec<BadFile> = Vec::new();
    // end: content-oci
    for part in app.features() {
        let added = part
            .check(matches, transport)
            .and_then(|()| part.add(app, matches, builder.clone()));
        match added {
            Ok(next) => builder = next,
            // Go on, so that one start names the bad files of every feature.
            Err(StartError::Content { folder, files }) => {
                bad.get_or_insert((folder, Vec::new())).1.extend(files);
            },
            // only: content-oci
            Err(StartError::MountContent { files }) => mounted.extend(files),
            // end: content-oci
            Err(error) => {
                other.get_or_insert(error);
            },
        }
    }
    // only: content-oci
    // The bad files of the mounts go with those of the folder, so that one start names them all.
    match &mut bad {
        Some((_, files)) => files.append(&mut mounted),
        None if !mounted.is_empty() => return Err(StartError::MountContent { files: mounted }),
        None => {},
    }
    // end: content-oci
    if let Some((folder, files)) = bad {
        return Err(StartError::Content { folder, files });
    }
    if let Some(error) = other {
        return Err(error);
    }
    builder.build().map_err(StartError::parts)
}

/// Opens a file to add whole lines to it. `options` says how to make it if it is new.
pub fn append(path: &Path, mut options: OpenOptions) -> Result<File, StartError> {
    options.create(true).append(true);
    // Reading is only for the check of the last line, so a file that allows only writing will do. A pipe is never
    // opened for reading: the server would then be a reader itself, and not hear that the real one is gone.
    let is_other = path.metadata().is_ok_and(|about| !about.is_file());
    let readable = options.clone().read(!is_other).open(path);
    readable
        .or_else(|_| options.open(path))
        .and_then(|mut file| end_last_line(&mut file).map(|()| file))
        .map_err(|source| StartError::File {
            path: path.to_owned(),
            source,
        })
}

/// Ends a line that an earlier run left unfinished, for example because the computer lost power.
/// Otherwise the first new line would join it, and neither could be read.
fn end_last_line(file: &mut File) -> io::Result<()> {
    let about = file.metadata()?;
    if !about.is_file() || about.len() == 0 {
        return Ok(());
    }
    let mut last = [0];
    let read = file
        .seek(SeekFrom::End(-1))
        .and_then(|_| file.read_exact(&mut last));
    if read.is_ok() && last == *b"\n" {
        return Ok(());
    }
    file.write_all(b"\n")
}

/// Starts to listen for the signals that ask the program to stop, and gives a wait for the first one.
/// In a container this program is process 1, which the system does not stop unless it listens.
#[cfg(unix)]
fn signal() -> io::Result<impl Future<Output = ()> + Send> {
    use tokio::signal::unix::{SignalKind, signal};
    let mut terminate = signal(SignalKind::terminate())?;
    let mut interrupt = signal(SignalKind::interrupt())?;
    Ok(async move {
        tokio::select! {
            _ = terminate.recv() => {}
            _ = interrupt.recv() => {}
        }
    })
}

/// Starts to listen for Ctrl-C, and gives a wait for it.
#[cfg(windows)]
fn signal() -> io::Result<impl Future<Output = ()> + Send> {
    let mut interrupt = tokio::signal::windows::ctrl_c()?;
    Ok(async move {
        interrupt.recv().await;
    })
}

#[cfg(all(test, unix))]
mod tests {
    use std::process::Command;

    use super::*;

    #[test]
    fn a_pipe_whose_reader_is_gone_takes_no_more_records() {
        let name = format!("mcpref-pipe-{}", std::process::id());
        let path = std::env::temp_dir().join(name);
        let made = Command::new("mkfifo").arg(&path).status().unwrap();
        assert!(made.success());
        let reader = std::thread::spawn({
            let path = path.clone();
            move || File::open(path)
        });
        let mut file = append(&path, OpenOptions::new()).unwrap();
        let reader = reader.join().unwrap().unwrap();
        file.write_all(b"one\n").unwrap();
        drop(reader);
        let refused = file.write_all(b"two\n");
        std::fs::remove_file(&path).unwrap();
        assert_eq!(refused.unwrap_err().kind(), io::ErrorKind::BrokenPipe);
    }
}
