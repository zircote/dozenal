//! What is suggested, and how often a client can ask.

#[cfg(test)]
mod completion {
    use mcpref_completion::Completion;
    use mcpref_core::{CallContext, Caller, CompletionProvider};
    use rmcp::ErrorData;
    use rmcp::model::CompletionInfo;

    fn ask(
        completion: &Completion,
        caller: Caller,
        typed: &str,
        values: &[&str],
    ) -> Result<CompletionInfo, ErrorData> {
        let context = CallContext::detached(1, caller);
        completion.check(&context)?;
        let values = values.iter().map(|value| (*value).to_owned()).collect();
        completion.complete(typed, values, &context)
    }

    #[test]
    fn the_best_suggestion_comes_first() {
        let values = ["unripe", "red ripe", "Ripe", "green", "ripest"];
        let info = ask(
            &Completion::default(),
            Caller::claimed("a"),
            "RIPE",
            &values,
        )
        .unwrap();
        assert_eq!(info.values, ["Ripe", "ripest", "red ripe", "unripe"]);
        assert_eq!((info.total, info.has_more), (Some(4), Some(false)));
    }

    #[test]
    fn nothing_typed_gives_every_value_in_order() {
        let info = ask(
            &Completion::default(),
            Caller::claimed("a"),
            "",
            &["b", "a"],
        )
        .unwrap();
        assert_eq!(info.values, ["b", "a"]);
    }

    #[test]
    fn at_most_a_hundred_are_sent_and_the_rest_are_counted() {
        let values: Vec<_> = (0..101).map(|number| number.to_string()).collect();
        let values: Vec<_> = values.iter().map(String::as_str).collect();
        let info = ask(&Completion::default(), Caller::claimed("a"), "", &values).unwrap();
        assert_eq!(info.values.len(), 100);
        assert_eq!((info.total, info.has_more), (Some(101), Some(true)));
    }

    #[test]
    fn a_client_that_asks_too_often_waits_and_others_do_not() {
        let completion = Completion::default();
        let busy = || ask(&completion, Caller::verified("busy"), "", &[]);
        let refused = (0..200).filter(|_| busy().is_err());
        // A slow computer can pass from one second to the next, and start to count again.
        assert!(refused.count() >= 50);
        assert!(ask(&completion, Caller::verified("calm"), "", &[]).is_ok());
        std::thread::sleep(std::time::Duration::from_millis(1100));
        assert!(busy().is_ok());
    }

    #[test]
    fn another_claimed_name_does_not_pass_the_limit() {
        let completion = Completion::default();
        let refused = (0..200).filter(|number| {
            let caller = Caller::claimed(number.to_string());
            ask(&completion, caller, "", &[]).is_err()
        });
        assert!(refused.count() >= 50);
    }
}
