//! Runs the safety tests on every tool that `dozenal` offers.

#[cfg(test)]
mod safety {
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn every_tool_is_safe() {
        let registry = dozenal::app().registry();
        let report = mcpref_testkit::check(&registry).await;
        assert!(report.tested > 0);
        assert_eq!(report.faults, Vec::<String>::new());
        assert_eq!(report.tested, registry.len());
    }
}
