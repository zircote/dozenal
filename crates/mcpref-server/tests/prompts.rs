//! The program with prompts and completion.

#[cfg(test)]
mod prompts {
    use std::fs;
    use std::io::Write;
    use std::path::Path;
    use std::process::{Command, Output, Stdio};

    use serde_json::{Value, json};

    const SECRET: &str = "a-very-private-text";

    const PROMPT: &str = "---
arguments:
  - name: who
    suggestions: [Ada, Grace]
---
Hello {{who}}
";

    /// Starts the program with one file in its folder for prompts.
    fn run(name: &str, file: &str, text: &str, input: &[Value]) -> Output {
        let root = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("prompts-{name}"));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(root.join("prompts")).unwrap();
        fs::write(root.join("prompts").join(file), text).unwrap();
        let mut child = Command::new(env!("CARGO_BIN_EXE_mcpref-server"))
            .args(["stdio", "--log-level", "debug", "--content"])
            .arg(root)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        let mut stdin = child.stdin.take().unwrap();
        for line in input {
            // The program may have stopped already, which its exit code shows.
            let _ = writeln!(stdin, "{line}");
        }
        drop(stdin);
        child.wait_with_output().unwrap()
    }

    fn request(method: &str, mut params: Value) -> Value {
        params["_meta"] = json!({
            "io.modelcontextprotocol/protocolVersion": "2026-07-28",
            "io.modelcontextprotocol/clientInfo": {"name": "test", "version": "1"},
            "io.modelcontextprotocol/clientCapabilities": {},
        });
        json!({"jsonrpc": "2.0", "id": 1, "method": method, "params": params})
    }

    fn first(output: &[u8]) -> Value {
        let text = std::str::from_utf8(output).unwrap();
        serde_json::from_str(text.lines().next().unwrap()).unwrap()
    }

    #[test]
    fn a_mounted_prompt_is_filled_in_and_not_logged() {
        let get = json!({"name": "greet", "arguments": {"who": SECRET}});
        let output = run("good", "greet.md", PROMPT, &[request("prompts/get", get)]);
        let answer = first(&output.stdout);
        let text = &answer["result"]["messages"][0]["content"]["text"];
        assert_eq!(text, &json!(format!("Hello {SECRET}")));
        let log = String::from_utf8(output.stderr).unwrap();
        assert!(
            log.contains("prompts/get") && !log.contains(SECRET),
            "{log}"
        );
    }

    #[test]
    fn an_argument_is_completed() {
        let ask = json!({
            "ref": {"type": "ref/prompt", "name": "greet"},
            "argument": {"name": "who", "value": "gr"},
        });
        let ask = request("completion/complete", ask);
        let output = run("complete", "greet.md", PROMPT, &[ask]);
        let completion = &first(&output.stdout)["result"]["completion"];
        assert_eq!(completion["values"], json!(["Grace"]));
    }

    #[test]
    fn a_bad_prompt_stops_the_server() {
        let output = run("bad", "greet.md", "Hello", &[]);
        assert_eq!(output.status.code(), Some(4));
        let log = String::from_utf8(output.stderr).unwrap();
        assert!(
            log.contains("prompts/greet.md: it has to start with"),
            "{log}"
        );
    }
}
