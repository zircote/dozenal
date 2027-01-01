//! Which arguments are accepted, for input types of many shapes.

#[cfg(test)]
mod arguments {
    use std::collections::{BTreeMap, BTreeSet};
    use std::marker::PhantomData;
    use std::net::Ipv6Addr;
    use std::time::Duration;

    use mcpref_core::{CallContext, Caller, ToolProvider};
    use mcpref_tools::{Input, Limits, ReadTool, Registry, Text, ToolError};
    use rmcp::model::{CallToolRequestParams, CallToolResponse};
    use schemars::JsonSchema;
    use serde::{Deserialize, Serialize};
    use serde_json::{Value, json};

    /// A tool with one field of the given type.
    struct Takes<T>(PhantomData<fn() -> T>);

    #[derive(Serialize, Deserialize, JsonSchema)]
    struct Field<T> {
        #[serde(skip_serializing_if = "Option::is_none")]
        field: Option<T>,
    }

    impl<T> ReadTool for Takes<T>
    where
        Field<T>: Input,
    {
        const NAME: &'static str = "test_takes";
        const DESCRIPTION: &'static str = "Takes a field.";
        type Input = Field<T>;
        type Output = Text;

        fn sample() -> Field<T> {
            Field { field: None }
        }

        async fn run(&self, _: Field<T>, _: CallContext) -> Result<Text, ToolError> {
            Ok(Text(String::new()))
        }
    }

    /// The error for this value of the field, or nothing if it is accepted.
    async fn error<T>(value: Value) -> Option<String>
    where
        Field<T>: Input,
    {
        let mut registry = Registry::new();
        registry.read(Takes::<T>(PhantomData));
        let tools = registry.offer(Limits::default(), None).unwrap();
        let mut request = CallToolRequestParams::new("test_takes");
        request.arguments = json!({ "field": value }).as_object().cloned();
        let context = CallContext::detached(1, Caller::claimed("tester"));
        let CallToolResponse::Complete(result) = tools.call(request, context).await.unwrap() else {
            unreachable!()
        };
        let text = result.content[0].as_text().unwrap().text.clone();
        (result.is_error == Some(true)).then_some(text)
    }

    async fn accepts<T>(value: Value)
    where
        Field<T>: Input,
    {
        assert_eq!(error::<T>(value.clone()).await, None, "{value}");
    }

    async fn refuses<T>(value: Value, name: &str)
    where
        Field<T>: Input,
    {
        let error = error::<T>(value.clone()).await.unwrap_or_default();
        let found = error.starts_with("invalid arguments at 'field") && error.contains(name);
        assert!(found, "{value}: {error}");
    }

    #[tokio::test]
    async fn the_error_says_which_item_is_wrong() {
        let list = json!([{"width": 1}, {"width": 1, "x": 1}]);
        let error = error::<Vec<Size>>(list).await.unwrap();
        assert!(error.contains("field[1]"), "{error}");
    }

    /// Why the server does not start with a field of this type.
    fn refusal<T>() -> String
    where
        Field<T>: Input,
    {
        let mut registry = Registry::new();
        registry.read(Takes::<T>(PhantomData));
        let refused = registry.offer(Limits::default(), None).err();
        refused.map(|error| error.to_string()).unwrap_or_default()
    }

    #[derive(Serialize, Deserialize, JsonSchema)]
    #[serde(deny_unknown_fields)]
    struct Size {
        width: u8,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        notes: Vec<String>,
    }

    #[derive(Serialize, Deserialize, JsonSchema)]
    #[serde(tag = "kind", deny_unknown_fields)]
    enum Tagged {
        Round { size: u8 },
        Sized(Size),
        Raw { data: Value },
        All {},
    }

    #[derive(Serialize, Deserialize, JsonSchema)]
    #[serde(deny_unknown_fields)]
    enum Named {
        Plain,
        Round { size: u8 },
        Sized(Size),
    }

    #[derive(Serialize, Deserialize, JsonSchema)]
    #[serde(untagged, deny_unknown_fields)]
    enum Untagged {
        Number(u8),
        Text(String),
    }

    #[derive(Serialize, Deserialize, JsonSchema)]
    #[serde(deny_unknown_fields)]
    struct Flat {
        #[serde(flatten)]
        size: Size,
        #[serde(default)]
        list: Vec<Tagged>,
    }

    #[derive(Serialize, Deserialize, JsonSchema)]
    struct Extra {
        size: u8,
        #[serde(flatten)]
        extra: BTreeMap<String, Value>,
    }

    #[derive(Serialize, Deserialize, JsonSchema)]
    #[serde(tag = "kind", deny_unknown_fields)]
    enum Tree {
        And { items: Vec<Self> },
        Or { items: Vec<Self> },
        Leaf { text: String },
    }

