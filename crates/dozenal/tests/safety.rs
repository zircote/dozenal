//! Runs the safety tests on every tool that the program offers: this project's own, and the template's.

#[cfg(test)]
mod safety {
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn every_tool_is_safe() {
        let registry = dozenal::app().registry();
        let report = mcpref_testkit::check(&registry).await;
        assert_eq!(report.faults, Vec::<String>::new());
        assert_eq!(report.tested, registry.len());
    }
}
