//! Synchronous MCP over stdio. Only newline-delimited JSON-RPC goes to stdout.
use std::io::{self, BufRead, Read, Write};

use serde_json::{Value, json};

const MAX_LINE: usize = 8 * 1024 * 1024;
const LATEST: &str = "2025-11-25";

pub(super) fn serve(
    tools: Value,
    call: impl Fn(&str, &Value) -> Result<Value, String>,
) -> io::Result<()> {
    let mut input = io::stdin().lock();
    let mut output = io::stdout().lock();
    let mut initialized = false;
    let mut line = Vec::new();
    while let Some(message) = read_message(&mut input, &mut line)? {
        let reply = match message {
            Ok(request) => respond(request, &mut initialized, &tools, &call),
            Err(message) => Some(error(&Value::Null, -32700, message)),
        };
        if let Some(reply) = reply {
            writeln!(output, "{reply}")?;
            output.flush()?;
        }
    }
    Ok(())
}

fn read_message(
    input: &mut impl BufRead,
    line: &mut Vec<u8>,
) -> io::Result<Option<Result<Value, &'static str>>> {
    line.clear();
    let size = input
        .by_ref()
        .take(MAX_LINE as u64 + 1)
        .read_until(b'\n', line)?;
    if size == 0 {
        return Ok(None);
    }
    if size > MAX_LINE {
        // Drain the whole frame, so its tail can never become a second request.
        if !line.ends_with(b"\n") {
            input.skip_until(b'\n')?;
        }
        return Ok(Some(Err("Message exceeds 8 MiB")));
    }
    Ok(Some(
        serde_json::from_slice(line).map_err(|_| "Parse error"),
    ))
}

fn error(id: &Value, code: i32, message: &str) -> Value {
    json!({"jsonrpc":"2.0", "id":id, "error":{"code":code, "message":message}})
}

fn respond(
    request: Value,
    initialized: &mut bool,
    tools: &Value,
    call: &impl Fn(&str, &Value) -> Result<Value, String>,
) -> Option<Value> {
    let invalid = || Some(error(&Value::Null, -32600, "Invalid request"));
    if request["jsonrpc"] != "2.0"
        || request.get("result").is_some()
        || request.get("error").is_some()
    {
        return invalid();
    }
    let Some(method) = request["method"].as_str() else {
        return invalid();
    };
    // Notifications (including notifications/initialized) never run tools or get replies.
    let id = request.get("id")?;
    if !(id.is_string() || id.is_i64() || id.is_u64()) {
        return invalid();
    }
    let bad_params = |message| Some(error(id, -32602, message));
    if request.get("params").is_some_and(|p| !p.is_object()) {
        return bad_params("Expected an object for params");
    }
    let params = &request["params"];
    let result = match method {
        "ping" => json!({}),
        "initialize" => {
            let Some(version) = params["protocolVersion"].as_str() else {
                return bad_params("Expected a protocolVersion string");
            };
            let version = match version {
                "2024-11-05" | "2025-03-26" | "2025-06-18" => version,
                _ => LATEST,
            };
            *initialized = true;
            json!({
                "protocolVersion": version,
                "capabilities": {"tools": {}},
                "serverInfo": {"name":"dukcut", "version":env!("CARGO_PKG_VERSION")}
            })
        }
        "tools/list" | "tools/call" if !*initialized => {
            return Some(error(id, -32002, "Server not initialized"));
        }
        "tools/list" => json!({"tools":tools}),
        "tools/call" => {
            let Some(name) = params["name"].as_str() else {
                return bad_params("Expected a tool name");
            };
            if !tools
                .as_array()
                .is_some_and(|list| list.iter().any(|t| t["name"] == name))
            {
                return bad_params("Unknown tool");
            }
            let empty = json!({});
            let args = params.get("arguments").unwrap_or(&empty);
            if !args.is_object() {
                return bad_params("Expected an object for arguments");
            }
            let (text, failed) = match call(name, args) {
                Ok(value) => (value.to_string(), false),
                Err(message) => (message, true),
            };
            json!({"content":[{"type":"text", "text":text}], "isError":failed})
        }
        _ => return Some(error(id, -32601, "Method not found")),
    };
    Some(json!({"jsonrpc":"2.0", "id":id, "result":result}))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn oversized_message_does_not_desynchronize_the_stream() {
        let mut bytes = vec![b' '; MAX_LINE + 1];
        bytes.extend_from_slice(b"discard\n{}\n");
        let mut input = bytes.as_slice();
        let mut line = Vec::new();
        assert!(matches!(
            read_message(&mut input, &mut line),
            Ok(Some(Err(_)))
        ));
        assert_eq!(
            read_message(&mut input, &mut line).unwrap(),
            Some(Ok(json!({})))
        );
        assert!(read_message(&mut input, &mut line).unwrap().is_none());
    }

    #[test]
    fn notifications_and_uninitialized_requests_cannot_run_tools() {
        let tools = json!([{"name":"edit"}]);
        let never = |_: &str, _: &Value| panic!("unexpected dispatch");
        let mut request = json!({"jsonrpc":"2.0", "method":"tools/call", "params":{"name":"edit"}});
        assert!(respond(request.clone(), &mut true, &tools, &never).is_none());
        request["id"] = json!("first");
        let reply = respond(request, &mut false, &tools, &never).unwrap();
        assert_eq!(reply["id"], "first");
        assert_eq!(reply["error"]["code"], -32002);
    }
}