    #[tokio::test]
    async fn a_name_that_the_type_does_not_have_is_refused_at_any_depth() {
        refuses::<Size>(json!({"width": 1, "x": 1}), "`x`").await;
        refuses::<Tagged>(json!({"kind": "Round", "size": 1, "x": 1}), "`x`").await;
        refuses::<Tagged>(json!({"kind": "Round", "sise": 1}), "`sise`").await;
        refuses::<Tagged>(json!({"kind": "Sized", "width": 1, "x": null}), "`x`").await;
        refuses::<Tagged>(json!({"kind": "All", "x": 1}), "`x`").await;
        refuses::<Named>(json!({"Round": {"size": 1, "x": 1}}), "`x`").await;
        refuses::<Named>(json!({"Sized": {"width": 1, "x": 1}}), "`x`").await;
        refuses::<Flat>(json!({"width": 1, "x": 1}), "`x`").await;
        let list = json!({"width": 1, "list": [{"kind": "Round", "size": 1, "x": 1}]});
        refuses::<Flat>(list, "`x`").await;
        let map = json!({"a": {"kind": "Round", "size": 1, "x": 1}});
        refuses::<BTreeMap<String, Tagged>>(map, "`x`").await;
    }

    #[tokio::test]
    async fn a_name_of_another_form_is_refused() {
        refuses::<Tagged>(json!({"kind": "Round", "size": 1, "width": 1}), "`width`").await;
        refuses::<Tagged>(json!({"kind": "Sized", "width": 1, "size": 1}), "`size`").await;
    }

    #[tokio::test]
    async fn what_the_type_accepts_is_accepted() {
        accepts::<Size>(json!({"width": 1, "notes": []})).await;
        accepts::<Size>(Value::Null).await;
        accepts::<Tagged>(json!({"kind": "Sized", "width": 1, "notes": []})).await;
        accepts::<Tagged>(json!({"kind": "Raw", "data": {"y": [1]}})).await;
        accepts::<Named>(json!("Plain")).await;
        accepts::<BTreeMap<Ipv6Addr, u8>>(json!({"0:0:0:0:0:0:0:1": 1})).await;
        accepts::<Extra>(json!({"size": 1, "note": {"y": 1}})).await;
        accepts::<Value>(json!({"a": {"b": 1}})).await;
        accepts::<BTreeSet<BTreeMap<String, u8>>>(json!([{"b": 1}, {"a": 1}])).await;
        let sizes = vec![json!({"width": 1, "notes": []}); 20_000];
        accepts::<Vec<Size>>(json!(sizes)).await;
        let leaf = json!({"kind": "Leaf", "text": "a"});
        let tree = (0..55).fold(leaf, |tree, _| json!({"kind": "And", "items": [tree]}));
        accepts::<Tree>(tree).await;
    }

    #[derive(Serialize, Deserialize, JsonSchema)]
    struct Forgot {
        width: u8,
    }

    #[derive(Serialize, Deserialize, JsonSchema)]
    #[serde(tag = "kind")]
    enum ForgotTag {
        Round { size: u8 },
    }

    #[derive(Serialize, Deserialize, JsonSchema)]
    #[serde(deny_unknown_fields)]
    struct FlatEnum {
        #[serde(flatten)]
        tagged: Tagged,
    }

    #[derive(Serialize, Deserialize, JsonSchema)]
    #[serde(tag = "kind", deny_unknown_fields)]
    enum HoldsForgot {
        Has(Forgot),
    }

    #[derive(Serialize, Deserialize, JsonSchema)]
    #[schemars(inline)]
    struct Inline {
        limit: Option<u8>,
    }

    #[derive(Serialize, Deserialize, JsonSchema)]
    #[serde(untagged, deny_unknown_fields)]
    enum NoTag {
        Sized(Size),
        Text(String),
    }

    #[derive(Serialize, Deserialize, JsonSchema)]
    #[serde(untagged)]
    enum NoTagInside {
        Shape(Tagged),
        Text(String),
    }

    #[derive(Serialize, Deserialize, JsonSchema)]
    #[serde(untagged)]
    enum NoTagList {
        Many(Vec<Size>),
        Text(String),
    }

    #[derive(Serialize, Deserialize, JsonSchema)]
    #[serde(untagged)]
    enum OrAnything {
        Sized(Size),
        Any(Value),
    }

    #[derive(Serialize, Deserialize, JsonSchema)]
    #[serde(tag = "kind", deny_unknown_fields)]
    enum TagOrAnything {
        Round {
            size: u8,
        },
        #[serde(untagged)]
        Other(Value),
    }

    #[derive(Serialize, Deserialize, JsonSchema)]
    #[serde(untagged)]
    enum OrMaybeMap {
        Sized(Size),
        Map(Option<BTreeMap<String, Value>>),
    }

    #[derive(Serialize, Deserialize, JsonSchema)]
    struct Wrapper(Size);

    #[derive(Serialize, Deserialize, JsonSchema)]
    #[serde(deny_unknown_fields)]
    struct FlatWrapper {
        #[serde(flatten)]
        size: Wrapper,
    }

    #[derive(Serialize, Deserialize, JsonSchema)]
    #[serde(tag = "kind", deny_unknown_fields)]
    enum HoldsExtra {
        Has(Extra),
    }

    #[derive(Serialize, Deserialize, JsonSchema)]
    #[serde(tag = "kind", deny_unknown_fields)]
    enum HoldsWrapper {
        Has(Wrapper),
    }

