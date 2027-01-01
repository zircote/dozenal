//! Files as resources.

#[cfg(test)]
mod files {
    use mcpref_content::File;
    use mcpref_core::{CallContext, Caller, ResourceProvider};
    use mcpref_resources::Resources;
    use rmcp::model::{ReadResourceRequestParams, ReadResourceResponse};
    use serde_json::{Value, json};

    fn folder(files: &[(&str, &[u8])]) -> (Resources, Vec<String>) {
        let files = files.iter().map(|(path, bytes)| File::new(*path, *bytes));
        let (resources, refused) = Resources::new("resources", files.collect());
        let reasons = refused.iter().map(|x| format!("{}: {}", x.path, x.reason));
        (resources, reasons.collect())
    }

    /// What is refused when `resources.toml` holds this text, next to `guides/a b.md`.
    fn refused(notes: &str) -> Vec<String> {
        folder(&[
            ("guides/a b.md", b"x"),
            ("resources.toml", notes.as_bytes()),
        ])
        .1
    }

    async fn read(resources: &Resources, uri: &str) -> Value {
        let context = CallContext::detached(1, Caller::claimed("test"));
        let request = ReadResourceRequestParams::new(uri);
        match resources.read(request, context).await {
            Ok(ReadResourceResponse::Complete(result)) => serde_json::to_value(result).unwrap(),
            Ok(other) => json!(format!("{other:?}")),
            Err(error) => serde_json::to_value(error).unwrap(),
        }
    }

    #[tokio::test]
    async fn a_text_and_a_picture_come_back_whole() {
        let long = "é".repeat(100_000);
        let (resources, refused) = folder(&[
            ("a b/é?.md", long.as_bytes()),
            ("dot.png", &[0x89, 0xff, 0]),
        ]);
        assert_eq!(refused, Vec::<String>::new());
        let list = resources.resources();
        assert_eq!(list[0].uri, "content:///a%20b/%C3%A9%3F.md");
        assert_eq!(
            (list[0].name.as_str(), list[0].size),
            ("a b/é?.md", Some(200_000))
        );

        let text = read(&resources, &list[0].uri).await;
        assert_eq!(text["contents"][0]["text"], long);
        assert_eq!(text["contents"][0]["mimeType"], "text/markdown");
        assert_eq!(text["ttlMs"], 300_000);
        let picture = read(&resources, "content:///dot.png").await;
        assert_eq!(picture["contents"][0]["blob"], "if8A");
        assert_eq!(picture["contents"][0]["mimeType"], "image/png");
    }

    #[tokio::test]
    async fn only_the_exact_uri_of_a_file_is_read() {
        let (resources, _) = folder(&[("a/b.md", b"x"), ("resources.toml", b"")]);
        for uri in [
            "content:///a/../a/b.md",
            "content:///a/%62.md",
            "content:///a//b.md",
            "content:///a",
            "content:///resources.toml",
            "file:///etc/passwd",
        ] {
            assert!(!resources.owns(uri), "{uri}");
            assert_eq!(read(&resources, uri).await["code"], -32602, "{uri}");
        }
    }

