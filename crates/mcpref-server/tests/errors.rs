//! Each problem that stops the program has a section on the errors page, and each section a problem.

#[cfg(test)]
mod errors {
    use std::collections::BTreeSet;
    use std::io;

    use mcpref_core::LogError;
    use mcpref_server::{App, NetworkFault, Problem, StartError};

    const PAGE: &str = include_str!("../../../docs/reference/errors.md");

    fn every_problem() -> Vec<Problem> {
        let source = || io::Error::other("no");
        let errors: Vec<StartError> = vec![
            StartError::usage(&usage_error()),
            StartError::SameFile { path: "x".into() },
            StartError::OnOutput { path: "x".into() },
            StartError::File {
                path: "x".into(),
                source: source(),
            },
            StartError::NoAuditFile,
            network(NetworkFault::NoAuthorization),
            network(NetworkFault::NoHttps),
            network(NetworkFault::Address),
            StartError::NoTransport,
            identity_error(),
            StartError::connection(source()),
            StartError::fault(source()),
            StartError::parts(source()),
            log_error().into(),
            StartError::Runtime { source: source() },
        ];
        errors.iter().map(Problem::from).collect()
    }

    fn network(kind: NetworkFault) -> StartError {
        let source = Box::new(io::Error::other("no"));
        StartError::Network { kind, source }
    }

    fn identity_error() -> StartError {
        let app = App::new("not a domain", "mcpref", "A sample", "1.0.0");
        let matches = app.command().try_get_matches_from(["x"]);
        app.run(&matches.unwrap_or_default()).unwrap_err()
    }

    fn usage_error() -> clap::Error {
        let app = App::new("com.example", "mcpref", "A sample", "1.0.0");
        let wrong = app.command().try_get_matches_from(["x", "--wrong"]);
        wrong.unwrap_err()
    }

    /// Starting a log also replaces the panic hook, and then a test that fails would not say why.
    fn log_error() -> LogError {
        let hook = std::panic::take_hook();
        let error = second_log();
        std::panic::set_hook(hook);
        error
    }

    fn second_log() -> LogError {
        let start = || {
            let level = tracing::level_filters::LevelFilter::OFF;
            mcpref_core::log::start(level, io::sink(), jiff::Timestamp::now)
        };
        let _ = start();
        start().unwrap_err()
    }

    #[test]
    fn the_page_and_the_program_name_the_same_problems() {
        let problems = every_problem();
        let known: BTreeSet<&str> = problems
            .iter()
            .filter_map(|problem| problem.kind.split_once('#'))
            .map(|x| x.1)
            .collect();
        let shown: BTreeSet<&str> = PAGE
            .lines()
            .filter_map(|line| line.strip_prefix("## "))
            .collect();
        assert_eq!(known, shown);
        for problem in problems {
            let slug = problem.kind.split_once('#').unwrap().1;
            let mut sections = PAGE.split("\n## ");
            let section = sections
                .find(|section| section.lines().next() == Some(slug))
                .unwrap();
            let fix = problem.suggested_fix.description;
            let row = format!("| {} | {} | {fix} |", problem.status, problem.exit_code);
            assert!(section.contains(problem.title), "{slug}");
            assert!(section.contains(&row), "{slug}: {row}");
            let text = problem.to_string();
            assert!(
                text.starts_with("Error: ") && text.contains("\n  Fix: "),
                "{text}"
            );
        }
    }

    #[test]
    fn no_option_reads_an_environment_variable() {
        let command = App::new("com.example", "mcpref", "A sample", "1.0.0").command();
        let options = command
            .get_subcommands()
            .flat_map(clap::Command::get_arguments);
        let mut read: BTreeSet<&str> = options
            .filter(|option| option.get_env().is_some())
            .map(|option| option.get_id().as_str())
            .collect();
        assert_eq!(read.pop_first(), None);
    }
}
