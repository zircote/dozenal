//! What a client sees of a tool with a page.

#[cfg(test)]
mod apps {
    use std::sync::Arc;

    use mcpref_apps::{OnlyForPage, Page, PageError, Pages, Permission, Settings, Shown};
    use mcpref_core::{BuildError, CallContext, Identity, ServerBuilder};
    use mcpref_tools::{Limits, ReadTool, Registry, Text, ToolError};
    use rmcp::service::ServiceExt;
    use schemars::JsonSchema;
    use serde::{Deserialize, Serialize};
    use serde_json::{Value, json};
    use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};

    struct Forecast;

    impl Page for Forecast {
        const URI: &'static str = "ui://test/forecast";
        const NAME: &'static str = "forecast";
        const DESCRIPTION: &'static str = "Shows the forecast.";
        const HTML: &'static str = include_str!("page.html");
    }

    struct Map;

    impl Page for Map {
        const URI: &'static str = "ui://test/map";
        const NAME: &'static str = "map";
        const DESCRIPTION: &'static str = "Shows a map.";
        const HTML: &'static str = "<!DOCTYPE html><title>Map</title>";
        const SETTINGS: Settings = Settings {
            connect: &["wss://live.example.com"],
            load: &["https://*.example.com"],
            frames: &["https://maps.example.com"],
            bases: &["https://example.com"],
            permissions: &[
                Permission::Camera,
                Permission::Microphone,
                Permission::Geolocation,
                Permission::ClipboardWrite,
            ],
            domain: Some("a.example.com"),
            border: Some(false),
        };
    }

    /// Another page with an address that is taken.
    struct Copy;

    impl Page for Copy {
        const URI: &'static str = Map::URI;
        const NAME: &'static str = "copy";
        const DESCRIPTION: &'static str = "Shows something else.";
        const HTML: &'static str = "<!doctype html><title>Copy</title>";
    }

    #[derive(Serialize, Deserialize, JsonSchema)]
    struct Nothing {}

    macro_rules! tool {
        ($tool:ident, $name:expr, $output:ty, $result:expr) => {
            struct $tool;

            impl ReadTool for $tool {
                const NAME: &'static str = $name;
                const DESCRIPTION: &'static str = "Works.";
                type Input = Nothing;
                type Output = $output;

                fn sample() -> Nothing {
                    Nothing {}
                }

                async fn run(&self, _: Nothing, _: CallContext) -> Result<$output, ToolError> {
                    Ok($result)
                }
            }
        };
    }

    fn sunny() -> Text {
        Text("sunny".to_owned())
    }

    tool!(Get, "test_get", Shown<Forecast, Text>, Shown::new(sunny()));
    tool!(Next, "test_next", OnlyForPage<Forecast, Text>, OnlyForPage::new(sunny()));
    tool!(Find, "test_find", Shown<Map, Text>, Shown::new(sunny()));
    tool!(Clash, "test_clash", Shown<Copy, Text>, Shown::new(sunny()));
    tool!(Plain, "test_plain", Text, sunny());
    tool!(Empty, "test_empty", Shown<Map, Text>, Shown::new(Text(String::new())));

    fn all() -> Registry {
        let mut registry = Registry::new();
        registry.read(Get).read(Next).read(Find).read(Plain);
        registry
    }

    fn builder(registry: Registry) -> ServerBuilder {
        let identity = Identity::new("com.example", "test", "1.0.0", "Test").unwrap();
        let tools = registry.offer(Limits::default(), None).unwrap();
        ServerBuilder::new(identity).tools(Arc::new(tools))
    }

    /// Sends one request to a server with all of the tools and pages, and gives the result or the error.
    async fn ask(method: &str, mut params: Value) -> Value {
        let pages = Arc::new(Pages::new(&all()).unwrap());
        let server = builder(all())
            .resources(Arc::clone(&pages) as _)
            .extension(pages)
            .build()
            .unwrap();
        let (near, far) = tokio::io::duplex(1 << 16);
        tokio::spawn(async move { server.serve(far).await.unwrap().waiting().await });
        let (output, mut input) = tokio::io::split(near);
        params["_meta"] = json!({
            "io.modelcontextprotocol/protocolVersion": "2026-07-28",
            "io.modelcontextprotocol/clientInfo": {"name": "test", "version": "1"},
            "io.modelcontextprotocol/clientCapabilities": {},
        });
        let line = json!({"jsonrpc": "2.0", "id": 1, "method": method, "params": params});
        input
            .write_all(format!("{line}\n").as_bytes())
            .await
            .unwrap();
        let answer = BufReader::new(output).lines().next_line().await.unwrap();
        let answer: Value = serde_json::from_str(&answer.unwrap()).unwrap();
        answer
            .get("result")
            .unwrap_or_else(|| &answer["error"])
            .clone()
    }

    #[tokio::test]
    async fn each_tool_links_to_its_page_and_says_who_may_call_it() {
        let list = ask("tools/list", json!({})).await;
        let links = list["tools"].as_array().unwrap().iter();
        let links: Vec<Value> = links.map(|tool| tool["_meta"]["ui"].clone()).collect();
        let link =
            |page: &str, seen_by: &[&str]| json!({"resourceUri": page, "visibility": seen_by});
        let both = ["model", "app"];
        assert_eq!(
            links,
            [
                link(Map::URI, &both),
                link(Forecast::URI, &both),
                link(Forecast::URI, &["app"]),
                Value::Null,
            ]
        );
    }

    #[tokio::test]
    async fn a_client_finds_and_reads_the_pages() {
        let list = ask("resources/list", json!({})).await;
        let list = list["resources"].as_array().unwrap();
        assert_eq!(list.len(), 2, "{list:?}");
        let kind = "text/html;profile=mcp-app";
        for (listed, html) in list.iter().zip([Forecast::HTML, Map::HTML]) {
            assert_eq!(listed["mimeType"], kind);
            assert_eq!(listed["size"], html.len());
            let read = ask("resources/read", json!({"uri": listed["uri"]})).await;
            let page = &read["contents"][0];
            assert_eq!(page["uri"], listed["uri"]);
            assert_eq!(page["mimeType"], kind);
            assert_eq!(page["text"], html);
            assert_eq!(page["_meta"], listed["_meta"]);
        }
        let unknown = ask("resources/read", json!({"uri": "ui://test/other"})).await;
        assert_eq!(unknown["code"], -32602);
    }

    #[tokio::test]
    async fn a_page_may_do_only_what_its_settings_say() {
        let list = ask("resources/list", json!({})).await;
        assert_eq!(list["resources"][0]["_meta"], json!({"ui": {}}));
        assert_eq!(
            list["resources"][1]["_meta"]["ui"],
            json!({
                "csp": {
                    "connectDomains": ["wss://live.example.com"],
                    "resourceDomains": ["https://*.example.com"],
                    "frameDomains": ["https://maps.example.com"],
                    "baseUriDomains": ["https://example.com"],
                },
                "permissions": {
                    "camera": {}, "microphone": {}, "geolocation": {}, "clipboardWrite": {},
                },
                "domain": "a.example.com",
                "prefersBorder": false,
            })
        );
    }

    #[tokio::test]
    async fn the_server_says_that_it_has_pages_and_a_client_without_them_gets_text() {
        let about = ask("server/discover", json!({})).await;
        let extensions = &about["capabilities"]["extensions"];
        assert_eq!(extensions, &json!({"io.modelcontextprotocol/ui": {}}));
        let params = json!({"name": "test_get", "arguments": {}});
        let result = ask("tools/call", params).await;
        assert_eq!(result["content"][0]["text"], "sunny");
    }

    #[test]
    fn two_pages_cannot_share_an_address() {
        let mut registry = Registry::new();
        registry.read(Find).read(Clash);
        let uri = Map::URI.to_owned();
        assert_eq!(
            Pages::new(&registry).err(),
            Some(PageError::UriTwice { uri })
        );
    }

    #[test]
    fn a_link_to_a_page_that_nobody_serves_stops_the_server() {
        let mut registry = Registry::new();
        registry.read(Get);
        let (tool, uri) = ("test_get".to_owned(), Forecast::URI.to_owned());
        assert_eq!(
            builder(registry).build().err(),
            Some(BuildError::PageNotOwned { tool, uri })
        );
    }

    #[tokio::test]
    async fn the_safety_tests_look_at_the_result_and_not_at_the_page() {
        let mut registry = all();
        registry.read(Empty);
        let report = mcpref_testkit::check(&registry).await;
        assert_eq!(report.tested, 5);
        assert_eq!(
            report.faults,
            [
                "test_empty: its sample arguments give an empty result",
                "test_empty: a result over the size limit is not refused",
            ]
        );
    }
}
