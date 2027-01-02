//! Runs the safety tests on a tool registered with `mcpref-server`.

#[cfg(test)]
mod safety {
    use mcpref_core::CallContext;
    use mcpref_tools::{ReadTool, Registry, Text, ToolError};
    use schemars::JsonSchema;
    use serde::{Deserialize, Serialize};

    struct PingTool;

    #[derive(Serialize, Deserialize, JsonSchema)]
    #[serde(deny_unknown_fields)]
    struct PingInput {
        /// Label to echo back.
        label: String,
    }

    impl ReadTool for PingTool {
        const NAME: &'static str = "sample_ping";
        const DESCRIPTION: &'static str = "Returns a fixed acknowledgment for the label.";
        const OPEN_WORLD: bool = false;
        type Input = PingInput;
        type Output = Text;

        fn sample() -> PingInput {
            PingInput {
                label: "ok".to_owned(),
            }
        }

        async fn run(&self, input: PingInput, _: CallContext) -> Result<Text, ToolError> {
            Ok(Text(format!("pong: {}", input.label)))
        }
    }

    fn register(registry: &mut Registry) {
        registry.read(PingTool);
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn every_tool_is_safe() {
        let app =
            mcpref_server::App::new("com.example", "mcpref", "A sample", "1.0.0").tools(register);
        let registry = app.registry();
        let report = mcpref_testkit::check(&registry).await;
        assert_eq!(report.tested, 1);
        assert_eq!(report.faults, Vec::<String>::new());
        assert_eq!(report.tested, registry.len());
    }
}
