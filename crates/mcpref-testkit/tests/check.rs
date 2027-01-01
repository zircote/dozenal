//! The safety tests find a tool that breaks a rule.

#[cfg(test)]
mod check {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};

    use mcpref_core::CallContext;
    use mcpref_testkit::check;
    use mcpref_tools::{Output, ReadTool, Registry, Structured, Text, ToolError, WriteTool};
    use rmcp::model::{CallToolResult, ContentBlock, ElicitRequestParams};
    use schemars::JsonSchema;
    use serde::{Deserialize, Serialize};

    #[derive(Serialize, Deserialize, JsonSchema)]
    struct Good {
        /// What to answer.
        answer: String,
    }

    /// Breaks two rules: it has an argument with no description, and takes any other argument.
    #[derive(Serialize, Deserialize, JsonSchema)]
    struct Bad {
        answer: String,
        #[serde(flatten)]
        rest: std::collections::BTreeMap<String, String>,
    }

    /// A field of a variant has no description.
    #[derive(Serialize, Deserialize, JsonSchema)]
    #[serde(deny_unknown_fields)]
    enum Choice {
        /// The ones with this name.
        ByName {
            value: String,
            /// The first letter.
            letter: String,
        },
    }

    #[derive(Serialize, Deserialize, JsonSchema)]
    #[serde(deny_unknown_fields)]
    struct Filtered {
        /// Which ones.
        filter: Choice,
    }

    struct ReadsFiltered;

    impl ReadTool for ReadsFiltered {
        const NAME: &'static str = "test_reads_filtered";
        const DESCRIPTION: &'static str = "Reads.";
        type Input = Filtered;
        type Output = Text;

        fn sample() -> Filtered {
            let (value, letter) = ("ana".to_owned(), "a".to_owned());
            let filter = Choice::ByName { value, letter };
            Filtered { filter }
        }

        async fn run(&self, _: Filtered, _: CallContext) -> Result<Text, ToolError> {
            Ok(Text("yes, there is one".to_owned()))
        }
    }

    struct Reads(&'static str);
    struct ReadsBadly;
    struct Fails;

    impl ReadTool for Reads {
        const NAME: &'static str = "test_reads";
        const DESCRIPTION: &'static str = "Reads.";
        type Input = Good;
        type Output = Text;

        fn sample() -> Good {
            Good {
                answer: "yes".to_owned(),
            }
        }

        async fn run(&self, _: Good, _: CallContext) -> Result<Text, ToolError> {
            Ok(Text(self.0.to_owned()))
        }
    }

    impl ReadTool for ReadsBadly {
        const NAME: &'static str = "test_reads_badly";
        const DESCRIPTION: &'static str = "Reads.";
        type Input = Bad;
        type Output = Text;

        fn sample() -> Bad {
            Bad {
                answer: "yes".to_owned(),
                rest: std::collections::BTreeMap::new(),
            }
        }

        async fn run(&self, input: Bad, _: CallContext) -> Result<Text, ToolError> {
            Ok(Text(input.answer))
        }
    }

    impl ReadTool for Fails {
        const NAME: &'static str = "test_fails";
        const DESCRIPTION: &'static str = "Fails.";
        type Input = Good;
        type Output = Text;

        fn sample() -> Good {
            Good {
                answer: "yes".to_owned(),
            }
        }

        async fn run(&self, _: Good, _: CallContext) -> Result<Text, ToolError> {
            Err(ToolError::new("it never works"))
        }
    }

    struct Image;

    impl Output for Image {
        fn into_result(self) -> Result<CallToolResult, ToolError> {
            let image = ContentBlock::image("AAAA", "image/png");
            Ok(CallToolResult::success(vec![image]))
        }
    }

    struct Draws;

    impl ReadTool for Draws {
        const NAME: &'static str = "test_draws";
        const DESCRIPTION: &'static str = "Draws.";
        type Input = Good;
        type Output = Image;

        fn sample() -> Good {
            Reads::sample()
        }

        async fn run(&self, _: Good, _: CallContext) -> Result<Image, ToolError> {
            Ok(Image)
        }
    }

    /// Has a type inside its input with a field that has no description.
    #[derive(Serialize, Deserialize, JsonSchema)]
    struct Search {
        /// What to look for.
        filter: Filter,
    }

    #[derive(Serialize, Deserialize, JsonSchema)]
    #[serde(deny_unknown_fields)]
    struct Filter {
        word: String,
    }

    #[derive(Serialize, JsonSchema)]
    struct Found {
        items: Vec<String>,
        next: Option<String>,
    }

    struct FindsNothing;

    impl ReadTool for FindsNothing {
        const NAME: &'static str = "test_finds_nothing";
        const DESCRIPTION: &'static str = "Finds nothing.";
        type Input = Search;
        type Output = Structured<Found>;

        fn sample() -> Search {
            let word = "x".to_owned();
            Search {
                filter: Filter { word },
            }
        }

        async fn run(&self, _: Search, _: CallContext) -> Result<Structured<Found>, ToolError> {
            let items = Vec::new();
            Ok(Structured(Found { items, next: None }))
        }
    }

    #[tokio::test]
    async fn an_image_is_a_result_and_an_empty_list_is_not() {
        let mut registry = Registry::new();
        registry.read(Draws).read(FindsNothing);
        assert_eq!(
            check(&registry).await.faults,
            [
                "test_finds_nothing: 'word' in its type 'Filter' has no description",
                "test_finds_nothing: its sample arguments give an empty result",
            ]
        );
    }

    /// Counts the changes that the real tool makes.
    struct Writes(Arc<AtomicUsize>);

    impl WriteTool for Writes {
        const NAME: &'static str = "test_writes";
        const DESCRIPTION: &'static str = "Writes.";
        type Input = Good;
        type Output = Text;

        fn target(_: &Good) -> String {
            "a counter".to_owned()
        }

        fn stand_in() -> (Self, Good) {
            (
                Self(Arc::default()),
                Good {
                    answer: "yes".to_owned(),
                },
            )
        }

        async fn run(&self, _: Good, _: CallContext) -> Result<Text, ToolError> {
            self.0.fetch_add(1, Ordering::SeqCst);
            Ok(Text("done".to_owned()))
        }
    }

    #[tokio::test]
    async fn good_tools_pass_and_no_real_change_is_made() {
        let changes = Arc::new(AtomicUsize::new(0));
        let mut registry = Registry::new();
        registry
            .read(Reads("fine"))
            .write(Writes(Arc::clone(&changes)));
        let report = check(&registry).await;
        assert_eq!(report.faults, Vec::<String>::new());
        assert_eq!(report.tested, 2);
        assert_eq!(changes.load(Ordering::SeqCst), 0);
    }

    #[tokio::test]
    async fn a_tool_that_breaks_a_rule_is_named_with_what_is_wrong() {
        let mut registry = Registry::new();
        registry.read(ReadsBadly).read(Reads("")).read(Fails);
        let report = check(&registry).await;
        assert_eq!(report.tested, 3);
        assert_eq!(
            report.faults,
            [
                "test_reads_badly: its argument 'answer' has no description",
                "test_reads_badly: an unknown argument is not refused by name",
                "test_reads: its sample arguments give an empty result",
                "test_reads: a result over the size limit is not refused",
                "test_fails: its sample arguments fail: it never works",
            ]
        );
    }

    #[tokio::test]
    async fn a_field_inside_a_variant_needs_a_description_too() {
        let mut registry = Registry::new();
        registry.read(ReadsFiltered);
        let faults = check(&registry).await.faults;
        assert_eq!(faults.len(), 1, "{faults:?}");
        assert!(
            faults[0].contains("'value' in its type 'Choice'"),
            "{faults:?}"
        );
    }

    #[tokio::test]
    async fn tools_that_cannot_be_offered_are_a_fault() {
        let mut registry = Registry::new();
        registry.read(Reads("one")).read(Reads("two"));
        let report = check(&registry).await;
        assert_eq!(report.tested, 0);
        assert_eq!(
            report.faults,
            ["two tools are named 'test_reads'; rename one"]
        );
    }

    struct Asks;

    impl ReadTool for Asks {
        const NAME: &'static str = "test_asks";
        const DESCRIPTION: &'static str = "Asks.";
        type Input = Good;
        type Output = Text;

        fn sample() -> Good {
            Reads::sample()
        }

        async fn run(&self, _: Good, context: CallContext) -> Result<Text, ToolError> {
            let question = ElicitRequestParams::UrlElicitationParams {
                meta: None,
                message: "Open it?".to_owned(),
                url: "https://example.com".to_owned(),
                elicitation_id: String::new(),
            };
            context.input.ask("open", question, &|_| true)?;
            Ok(Text(String::new()))
        }
    }

    #[tokio::test]
    async fn a_tool_that_asks_the_user_passes() {
        let mut registry = Registry::new();
        registry.read(Asks);
        let report = check(&registry).await;
        assert_eq!((report.tested, report.faults), (1, Vec::new()));
    }
}
