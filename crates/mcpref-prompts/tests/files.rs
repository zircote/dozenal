//! Files as prompts.

#[cfg(test)]
mod files {
    use std::collections::BTreeMap;

    use mcpref_content::File;
    use mcpref_core::{CallContext, Caller, PromptProvider};
    use mcpref_prompts::Prompts;
    use rmcp::model::{GetPromptRequestParams, GetPromptResponse};
    use serde_json::{Value, json};

    const GREET: &str = "---
name: greet
title: Greet
description: Says hello
arguments:
  - name: who
    title: Who
    description: The name of a person
    required: true
    suggestions: [Ada, Grace]
  - name: how
---
Hello {{who}}, {{ how }}{{who}}!
";

    fn load(path: &str, text: &str) -> (Prompts, Vec<String>) {
        let (prompts, refused) = Prompts::new("prompts", vec![File::new(path, text)]);
        let reasons = refused.iter().map(|x| format!("{}: {}", x.path, x.reason));
        (prompts, reasons.collect())
    }

    /// The text of the prompt, or the message of the error.
    async fn get(prompts: &Prompts, name: &str, arguments: Value) -> String {
        let mut request = GetPromptRequestParams::new(name);
        request.arguments = arguments.as_object().cloned();
        let context = CallContext::detached(1, Caller::claimed("test"));
        match prompts.get(request, context).await {
            Ok(GetPromptResponse::Complete(result)) => {
                let result = serde_json::to_value(result).unwrap();
                assert_eq!(result["messages"][0]["role"], "user");
                result["messages"][0]["content"]["text"]
                    .as_str()
                    .unwrap()
                    .to_owned()
            },
            Ok(other) => format!("{other:?}"),
            Err(error) => {
                assert_eq!(error.code.0, -32602);
                error.message.into_owned()
            },
        }
    }

    #[tokio::test]
    async fn a_file_is_a_prompt_with_its_values_filled_in() {
        let (prompts, refused) = load("greet.md", GREET);
        assert_eq!(refused, Vec::<String>::new());
        let shown = serde_json::to_value(&prompts.prompts()[0]).unwrap();
        let who = json!({
            "name": "who", "title": "Who", "description": "The name of a person", "required": true,
        });
        let arguments = json!([who, {"name": "how", "required": false}]);
        let want = json!({
            "name": "greet", "title": "Greet", "description": "Says hello", "arguments": arguments,
        });
        assert_eq!(shown, want);
        let text = get(&prompts, "greet", json!({"who": "Ada", "how": "dear "})).await;
        assert_eq!(text, "Hello Ada, dear Ada!");
        let text = get(&prompts, "greet", json!({"who": "Ada"})).await;
        assert_eq!(text, "Hello Ada, Ada!");
    }

    #[tokio::test]
    async fn the_first_line_keeps_its_spaces() {
        let file = "---\n---\n\n  \n    let x = 1;\n    let y = 2;\n\n";
        let (prompts, _) = load("code.md", file);
        let text = get(&prompts, "code", json!({})).await;
        assert_eq!(text, "    let x = 1;\n    let y = 2;");
    }

    #[tokio::test]
    async fn a_long_prompt_comes_back_whole() {
        let long = "word ".repeat(20_000) + "end";
        let (prompts, _) = load("long.md", &format!("---\n---\n{long}\n"));
        assert_eq!(get(&prompts, "long", json!({})).await, long);
    }

    #[tokio::test]
    async fn a_value_is_never_read_as_a_template() {
        let (prompts, _) = load("greet.md", GREET);
        let text = get(
            &prompts,
            "greet",
            json!({"who": "{{how}}", "how": "{{who}}"}),
        )
        .await;
        assert_eq!(text, "Hello {{how}}, {{who}}{{how}}!");
    }

    #[tokio::test]
    async fn a_wrong_argument_is_refused_by_name() {
        let (prompts, _) = load("greet.md", GREET);
        for (arguments, want) in [
            (json!({}), "the argument 'who' is missing"),
            (
                json!({"who": "x", "age": "1"}),
                "the prompt has no argument 'age'",
            ),
            (json!({"who": 1}), "the argument 'who' has to be a text"),
        ] {
            assert_eq!(get(&prompts, "greet", arguments).await, want);
        }
        assert_eq!(get(&prompts, "other", json!({})).await, "unknown prompt");
    }

    #[test]
    fn suggestions_belong_to_an_argument() {
        let (prompts, _) = load("greet.md", GREET);
        let values = |prompt, name| prompts.values(prompt, name, &BTreeMap::new());
        let names = vec!["Ada".to_owned(), "Grace".to_owned()];
        assert_eq!(values("greet", "who"), Some(names));
        assert_eq!(values("greet", "how"), Some(Vec::new()));
        assert_eq!(values("greet", "age"), None);
        assert_eq!(values("other", "who"), None);
    }

    #[tokio::test]
    async fn other_braces_are_ordinary_text() {
        for text in [
            "${{ github.ref }}",
            "{{",
            "{ {x} }",
            "{{}}",
            "}} {{ a b }}",
            "{{é}}",
        ] {
            let (prompts, refused) = load("x.md", &format!("---\n---\n{text}\n"));
            assert_eq!(refused, Vec::<String>::new());
            assert_eq!(get(&prompts, "x", json!({})).await, text);
        }
        let header = "---\narguments:\n  - name: a\n---\n";
        let (prompts, _) = load("x.md", &format!("{header}{{{{{{a}}}}}}"));
        assert_eq!(get(&prompts, "x", json!({"a": "1"})).await, "{1}");
    }

    #[test]
    fn a_file_with_a_mistake_is_refused_with_the_reason() {
        let with = |header: &str, text: &str| format!("---\n{header}\n---\n{text}");
        for (path, text, want) in [
            ("a.txt", with("", "x"), "a prompt is a file such as"),
            ("a/b.md", with("", "x"), "a prompt is a file such as"),
            ("a b.md", with("", "x"), "its name may hold only"),
            (
                "a.md",
                "no header".to_owned(),
                "it has to start with a header",
            ),
            (
                "a.md",
                "---\nname: a\n".to_owned(),
                "it has to start with a header",
            ),
            ("a.md", String::new(), "it has to start with a header"),
            ("a.md", with("", " \n"), "it has no text"),
            ("a.md", with("name: b", "x"), "its header names it 'b'"),
            ("a.md", with("tilte: b", "x"), "in its header: "),
            ("a.md", with("title: b\nname: [", "x"), "line 3 column 7"),
            ("a.md", with("title: b\ntilte: b", "x"), "line 3"),
            (
                "a.md",
                with("arguments: [{name: x}]", "x"),
                "no place for the argument 'x'",
            ),
            ("a.md", with("", "{{x}}"), "does not name the argument 'x'"),
            (
                "a.md",
                with("arguments: [{name: x y}]", "{{x}}"),
                "the argument 'x y' needs",
            ),
            (
                "a.md",
                with("arguments: [{name: x}, {name: x}]", "{{x}}"),
                "'x' is there twice",
            ),
        ] {
            let (prompts, refused) = load(path, &text);
            assert_eq!(refused.len(), 1, "{text}");
            assert!(refused[0].starts_with(&format!("prompts/{path}: ")));
            assert!(refused[0].contains(want), "{refused:?}");
            assert_eq!(prompts.prompts().len(), 0);
        }
    }

    #[test]
    fn a_file_from_windows_is_read_too() {
        let (prompts, refused) = load("greet.md", &GREET.replace('\n', "\r\n"));
        assert_eq!(refused, Vec::<String>::new());
        assert_eq!(prompts.prompts().len(), 1);
    }
}
