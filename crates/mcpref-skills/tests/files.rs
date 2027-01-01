//! Folders as skills.

#[cfg(test)]
mod files {
    use mcpref_content::{File, Refused};
    use mcpref_core::{CallContext, Caller, ResourceProvider, SkillProvider};
    use mcpref_skills::Skills;
    use rmcp::model::{ReadResourceRequestParams, ReadResourceResponse, SkillResources};
    use serde_json::{Value, json};

    fn main_file(folder: &str, name: &str) -> File {
        let text = format!("---\nname: {name}\ndescription: Does {name}\n---\nSteps\n");
        File::new(format!("{folder}/SKILL.md"), text)
    }

    fn load(files: &[File]) -> (Skills, Vec<String>) {
        load_without(files, &[])
    }

    fn load_without(files: &[File], lost: &[Refused]) -> (Skills, Vec<String>) {
        let (skills, refused) = Skills::new("skills", files, lost);
        let reasons = refused.iter().map(|x| format!("{}: {}", x.path, x.reason));
        (skills, reasons.collect())
    }

    fn uris(skills: &Skills) -> Vec<String> {
        skills.skills().into_iter().map(|one| one.uri).collect()
    }

    async fn read(skills: &Skills, uri: &str) -> Value {
        let context = CallContext::detached(1, Caller::claimed("test"));
        let request = ReadResourceRequestParams::new(uri);
        let ReadResourceResponse::Complete(result) = skills.read(request, context).await.unwrap()
        else {
            unreachable!()
        };
        serde_json::to_value(&result.contents[0]).unwrap()
    }

    #[test]
    fn a_folder_is_a_skill_with_its_whole_header_and_every_file() {
        let text = "---\nname: pdf\ndescription: Reads PDF files\nlicense: MIT\nmetadata:\n  version: \"1.0\"\n---\n";
        let files = [
            File::new("acme/pdf/SKILL.md", text),
            File::new("acme/pdf/forms/a b.md", "Form"),
        ];
        let (skills, refused) = load(&files);
        assert_eq!(refused, Vec::<String>::new());
        let skill = serde_json::to_value(&skills.skills()[0]).unwrap();
        assert_eq!(skill["uri"], "skill://acme/pdf/SKILL.md");
        let header = json!({"name": "pdf", "description": "Reads PDF files", "license": "MIT", "metadata": {"version": "1.0"}});
        assert_eq!(skill["frontmatter"], header);
        let form = &skill["resources"][1];
        assert_eq!(form["uri"], "skill://acme/pdf/forms/a%20b.md");
        assert_eq!(form["size"], 4);
        // From `printf Form | shasum -a 256`.
        assert_eq!(form["digest"], FORM);
        assert_eq!(skill["resources"].as_array().unwrap().len(), 2);
        assert_eq!(
            skills.skill("skill://acme/pdf/SKILL.md").as_ref(),
            skills.skills().first()
        );
        assert_eq!(skills.skill("skill://acme/pdf"), None);
    }

    #[tokio::test]
    async fn a_byte_order_mark_is_not_part_of_the_header_and_is_served() {
        let text = "\u{feff}---\nname: pdf\ndescription: Reads PDF files\n---\n";
        let (skills, refused) = load(&[File::new("pdf/SKILL.md", text)]);
        assert_eq!(refused, Vec::<String>::new());
        assert_eq!(read(&skills, "skill://pdf/SKILL.md").await["text"], text);
    }

    const FORM: &str = "sha256:2e0e960ab3204127b1dce399c9984c81f52a79f4d85cb0c3afddcfcfe8a2b48c";

    #[tokio::test]
    async fn every_file_is_read_as_the_bytes_that_its_digest_covers() {
        let picture = [0x89, b'P', b'N', b'G', 0xff];
        let files = [
            main_file("pdf", "pdf"),
            File::new("pdf/a.png", picture),
            File::new("pdf/b.txt", "\u{feff}one\r\n"),
        ];
        let (skills, _) = load(&files);
        let listed = serde_json::to_value(skills.resources()).unwrap();
        assert_eq!(listed.as_array().unwrap().len(), 1);
        assert_eq!(listed[0]["name"], "pdf");
        assert_eq!(listed[0]["description"], "Does pdf");
        assert_eq!(listed[0]["mimeType"], "text/markdown");

        let text = read(&skills, "skill://pdf/b.txt").await;
        assert_eq!(text["text"], "\u{feff}one\r\n");
        assert_eq!(text["mimeType"], "text/plain");
        let blob = read(&skills, "skill://pdf/a.png").await;
        assert_eq!(blob["blob"], "iVBOR/8=");
        assert!(!skills.owns("skill://pdf"));
        let SkillResources::Files(shown) = &skills.skills()[0].resources else {
            unreachable!()
        };
        for (file, about) in files.iter().zip(shown) {
            assert_eq!(about.verify(&file.bytes), Ok(()), "{}", about.uri);
        }
    }

