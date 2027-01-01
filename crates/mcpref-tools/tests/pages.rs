//! Pages of a result.

#[cfg(test)]
mod pages {
    use std::collections::HashMap;

    use mcpref_tools::{page_items, page_text};

    #[test]
    fn the_pages_of_a_text_join_to_the_whole() {
        let whole = "naïve café 🦀 ".repeat(20);
        for size in [0, 1, 7, 259, 260, 10_000] {
            let mut page = page_text(&whole, None, size).unwrap();
            let mut joined = page.content;
            while let Some(cursor) = page.next {
                page = page_text(&whole, Some(&cursor), size).unwrap();
                assert!(page.content.chars().count() <= size.max(1));
                joined.push_str(&page.content);
            }
            assert_eq!(joined, whole);
        }
    }

    #[test]
    fn the_pages_of_a_list_join_to_the_whole() {
        let whole: Vec<u32> = (0..95).collect();
        let mut joined = Vec::new();
        let mut cursor = None;
        loop {
            let page = page_items(whole.clone(), cursor.as_deref(), 10).unwrap();
            joined.extend(page.content);
            cursor = page.next;
            if cursor.is_none() {
                break;
            }
        }
        assert_eq!(joined, whole);
        let empty = page_items(Vec::<u32>::new(), None, 10).unwrap();
        assert_eq!((empty.content, empty.next), (vec![], None));
    }

    #[test]
    fn a_change_between_two_pages_is_an_error() {
        let next = page_text("one two three", None, 4).unwrap().next;
        let error = page_text("one 2 three", next.as_deref(), 4)
            .unwrap_err()
            .to_string();
        assert!(error.contains("changed"), "{error}");
    }

    #[test]
    fn a_cursor_that_the_server_did_not_make_is_refused() {
        let next = page_text("one two three", None, 4).unwrap().next.unwrap();
        let digest = next.split_once('-').unwrap().1;
        for cursor in [
            "",
            "4",
            "x-1",
            &format!("0-{digest}"),
            &format!("13-{digest}"),
        ] {
            let error = page_text("one two three", Some(cursor), 4)
                .unwrap_err()
                .to_string();
            assert!(error.contains("unknown cursor"), "{cursor}: {error}");
        }
    }

    #[test]
    fn the_order_of_the_keys_in_a_map_does_not_look_like_a_change() {
        let whole = || {
            let map: HashMap<u8, u8> = (0..20).map(|number| (number, number)).collect();
            vec![map; 3]
        };
        let first = page_items(whole(), None, 1).unwrap();
        for _ in 0..5 {
            assert!(page_items(whole(), first.next.as_deref(), 1).is_ok());
        }
    }

    #[test]
    fn only_the_exact_cursor_is_accepted() {
        let next = page_text("abcd", None, 2).unwrap().next.unwrap();
        for cursor in [format!("+{next}"), format!("0{next}")] {
            assert!(page_text("abcd", Some(&cursor), 2).is_err(), "{cursor}");
        }
        assert!(page_text("abcd", Some(&next), 2).is_ok());
    }
}