    /// `HoldsExtra`, `HoldsWrapper`, and `NoTag` after they follow the rules.
    #[derive(Serialize, Deserialize, JsonSchema)]
    #[serde(tag = "kind", deny_unknown_fields)]
    enum Corrected {
        Extra { value: Extra },
        Wrapper { value: Wrapper },
        Choice { value: NoLongerUntagged },
    }

    #[derive(Serialize, Deserialize, JsonSchema)]
    #[serde(deny_unknown_fields)]
    enum NoLongerUntagged {
        Sized(Size),
        Text(String),
    }

    #[tokio::test]
    async fn a_type_that_follows_the_rules_works() {
        accepts::<Corrected>(json!({"kind": "Extra", "value": {"size": 1, "more": 1}})).await;
        accepts::<Corrected>(json!({"kind": "Wrapper", "value": {"width": 1}})).await;
        accepts::<Corrected>(json!({"kind": "Choice", "value": {"Text": "a"}})).await;
        refuses::<Corrected>(
            json!({"kind": "Wrapper", "value": {"width": 1, "x": 1}}),
            "`x`",
        )
        .await;
    }

    /// The fields of a type from a library, for its schema.
    #[derive(JsonSchema)]
    #[schemars(deny_unknown_fields)]
    #[expect(dead_code, reason = "it is only a schema")]
    struct Span {
        secs: u64,
        nanos: u32,
    }

    #[derive(Serialize, Deserialize, JsonSchema)]
    #[serde(deny_unknown_fields)]
    struct Waits {
        #[schemars(with = "Span")]
        wait: Duration,
        #[schemars(extend("type" = "object", "additionalProperties" = true))]
        options: Value,
    }

    #[tokio::test]
    async fn a_type_from_a_library_can_have_a_schema_of_its_own() {
        let wait = json!({"secs": 1, "nanos": 0});
        accepts::<Waits>(json!({"wait": wait, "options": {"a": 1}})).await;
        refuses::<Waits>(
            json!({"wait": {"secs": 1, "nanos": 0, "x": 1}, "options": 1}),
            "`x`",
        )
        .await;
    }

    #[derive(Serialize, Deserialize, JsonSchema)]
    #[serde(tag = "kind", deny_unknown_fields)]
    enum AnyData {
        Raw(Value),
    }

    #[test]
    fn a_type_that_would_ignore_a_name_is_refused_at_the_start() {
        for (name, refusal) in [
            ("the type 'Forgot'", refusal::<Forgot>()),
            ("the type 'Forgot'", refusal::<Vec<Option<Forgot>>>()),
            ("the type 'Forgot'", refusal::<BTreeMap<String, Forgot>>()),
            ("the type 'ForgotTag'", refusal::<ForgotTag>()),
            ("a type inside it", refusal::<Inline>()),
            ("a type inside it", refusal::<Vec<Inline>>()),
            ("the type 'Duration'", refusal::<Duration>()),
            ("the type 'FlatEnum'", refusal::<FlatEnum>()),
            ("the type 'FlatWrapper'", refusal::<FlatWrapper>()),
            ("the type 'NoTag'", refusal::<NoTag>()),
            ("the type 'Untagged'", refusal::<Untagged>()),
            ("the type 'NoTagInside'", refusal::<NoTagInside>()),
            ("the type 'NoTagList'", refusal::<NoTagList>()),
            ("the type 'OrAnything'", refusal::<OrAnything>()),
            ("the type 'TagOrAnything'", refusal::<TagOrAnything>()),
            ("the type 'OrMaybeMap'", refusal::<OrMaybeMap>()),
            ("the type 'AnyData'", refusal::<AnyData>()),
            ("the type 'HoldsExtra'", refusal::<HoldsExtra>()),
            ("the type 'HoldsWrapper'", refusal::<HoldsWrapper>()),
        ] {
            let found = refusal.contains(&format!("{name}, or a type that it holds, does not"));
            assert!(found, "{name}: {refusal}");
        }
        assert_ne!(refusal::<HoldsForgot>(), "");
        assert_eq!(refusal::<Tagged>(), "");
    }

    /// An input that holds itself, where only the top would be checked.
    #[derive(Serialize, Deserialize, JsonSchema)]
    struct Loop {
        next: Option<Box<Self>>,
    }

    struct TakesLoop;

    impl ReadTool for TakesLoop {
        const NAME: &'static str = "test_loop";
        const DESCRIPTION: &'static str = "Takes itself.";
        type Input = Loop;
        type Output = Text;

        fn sample() -> Loop {
            Loop { next: None }
        }

        async fn run(&self, _: Loop, _: CallContext) -> Result<Text, ToolError> {
            Ok(Text(String::new()))
        }
    }

    #[test]
    fn an_input_that_holds_itself_needs_the_attribute_too() {
        let mut registry = Registry::new();
        registry.read(TakesLoop);
        let refused = registry.offer(Limits::default(), None).err().unwrap();
        assert!(
            refused.to_string().contains("the input itself"),
            "{refused}"
        );
    }
}