    #[test]
    fn a_folder_lists_what_is_directly_in_it() {
        let files = [
            main_file("acme/pdf", "pdf"),
            File::new("acme/pdf/forms/eu/vat.md", "Tax"),
            File::new("acme/pdf/forms/order.md", "Order"),
        ];
        let (skills, _) = load(&files);
        let inside = |uri: &str| {
            let found = skills.folder(uri)?;
            let shown = found
                .into_iter()
                .map(|one| (one.name, one.mime_type.unwrap()));
            Some(shown.collect::<Vec<_>>())
        };
        let entry = |name: &str, kind: &str| (name.to_owned(), kind.to_owned());
        assert_eq!(
            inside("skill://acme/pdf").unwrap(),
            [
                entry("SKILL.md", "text/markdown"),
                entry("forms", "inode/directory")
            ]
        );
        assert_eq!(
            inside("skill://acme/pdf/forms").unwrap(),
            [
                entry("eu", "inode/directory"),
                entry("order.md", "text/markdown")
            ]
        );
        for none in [
            "skill://acme",
            "skill://acme/pdf/forms/",
            "skill://acme/pdf/SKILL.md",
        ] {
            assert_eq!(inside(none), None, "{none}");
        }
    }

    #[test]
    fn a_skill_inside_another_is_listed_and_is_part_of_the_other() {
        let files = [
            main_file("outer", "outer"),
            main_file("outer/inner", "inner"),
        ];
        let (skills, refused) = load(&files);
        assert_eq!(refused, Vec::<String>::new());
        assert_eq!(
            uris(&skills),
            ["skill://outer/SKILL.md", "skill://outer/inner/SKILL.md"]
        );
        let counts = skills.skills().into_iter().map(|one| match one.resources {
            SkillResources::Files(files) => files.len(),
            _ => 0,
        });
        assert_eq!(counts.collect::<Vec<_>>(), [2, 1]);
    }

    #[test]
    fn a_skill_with_a_mistake_is_refused_with_the_reason() {
        let long = "x".repeat(1025);
        for (text, reason) in [
            ("Steps", "it has to start with a header"),
            ("---\nname: pdf\n", "it has to start with a header"),
            ("---\nname: pdf\n---\n", "missing field `description`"),
            (
                "---\nname: other\ndescription: a\n---\n",
                "its name is 'other'",
            ),
            (
                "---\nname: pdf\ndescription: ' '\n---\n",
                "its description has 1 characters",
            ),
            (
                &format!("---\nname: pdf\ndescription: {long}\n---\n"),
                "has 1025 characters",
            ),
        ] {
            let (skills, refused) = load(&[File::new("pdf/SKILL.md", text)]);
            assert_eq!(uris(&skills), Vec::<String>::new());
            assert!(
                refused[0].starts_with("skills/pdf/SKILL.md: "),
                "{refused:?}"
            );
            assert!(refused[0].contains(reason), "{refused:?}");
        }
        let (_, refused) = load(&[main_file("PDF", "PDF")]);
        assert_eq!(refused.len(), 1, "a name has only lower-case letters");
    }

    #[test]
    fn a_file_that_belongs_to_no_skill_is_refused() {
        let (skills, refused) = load(&[
            File::new("README.md", "About"),
            File::new("SKILL.md", "---\nname: a\ndescription: b\n---\n"),
            File::new("acme/notes.md", "Notes"),
            main_file("acme/pdf", "pdf"),
            File::new("acme/pdf-old/a.md", "Old"),
        ]);
        assert_eq!(uris(&skills), ["skill://acme/pdf/SKILL.md"]);
        let mut paths: Vec<_> = refused
            .iter()
            .filter_map(|x| x.split(": ").next())
            .collect();
        paths.sort_unstable();
        assert_eq!(
            paths,
            [
                "skills/README.md",
                "skills/SKILL.md",
                "skills/acme/notes.md",
                "skills/acme/pdf-old/a.md"
            ]
        );
        assert!(!skills.owns("skill://README.md"));
    }

    #[test]
    fn a_skill_is_served_whole_or_not_at_all() {
        let files = [main_file("pdf", "pdf"), main_file("pdf-old", "pdf-old")];
        let lost = [Refused::new(
            "skills/pdf/safety.md",
            "it is a symbolic link",
        )];
        let (skills, refused) = load_without(&files, &lost);
        assert_eq!(uris(&skills), ["skill://pdf-old/SKILL.md"]);
        assert!(refused[0].starts_with("skills/pdf/SKILL.md: a file of this skill"));
        assert!(!skills.owns("skill://pdf/SKILL.md"));
    }

    #[test]
    fn a_skill_that_clients_need_not_accept_is_refused() {
        let with = |count: usize, bytes: usize| {
            let more = (1..count).map(|at| File::new(format!("pdf/{at}"), vec![b'x'; bytes]));
            let files: Vec<_> = std::iter::once(main_file("pdf", "pdf"))
                .chain(more)
                .collect();
            load(&files).1.len()
        };
        assert_eq!([with(512, 1), with(513, 1)], [0, 1]);
        assert_eq!([with(2, 16 << 19), with(2, 16 << 20)], [0, 1]);
    }
}
