//! The sample tools.

#[cfg(test)]
mod notes {
    use std::io;

    use jiff::Timestamp;
    use mcpref_core::audit::{AuditLog, Sink};
    use mcpref_core::{CallContext, Caller, ToolProvider};
    use mcpref_tools::{Limits, Registry};
    use rmcp::model::{CallToolRequestParams, CallToolResponse, CallToolResult};
    use serde_json::{Value, json};

    struct NoRecords;

    impl Sink for NoRecords {
        fn append(&mut self, _: &[u8]) -> io::Result<()> {
            Ok(())
        }
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn every_tool_is_safe() {
        let mut registry = mcpref_tools::Registry::new();
        mcpref_example::register(&mut registry);
        let report = mcpref_testkit::check(&registry).await;
        assert_eq!(report.faults, Vec::<String>::new());
        assert_eq!(report.tested, 2);
    }

    async fn call(
        tools: &impl ToolProvider,
        name: &'static str,
        arguments: Value,
    ) -> CallToolResult {
        let mut request = CallToolRequestParams::new(name);
        request.arguments = arguments.as_object().cloned();
        let context = CallContext::detached(1, Caller::claimed("tester"));
        let CallToolResponse::Complete(result) = tools.call(request, context).await.unwrap() else {
            unreachable!()
        };
        result
    }

    #[tokio::test]
    async fn a_page_of_the_longest_notes_can_be_read() {
        let mut registry = Registry::new();
        mcpref_example::register(&mut registry);
        let audit = AuditLog::new(NoRecords, Timestamp::now);
        let tools = registry.offer(Limits::default(), Some(audit)).unwrap();
        // In JSON, each quote takes two characters.
        let longest = json!({"text": "\"".repeat(500)});
        for _ in 0..40 {
            let saved = call(&tools, "mcpref_save_note", longest.clone()).await;
            assert_ne!(saved.is_error, Some(true), "{saved:?}");
        }
        let mut arguments = json!({});
        for count in [20, 20, 1] {
            let page = call(&tools, "mcpref_list_notes", arguments).await;
            let page = page.structured_content.unwrap_or_default();
            assert_eq!(page["notes"].as_array().map(Vec::len), Some(count));
            arguments = json!({"cursor": page["next"]});
        }
        for (text, refused) in [("a".repeat(1_000), false), ("a".repeat(1_001), true)] {
            let saved = call(&tools, "mcpref_save_note", json!({"text": text})).await;
            assert_eq!(saved.is_error == Some(true), refused);
        }
    }
}
