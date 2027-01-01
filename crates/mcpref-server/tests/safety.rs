//! Runs the safety tests on every tool that is built in.

#[cfg(test)]
mod safety {
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn every_tool_is_safe() {
        let app = mcpref_server::App::new("com.example", "mcpref", "A sample", "1.0.0");
        let registry = app.registry();
        let report = mcpref_testkit::check(&registry).await;
        assert_eq!(report.faults, Vec::<String>::new());
        assert_eq!(report.tested, registry.len());
    }
}
