//! Pages of a list.

#[cfg(test)]
mod page {
    use mcpref_core::page;

    fn list(length: u32) -> Vec<String> {
        (0..length).map(|number| number.to_string()).collect()
    }

    #[test]
    fn all_pages_joined_equal_the_list() {
        for (length, size) in [(0_u32, 3), (1, 3), (3, 3), (4, 3), (10, 3), (5, 0)] {
            let list = list(length);
            let mut joined = Vec::new();
            let mut part = page(list.clone(), None, size, |one| one).unwrap();
            while let Some(cursor) = part.next.take() {
                joined.append(&mut part.items);
                part = page(list.clone(), Some(&cursor), size, |one| one).unwrap();
            }
            joined.append(&mut part.items);
            assert_eq!(joined, list);
        }
    }

    #[test]
    fn a_cursor_that_the_server_did_not_make_is_refused() {
        let first = page(list(4), None, 3, |one| one).unwrap();
        let next = first.next.unwrap();
        assert!(page(list(4), Some(&next), 3, |one| one).is_ok());
        let digest = next.strip_prefix('3').unwrap();
        let starts = [
            "",
            "0",
            "-1",
            "+3",
            "03",
            "2",
            "99",
            "x",
            "99999999999999999999999",
        ];
        let made_up = starts.map(|start| format!("{start}{digest}"));
        for cursor in ["", "3", "3-"].map(str::to_owned).iter().chain(&made_up) {
            let error = page(list(4), Some(cursor), 3, |one| one).unwrap_err();
            assert_eq!(error.code.0, -32602, "{cursor}");
        }
    }

    #[test]
    fn a_list_that_changed_gives_an_error_and_not_a_gap() {
        let next = page(list(5), None, 3, |one| one).unwrap().next;
        let mut shorter = list(5);
        shorter.remove(0);
        assert!(page(shorter, next.as_deref(), 3, |one| one).is_err());
    }
}
