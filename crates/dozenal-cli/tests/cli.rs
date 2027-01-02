//! Integration tests for the `doz` command-line binary.

#[cfg(test)]
mod cli {
    use std::io::Write;
    use std::process::{Command, Stdio};

    fn invoke(args: &[&str], stdin_text: &str) -> (i32, String, String) {
        let mut child = Command::new(env!("CARGO_BIN_EXE_doz"))
            .args(args)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        if stdin_text.is_empty() {
            drop(child.stdin.take());
        } else {
            child
                .stdin
                .take()
                .unwrap()
                .write_all(stdin_text.as_bytes())
                .unwrap();
        }
        let out = child.wait_with_output().unwrap();
        (
            out.status.code().unwrap_or(-1),
            String::from_utf8(out.stdout).unwrap(),
            String::from_utf8(out.stderr).unwrap(),
        )
    }

    #[test]
    fn help_and_version_succeed() {
        let (code, help, _) = invoke(&["--help"], "");
        assert_eq!(code, 0);
        assert!(help.contains("USAGE:"), "{help}");

        let (code, ver, _) = invoke(&["--version"], "");
        assert_eq!(code, 0);
        assert_eq!(ver.trim(), format!("doz {}", env!("CARGO_PKG_VERSION")));
    }

    #[test]
    fn text_number_calc_and_json_modes_work() {
        let (code, out, _) = invoke(&["thirty-five and 47"], "");
        assert_eq!(code, 0);
        assert_eq!(out.trim(), "twenty-elv and 3Ɛ");

        let (code, out, _) = invoke(&["--json", "--perbiqua", "--exact"], "50% and 1/3\n");
        assert_eq!(code, 0);
        let parsed: serde_json::Value = serde_json::from_str(&out).unwrap();
        assert!(parsed["translated"].is_string());

        let (code, out, _) = invoke(&["-n", "19.95"], "");
        assert_eq!(code, 0);
        assert!(out.contains("dozenal:  17;Ɛ(4972)"), "{out}");
        assert!(out.contains("rounded:"), "{out}");

        let (code, out, _) = invoke(&["-r", "--json", "2Ɛ"], "");
        assert_eq!(code, 0);
        let parsed: serde_json::Value = serde_json::from_str(&out).unwrap();
        assert_eq!(parsed["conversion"]["decimal"], "35");

        let (code, out, _) = invoke(&["-c", "2Ɛ + 1"], "");
        assert_eq!(code, 0);
        assert_eq!(out.trim(), "30 (decimal: 36)");

        let (code, out, _) = invoke(&["-c", "--json", "2Ɛ + 1"], "");
        assert_eq!(code, 0);
        let parsed: serde_json::Value = serde_json::from_str(&out).unwrap();
        assert_eq!(parsed["exact"], "30");
    }

    #[test]
    fn dialects_styles_forms_and_errors_are_handled() {
        for d in ["syllabics", "pitman", "dsa-ascii", "forte", "hex"] {
            let (code, _, _) = invoke(&["-d", d, "-n", "35"], "");
            assert_eq!(code, 0, "dialect {d}");
        }
        for s in ["colloquial", "pendlebury", "dsa", "sdn"] {
            let (code, _, _) = invoke(&["-s", s, "-n", "35"], "");
            assert_eq!(code, 0, "style {s}");
        }
        for f in ["preserve", "digits", "words"] {
            let (code, _, _) = invoke(&["-f", f, "-p", "4", "--", "35"], "");
            assert_eq!(code, 0, "form {f}");
        }

        for bad in [
            &[][..],
            &["--nope"][..],
            &["-d"][..],
            &["-d", "bogus", "35"][..],
            &["-s", "bogus", "35"][..],
            &["-f", "bogus", "35"][..],
            &["-p", "abc", "35"][..],
        ] {
            let (code, _, err) = invoke(bad, "");
            assert_ne!(code, 0, "expected failure for {bad:?}");
            assert!(err.starts_with("error:"), "{err}");
        }
    }
}