    #[test]
    fn the_notes_add_titles_types_and_templates() {
        let notes = br#"
            [files."guides/start.md"]
            title = "Start"
            description = "The first steps"
            type = "text/plain; charset=utf-8"
            [templates."guides/{topic}.md"]
            title = "Guides"
        "#;
        let (resources, refused) = folder(&[("guides/start.md", b"x"), ("resources.toml", notes)]);
        assert_eq!(refused, Vec::<String>::new());
        let list = resources.resources();
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].title.as_deref(), Some("Start"));
        assert_eq!(list[0].description.as_deref(), Some("The first steps"));
        assert_eq!(
            list[0].mime_type.as_deref(),
            Some("text/plain; charset=utf-8")
        );
        let templates = resources.templates();
        assert_eq!(templates[0].uri_template, "content:///guides/{topic}.md");
        assert_eq!(templates[0].title.as_deref(), Some("Guides"));
    }

    #[test]
    fn a_type_that_was_refused_is_not_shown() {
        let notes = b"[files.\"a.md\"]\ntitle = \"A\"\ntype = \"markdown\"";
        let (resources, refused) = folder(&[("a.md", b"x"), ("resources.toml", notes)]);
        assert_eq!(refused.len(), 1);
        let shown = &resources.resources()[0];
        assert_eq!(shown.mime_type.as_deref(), Some("text/markdown"));
        assert_eq!(shown.title.as_deref(), Some("A"));
    }

    #[test]
    fn a_mistake_in_the_notes_is_refused_with_its_place() {
        for (notes, want) in [
            ("[files", "line 1"),
            (
                "\n[files.\"guides/a b.md\"]\ntilte = \"x\"",
                "line 3: unknown field `tilte`",
            ),
            ("[files.\"gone.md\"]", "'gone.md': there is no such file"),
            (
                "[files.\"guides/a b.md\"]\ntype = \"markdown\"",
                "'guides/a b.md': its type",
            ),
            ("[templates.\"guides/x.md\"]", "no name in braces"),
            ("[templates.\"guides/{x\"]", "no partner"),
            ("[templates.\"guides/x}{y}\"]", "no partner"),
            ("[templates.\"guides/{y}}\"]", "no partner"),
            ("[templates.\"guides/{+x}\"]", "letters, digits"),
            ("[templates.\"{x}/{x}\"]", "used twice"),
            ("[templates.\"{x}\"]", "stands for no file"),
            ("[templates.\"guides/{x}.txt\"]", "stands for no file"),
            ("[templates.\"{x}/{y}\"]\ntype = \"/\"", "its type"),
        ] {
            let refused = refused(notes);
            assert_eq!(refused.len(), 1, "{notes}: {refused:?}");
            assert!(refused[0].starts_with("resources/resources.toml: "));
            assert!(refused[0].contains(want), "{notes}: {refused:?}");
        }
        assert_eq!(folder(&[("resources.toml", b"\xff")]).1.len(), 1);
    }

    #[test]
    fn a_name_in_a_template_stands_for_one_part_of_the_path() {
        for good in [
            "{x}/{y}",
            "guides/{x}.md",
            "guides/a {x}.md",
            "guides/{x}{y}.md",
        ] {
            let refused = refused(&format!("[templates.\"{good}\"]"));
            assert_eq!(refused, Vec::<String>::new(), "{good}");
        }
    }

    #[test]
    fn a_template_offers_the_values_that_lead_to_a_file() {
        let files: &[(&str, &[u8])] = &[
            ("en/a b.md", b"x"),
            ("en/c.md", b"x"),
            ("de/d.md", b"x"),
            ("other.md", b"x"),
            ("resources.toml", b"[templates.\"{language}/{topic}.md\"]"),
        ];
        let resources = folder(files).0;
        let values = |template: &str, name: &str, given: &[(&str, &str)]| {
            let given = given
                .iter()
                .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()));
            resources.values(template, name, &given.collect())
        };
        let template = "content:///{language}/{topic}.md";
        let some = |values: &[&str]| Some(values.iter().map(|x| (*x).to_owned()).collect());
        assert_eq!(values(template, "language", &[]), some(&["de", "en"]));
        assert_eq!(values(template, "topic", &[]), some(&["a b", "c", "d"]));
        assert_eq!(
            values(template, "topic", &[("language", "en")]),
            some(&["a b", "c"])
        );
        // What was typed for the name itself does not limit it, and an unknown name is ignored.
        let given = [("topic", "z"), ("unknown", "z")];
        assert_eq!(values(template, "topic", &given), some(&["a b", "c", "d"]));
        assert_eq!(values(template, "language", &[("topic", "z")]), some(&[]));
        assert_eq!(values(template, "nothing", &[]), None);
        assert_eq!(values("content:///{x}", "x", &[]), None);
    }
}
